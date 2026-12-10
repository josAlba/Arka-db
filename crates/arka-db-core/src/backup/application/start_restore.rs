// SPDX-License-Identifier: GPL-3.0-or-later

//! `backup.restore.start`: planifica, copia si hace falta y restaura (F-18.2).

use std::path::Path;
use std::sync::Arc;

use arka_db_contract::backup::StartRestore;
use arka_db_contract::MutationId;

use crate::backup::application::dto::restore_request_from_dto;
use crate::backup::application::start_dump::missing_connection;
use crate::backup::application::support::{elapsed_ms, with_job};
use crate::backup::application::{BackupHistory, BackupJobStore, BackupRunner, RestoreRunner};
use crate::backup::domain::{
    BackupJob, DumpContent, DumpFormat, DumpRequest, DumpScope, JobKind, RestorePlan,
    RestoreRequest,
};
use crate::connections::application::{ConnectionReader, SecretReader, SessionUnlocks};
use crate::connections::domain::{ConnectionProfile, EngineKind, ServerTarget};
use crate::query::application::SessionInvalidator;
use crate::shared::{AppResult, Clock, Ctx, DomainError, Handler, IdGenerator};

pub struct StartRestoreHandler {
    repository: Arc<dyn ConnectionReader>,
    secrets: Arc<dyn SecretReader>,
    dump_runner: Arc<dyn BackupRunner>,
    restore_runner: Arc<dyn RestoreRunner>,
    jobs: Arc<dyn BackupJobStore>,
    history: Arc<dyn BackupHistory>,
    session: Arc<dyn SessionUnlocks>,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn IdGenerator>,
    sessions: Option<Arc<dyn SessionInvalidator>>,
}

impl StartRestoreHandler {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        repository: Arc<dyn ConnectionReader>,
        secrets: Arc<dyn SecretReader>,
        dump_runner: Arc<dyn BackupRunner>,
        restore_runner: Arc<dyn RestoreRunner>,
        jobs: Arc<dyn BackupJobStore>,
        history: Arc<dyn BackupHistory>,
        session: Arc<dyn SessionUnlocks>,
        clock: Arc<dyn Clock>,
        ids: Arc<dyn IdGenerator>,
    ) -> Self {
        Self {
            repository,
            secrets,
            dump_runner,
            restore_runner,
            jobs,
            history,
            session,
            clock,
            ids,
            sessions: None,
        }
    }

    /// Cierra y descarta las sesiones cacheadas de la conexión alrededor del restore (#69).
    pub fn with_session_invalidator(mut self, sessions: Arc<dyn SessionInvalidator>) -> Self {
        self.sessions = Some(sessions);
        self
    }

    fn invalidate_sessions(&self, profile: &ConnectionProfile) {
        if let Some(sessions) = &self.sessions {
            sessions.invalidate(profile.id());
        }
    }

    async fn run(&self, request: RestoreRequest, ctx: &Ctx) -> AppResult<MutationId> {
        let mut profile = self
            .repository
            .find(request.connection())?
            .ok_or_else(|| missing_connection(request.connection()))?;

        if profile.read_only().is_locked() {
            if !self.session.is_unlocked(profile.id()) {
                return Err(DomainError::new(
                    "backup.read-only",
                    "La conexión está en solo lectura: desbloquea la sesión para restaurar",
                )
                .with_detail("connection", profile.id().as_str()));
            }
            profile = profile.with_session_unlock();
        }

        let plan = RestorePlan::for_request(&profile, &request)?;
        let secrets = self.secrets.resolve(&profile)?;
        let now = self.clock.now();
        let started = now.as_unix_millis();
        let job = BackupJob::new(
            self.ids.next_id(),
            request.connection().clone(),
            JobKind::Restore,
        )?
        .running(now)?;
        self.jobs.create(&job)?;

        if plan.requires_previous_copy() {
            if let Err(error) = self
                .copy_before_restore(&profile, &secrets, &request, started, ctx)
                .await
            {
                let duration = elapsed_ms(self.clock.now().as_unix_millis(), started);
                let failed = job.failed(error.message(), duration)?;
                self.jobs.update(&failed)?;
                return Err(with_job(error, failed.id()));
            }
        }

        // Antes: libera el fichero (Windows no reemplaza un archivo abierto). Después: la primera
        // consulta abre una sesión nueva y ve los datos restaurados.
        self.invalidate_sessions(&profile);
        let result = self
            .restore_runner
            .restore(&profile, &secrets, &request, ctx)
            .await;
        self.invalidate_sessions(&profile);
        let duration = elapsed_ms(self.clock.now().as_unix_millis(), started);

        match result {
            Ok(()) => {
                let done = job.succeeded(duration)?;
                self.jobs.update(&done)?;
                Ok(MutationId::new(done.id().to_owned()))
            }
            Err(error) => {
                let cancelled = ctx.is_cancelled() || error.code() == "backup.cancelled";
                let failed = if cancelled {
                    job.cancelled(duration)?
                } else {
                    job.failed(error.message(), duration)?
                };
                self.jobs.update(&failed)?;
                Err(with_job(error, failed.id()))
            }
        }
    }

    async fn copy_before_restore(
        &self,
        profile: &ConnectionProfile,
        secrets: &crate::connections::domain::ConnectionSecrets,
        request: &RestoreRequest,
        started_ms: i64,
        ctx: &Ctx,
    ) -> AppResult<()> {
        let format = previous_copy_format(profile.engine());
        let destination = previous_copy_destination(request.source(), format, started_ms);
        let dump = DumpRequest::new(
            request.connection().clone(),
            DumpScope::Database,
            None,
            Vec::new(),
            DumpContent::SchemaAndData,
            format,
            destination,
            false,
        )?;

        let copy_profile = copy_profile(profile, request)?;
        let artifact = self
            .dump_runner
            .dump(&copy_profile, secrets, &dump, ctx)
            .await?;
        self.history.record(request.connection(), &artifact)?;
        Ok(())
    }
}

#[async_trait::async_trait]
impl Handler<StartRestore> for StartRestoreHandler {
    async fn handle(&self, message: StartRestore, ctx: &Ctx) -> AppResult<MutationId> {
        let request = restore_request_from_dto(message.0)?;
        self.run(request, ctx).await
    }
}

/// La copia previa se hace sobre la base de destino, no sobre el archivo de origen.
fn copy_profile(
    profile: &ConnectionProfile,
    request: &RestoreRequest,
) -> AppResult<ConnectionProfile> {
    let Some(destination) = request.destination() else {
        return Ok(profile.clone());
    };
    let Some(target) = profile.location().server_target() else {
        return Ok(profile.clone());
    };
    if profile.engine() == EngineKind::Sqlite {
        return Ok(profile.clone());
    }
    let redirected = ServerTarget::new(
        target.host(),
        target.port(),
        Some(destination.to_owned()),
        target.username().map(str::to_owned),
    )?;
    Ok(profile.clone().redirected(redirected))
}

/// La copia previa usa el formato nativo más seguro de cada motor.
fn previous_copy_format(engine: EngineKind) -> DumpFormat {
    match engine {
        EngineKind::Sqlite => DumpFormat::SqliteFile,
        _ => DumpFormat::Sql,
    }
}

/// Nombre de la copia previa: mismo directorio que el origen y sin sobrescribir.
fn previous_copy_destination(source: &str, format: DumpFormat, started_ms: i64) -> String {
    let source = Path::new(source);
    let stem = source
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("copia");
    let file = format!(
        "{stem}.pre-restore-{started_ms}.{}",
        format.default_extension()
    );
    match source.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            parent.join(file).to_string_lossy().into_owned()
        }
        _ => file,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_contract::backup::{DumpFormatDto, RestoreRequestDto};

    use crate::backup::application::fakes::{
        FakeBackupRunner, FakeJobs, FakeRestoreRunner, FixedClock, FixedIds,
    };
    use crate::connections::application::fakes::{FakeRepository, FakeSecrets, FakeSessionUnlocks};
    use crate::connections::application::ConnectionWriter;
    use crate::connections::domain::{
        ConnectionId, ConnectionName, ConnectionProfile, Environment, ServerTarget, SqlitePath,
    };

    fn profile(environment: Environment) -> ConnectionProfile {
        ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            SqlitePath::new("/tmp/shop.sqlite").expect("ruta"),
            environment,
        )
        .expect("perfil")
    }

    fn dto(typed: Option<&str>) -> RestoreRequestDto {
        RestoreRequestDto {
            connection: "conn-1".to_owned(),
            source: "/tmp/copia.sqlite".to_owned(),
            format: DumpFormatDto::SqliteFile,
            destination: None,
            confirm_typed: typed.map(str::to_owned),
        }
    }

    struct Harness {
        handler: StartRestoreHandler,
        jobs: Arc<FakeJobs>,
        dumps: Arc<FakeBackupRunner>,
        restores: Arc<FakeRestoreRunner>,
        session: Arc<FakeSessionUnlocks>,
    }

    fn harness(environment: Environment) -> Harness {
        let repository = Arc::new(FakeRepository::default());
        repository
            .save(&profile(environment))
            .expect("perfil guardado");
        let jobs = Arc::new(FakeJobs::default());
        let dumps = Arc::new(FakeBackupRunner::returning_ok());
        let restores = Arc::new(FakeRestoreRunner::returning_ok());
        let session = Arc::new(FakeSessionUnlocks::default());
        let handler = StartRestoreHandler::new(
            repository,
            Arc::new(FakeSecrets::default()),
            dumps.clone(),
            restores.clone(),
            jobs.clone(),
            jobs.clone(),
            session.clone(),
            Arc::new(FixedClock),
            Arc::new(FixedIds("job-1")),
        );
        Harness {
            handler,
            jobs,
            dumps,
            restores,
            session,
        }
    }

    #[test]
    fn f_18_2_locked_connections_require_a_session_unlock() {
        let harness = harness(Environment::Prod);

        let error = pollster::block_on(
            harness
                .handler
                .handle(StartRestore(dto(Some("Tienda"))), &Ctx::new()),
        )
        .expect_err("sin desbloqueo");

        assert_eq!(error.code(), "backup.read-only");
        assert_eq!(harness.restores.calls(), 0);
        assert_eq!(harness.dumps.calls(), 0);
    }

    #[test]
    fn f_18_2_production_requires_the_exact_typed_name() {
        let harness = harness(Environment::Prod);
        harness
            .session
            .unlock(&ConnectionId::new("conn-1").expect("id"))
            .expect("desbloqueo");

        let error = pollster::block_on(
            harness
                .handler
                .handle(StartRestore(dto(Some("otra"))), &Ctx::new()),
        )
        .expect_err("nombre incorrecto");

        assert_eq!(error.code(), "backup.confirmation-required");
        assert_eq!(
            error.details().get("expected").map(String::as_str),
            Some("Tienda")
        );
        assert_eq!(harness.restores.calls(), 0);
        assert_eq!(harness.dumps.calls(), 0);
    }

    #[test]
    fn f_18_2_production_copies_first_and_then_restores() {
        let harness = harness(Environment::Prod);
        harness
            .session
            .unlock(&ConnectionId::new("conn-1").expect("id"))
            .expect("desbloqueo");

        let id = pollster::block_on(
            harness
                .handler
                .handle(StartRestore(dto(Some("Tienda"))), &Ctx::new()),
        )
        .expect("restauración");

        assert_eq!(id.as_str(), "job-1");
        assert_eq!(harness.dumps.calls(), 1, "copia previa en producción");
        assert_eq!(harness.restores.calls(), 1);
        let copy = harness.dumps.requests().remove(0);
        assert_eq!(copy.format(), DumpFormat::SqliteFile);
        assert!(copy.destination().contains(".pre-restore-"));
        let job = harness.jobs.get("job-1").expect("job").expect("existe");
        assert_eq!(job.state(), crate::backup::domain::JobState::Done);
        assert!(job.artifact().is_none(), "restaurar no produce artefacto");
        assert_eq!(
            harness
                .jobs
                .list(&ConnectionId::new("conn-1").expect("id"))
                .expect("historial")
                .len(),
            1,
            "la copia previa queda en el historial"
        );
    }

    #[test]
    fn f_18_2_dev_restore_does_not_copy_first() {
        let harness = harness(Environment::Dev);

        pollster::block_on(harness.handler.handle(StartRestore(dto(None)), &Ctx::new()))
            .expect("restauración");

        assert_eq!(harness.dumps.calls(), 0);
        assert_eq!(harness.restores.calls(), 1);
    }

    #[derive(Default)]
    struct RecordingInvalidator(std::sync::Mutex<Vec<String>>);

    impl crate::query::application::SessionInvalidator for RecordingInvalidator {
        fn invalidate(&self, connection: &ConnectionId) {
            self.0
                .lock()
                .expect("lock")
                .push(connection.as_str().to_owned());
        }
    }

    #[test]
    fn f_18_2_issue_69_restore_invalidates_cached_sessions_before_and_after() {
        let invalidator = Arc::new(RecordingInvalidator::default());
        let harness = harness(Environment::Dev);
        let handler = harness
            .handler
            .with_session_invalidator(invalidator.clone());

        pollster::block_on(handler.handle(StartRestore(dto(None)), &Ctx::new()))
            .expect("restauración");

        assert_eq!(
            invalidator.0.lock().expect("lock").clone(),
            vec!["conn-1".to_owned(), "conn-1".to_owned()],
            "se cierran las sesiones antes del reemplazo y se descartan después"
        );
    }

    #[test]
    fn f_18_2_a_failed_restore_marks_the_job_failed() {
        let repository = Arc::new(FakeRepository::default());
        repository
            .save(&profile(Environment::Dev))
            .expect("perfil guardado");
        let jobs = Arc::new(FakeJobs::default());
        let handler = StartRestoreHandler::new(
            repository,
            Arc::new(FakeSecrets::default()),
            Arc::new(FakeBackupRunner::returning_ok()),
            Arc::new(FakeRestoreRunner::returning_error(DomainError::new(
                "backup.tool-missing",
                "Falta mysql",
            ))),
            jobs.clone(),
            jobs.clone(),
            Arc::new(FakeSessionUnlocks::default()),
            Arc::new(FixedClock),
            Arc::new(FixedIds("job-1")),
        );

        let error = pollster::block_on(handler.handle(StartRestore(dto(None)), &Ctx::new()))
            .expect_err("fallo de restauración");

        assert_eq!(error.code(), "backup.tool-missing");
        assert_eq!(
            error.details().get("job").map(String::as_str),
            Some("job-1")
        );
        assert_eq!(
            jobs.get("job-1").expect("job").expect("existe").state(),
            crate::backup::domain::JobState::Failed
        );
    }

    #[test]
    fn f_18_2_a_failed_previous_copy_aborts_the_restore() {
        let repository = Arc::new(FakeRepository::default());
        repository
            .save(&profile(Environment::Prod))
            .expect("perfil guardado");
        let jobs = Arc::new(FakeJobs::default());
        let session = Arc::new(FakeSessionUnlocks::default());
        session
            .unlock(&ConnectionId::new("conn-1").expect("id"))
            .expect("desbloqueo");
        let restores = Arc::new(FakeRestoreRunner::returning_ok());
        let handler = StartRestoreHandler::new(
            repository,
            Arc::new(FakeSecrets::default()),
            Arc::new(FakeBackupRunner::returning_error(DomainError::new(
                "backup.tool-missing",
                "Falta pg_dump",
            ))),
            restores.clone(),
            jobs.clone(),
            jobs.clone(),
            session,
            Arc::new(FixedClock),
            Arc::new(FixedIds("job-1")),
        );

        let error =
            pollster::block_on(handler.handle(StartRestore(dto(Some("Tienda"))), &Ctx::new()))
                .expect_err("la copia previa falla");

        assert_eq!(error.code(), "backup.tool-missing");
        assert_eq!(restores.calls(), 0, "no se restaura sin copia previa");
        assert_eq!(
            jobs.get("job-1").expect("job").expect("existe").state(),
            crate::backup::domain::JobState::Failed
        );
    }

    #[test]
    fn f_18_2_previous_copy_targets_the_destination_database() {
        let profile = ConnectionProfile::postgres(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            ServerTarget::new(
                "db.local",
                5432,
                Some("shop".to_owned()),
                Some("ana".to_owned()),
            )
            .expect("destino"),
            Environment::Prod,
        )
        .expect("perfil");
        let request = RestoreRequest::new(
            ConnectionId::new("conn-1").expect("id"),
            "/tmp/shop.sql",
            DumpFormat::Sql,
            Some("shop_restore".to_owned()),
            Some("shop_restore".to_owned()),
        )
        .expect("restore");

        let copy = copy_profile(&profile, &request).expect("perfil redirigido");

        assert_eq!(
            copy.location()
                .server_target()
                .and_then(|target| target.database()),
            Some("shop_restore")
        );
        assert_eq!(
            profile
                .location()
                .server_target()
                .and_then(|target| target.database()),
            Some("shop"),
            "el perfil original no se muta"
        );
    }

    #[test]
    fn f_18_2_previous_copy_keeps_the_source_directory_and_format() {
        assert_eq!(
            previous_copy_destination("/tmp/shop.sql", DumpFormat::Sql, 123),
            "/tmp/shop.pre-restore-123.sql"
        );
        assert_eq!(
            previous_copy_destination("copia.dump", DumpFormat::SqliteFile, 9),
            "copia.pre-restore-9.sqlite"
        );
    }
}
