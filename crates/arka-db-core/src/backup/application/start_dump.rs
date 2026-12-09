// SPDX-License-Identifier: GPL-3.0-or-later

//! `backup.dump.start`: crea el trabajo, ejecuta el dump y guarda el artefacto (F-18.1).

use std::sync::Arc;

use arka_db_contract::backup::StartDump;
use arka_db_contract::MutationId;

use crate::backup::application::dto::dump_request_from_dto;
use crate::backup::application::support::{elapsed_ms, with_job};
use crate::backup::application::{BackupHistory, BackupJobStore, BackupRunner};
use crate::backup::domain::{BackupJob, DumpRequest, JobKind};
use crate::connections::application::{ConnectionReader, SecretReader};
use crate::shared::{AppResult, Clock, Ctx, DomainError, Handler, IdGenerator};

pub struct StartDumpHandler {
    repository: Arc<dyn ConnectionReader>,
    secrets: Arc<dyn SecretReader>,
    runner: Arc<dyn BackupRunner>,
    jobs: Arc<dyn BackupJobStore>,
    history: Arc<dyn BackupHistory>,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn IdGenerator>,
}

impl StartDumpHandler {
    pub fn new(
        repository: Arc<dyn ConnectionReader>,
        secrets: Arc<dyn SecretReader>,
        runner: Arc<dyn BackupRunner>,
        jobs: Arc<dyn BackupJobStore>,
        history: Arc<dyn BackupHistory>,
        clock: Arc<dyn Clock>,
        ids: Arc<dyn IdGenerator>,
    ) -> Self {
        Self {
            repository,
            secrets,
            runner,
            jobs,
            history,
            clock,
            ids,
        }
    }

    async fn run(&self, request: DumpRequest, ctx: &Ctx) -> AppResult<MutationId> {
        let profile = self
            .repository
            .find(request.connection())?
            .ok_or_else(|| missing_connection(request.connection()))?;

        // Un dump es lectura: la política de solo lectura no lo bloquea.
        let secrets = self.secrets.resolve(&profile)?;
        let now = self.clock.now();
        let job = BackupJob::new(
            self.ids.next_id(),
            request.connection().clone(),
            JobKind::Dump,
        )?
        .running(now)?;
        self.jobs.create(&job)?;

        let result = self.runner.dump(&profile, &secrets, &request, ctx).await;
        let duration = elapsed_ms(self.clock.now().as_unix_millis(), now.as_unix_millis());

        match result {
            Ok(artifact) => {
                let done = job.completed(artifact.clone(), duration)?;
                self.jobs.update(&done)?;
                self.history.record(request.connection(), &artifact)?;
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
}

#[async_trait::async_trait]
impl Handler<StartDump> for StartDumpHandler {
    async fn handle(&self, message: StartDump, ctx: &Ctx) -> AppResult<MutationId> {
        let request = dump_request_from_dto(message.0)?;
        self.run(request, ctx).await
    }
}

pub(crate) fn missing_connection(id: &crate::connections::domain::ConnectionId) -> DomainError {
    DomainError::new(
        "backup.connection-not-found",
        "La conexión del trabajo no existe",
    )
    .with_detail("connection", id.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_contract::backup::{DumpContentDto, DumpFormatDto, DumpRequestDto, DumpScopeDto};

    use crate::backup::application::fakes::{FakeBackupRunner, FakeJobs, FixedClock, FixedIds};
    use crate::connections::application::fakes::{FakeRepository, FakeSecrets};
    use crate::connections::application::ConnectionWriter;
    use crate::connections::domain::{
        ConnectionId, ConnectionName, ConnectionProfile, Environment, SqlitePath,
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

    fn dto() -> DumpRequestDto {
        DumpRequestDto {
            connection: "conn-1".to_owned(),
            scope: DumpScopeDto::Database,
            schema: None,
            tables: Vec::new(),
            content: DumpContentDto::SchemaAndData,
            format: DumpFormatDto::SqliteFile,
            destination: "/tmp/shop.sqlite".to_owned(),
            overwrite: false,
        }
    }

    fn handler(
        environment: Environment,
        runner: Arc<FakeBackupRunner>,
    ) -> (StartDumpHandler, Arc<FakeJobs>) {
        let repository = Arc::new(FakeRepository::default());
        repository
            .save(&profile(environment))
            .expect("perfil guardado");
        let jobs = Arc::new(FakeJobs::default());
        let handler = StartDumpHandler::new(
            repository,
            Arc::new(FakeSecrets::default()),
            runner,
            jobs.clone(),
            jobs.clone(),
            Arc::new(FixedClock),
            Arc::new(FixedIds("job-1")),
        );
        (handler, jobs)
    }

    #[test]
    fn f_18_1_dump_is_recorded_and_listed() {
        let runner = Arc::new(FakeBackupRunner::returning_ok());
        let (handler, jobs) = handler(Environment::Dev, runner.clone());
        let ctx = Ctx::new();

        let id = pollster::block_on(handler.handle(StartDump(dto()), &ctx)).expect("dump");

        assert_eq!(id.as_str(), "job-1");
        let job = jobs.get("job-1").expect("job").expect("existe");
        assert_eq!(job.state(), crate::backup::domain::JobState::Done);
        assert!(job.artifact().is_some());
        assert_eq!(
            jobs.list(&ConnectionId::new("conn-1").expect("id"))
                .expect("historial")
                .len(),
            1
        );
        assert_eq!(runner.calls(), 1);
    }

    #[test]
    fn f_18_1_dump_is_reading_and_works_on_a_locked_connection() {
        let runner = Arc::new(FakeBackupRunner::returning_ok());
        let (handler, jobs) = handler(Environment::Prod, runner.clone());

        let id = pollster::block_on(handler.handle(StartDump(dto()), &Ctx::new()))
            .expect("un dump no escribe datos");

        assert_eq!(id.as_str(), "job-1");
        assert_eq!(runner.calls(), 1);
        assert_eq!(
            jobs.get("job-1").expect("job").expect("existe").state(),
            crate::backup::domain::JobState::Done
        );
    }

    #[test]
    fn f_18_1_a_missing_tool_marks_the_job_failed() {
        let runner = Arc::new(FakeBackupRunner::returning_error(
            DomainError::new("backup.tool-missing", "Falta pg_dump").with_detail("tool", "pg_dump"),
        ));
        let (handler, jobs) = handler(Environment::Dev, runner);

        let error = pollster::block_on(handler.handle(StartDump(dto()), &Ctx::new()))
            .expect_err("sin binario");

        assert_eq!(error.code(), "backup.tool-missing");
        assert_eq!(
            error.details().get("job").map(String::as_str),
            Some("job-1")
        );
        let job = jobs.get("job-1").expect("job").expect("existe");
        assert_eq!(job.state(), crate::backup::domain::JobState::Failed);
        assert_eq!(job.error(), Some("Falta pg_dump"));
        assert!(job.artifact().is_none());
        assert!(jobs
            .list(&ConnectionId::new("conn-1").expect("id"))
            .expect("historial")
            .is_empty());
    }

    #[test]
    fn f_18_1_a_cancelled_dump_marks_the_job_cancelled() {
        let runner = Arc::new(FakeBackupRunner::returning_error(DomainError::new(
            "backup.cancelled",
            "La operación se canceló",
        )));
        let (handler, jobs) = handler(Environment::Dev, runner);
        let ctx = Ctx::new();
        ctx.cancel();

        let error =
            pollster::block_on(handler.handle(StartDump(dto()), &ctx)).expect_err("cancelada");

        assert_eq!(error.code(), "backup.cancelled");
        assert_eq!(
            jobs.get("job-1").expect("job").expect("existe").state(),
            crate::backup::domain::JobState::Cancelled
        );
    }

    #[test]
    fn f_18_1_dump_rejects_an_unknown_connection() {
        let repository = Arc::new(FakeRepository::default());
        let jobs = Arc::new(FakeJobs::default());
        let handler = StartDumpHandler::new(
            repository,
            Arc::new(FakeSecrets::default()),
            Arc::new(FakeBackupRunner::returning_ok()),
            jobs.clone(),
            jobs,
            Arc::new(FixedClock),
            Arc::new(FixedIds("job-1")),
        );

        let error = pollster::block_on(handler.handle(StartDump(dto()), &Ctx::new()))
            .expect_err("no existe");

        assert_eq!(error.code(), "backup.connection-not-found");
    }
}
