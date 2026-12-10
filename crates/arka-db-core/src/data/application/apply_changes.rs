// SPDX-License-Identifier: GPL-3.0-or-later

//! Aplicar cambios de filas con seguridad (F-08.2, F-08.3, F-08.4).

use std::sync::Arc;

use arka_db_contract::data as data_dto;

use crate::connections::application::{ConnectionReader, SecretReader, SessionUnlocks};
use crate::connections::domain::ConnectionId;
use crate::data::application::{apply_result_to_dto, change_from_dto, DataWriter};
use crate::data::domain::{DataApplyRequest, RowPatch};
use crate::history::application::{AuditEvent, AuditTrail};
use crate::history::domain::{AuditOutcome, AuditRisk};
use crate::shared::{AppResult, Ctx, DomainError, Handler};

pub struct ApplyDataChangesHandler {
    repository: Arc<dyn ConnectionReader>,
    secrets: Arc<dyn SecretReader>,
    writer: Arc<dyn DataWriter>,
    /// Desbloqueo de escritura por sesión (F-01.3). Sin él, producción sigue bloqueada.
    session: Option<Arc<dyn SessionUnlocks>>,
    /// Auditoría de la mutación (F-11.3, #68).
    audit: Option<AuditTrail>,
}

impl ApplyDataChangesHandler {
    pub fn new(
        repository: Arc<dyn ConnectionReader>,
        secrets: Arc<dyn SecretReader>,
        writer: Arc<dyn DataWriter>,
    ) -> Self {
        Self {
            repository,
            secrets,
            writer,
            session: None,
            audit: None,
        }
    }

    /// Registra cada `data.apply` que llega al motor en la auditoría local.
    pub fn with_audit(mut self, audit: AuditTrail) -> Self {
        self.audit = Some(audit);
        self
    }

    /// Habilita el desbloqueo explícito de la sesión actual para escribir en producción.
    pub fn with_session_unlocks(mut self, session: Arc<dyn SessionUnlocks>) -> Self {
        self.session = Some(session);
        self
    }
}

#[async_trait::async_trait]
impl Handler<data_dto::DataApply> for ApplyDataChangesHandler {
    async fn handle(
        &self,
        message: data_dto::DataApply,
        ctx: &Ctx,
    ) -> AppResult<data_dto::DataApplyResultDto> {
        let connection = ConnectionId::new(message.connection)?;
        let mut profile = self.repository.find(&connection)?.ok_or_else(|| {
            DomainError::new("data.connection-not-found", "La conexión no existe")
                .with_detail("connection", connection.as_str())
        })?;

        if profile.read_only().is_locked() {
            match &self.session {
                Some(session) if session.is_unlocked(profile.id()) => {
                    profile = profile.with_session_unlock();
                }
                _ => {
                    return Err(DomainError::new(
                        "data.read-only",
                        "La conexión está en solo lectura: desbloquea la sesión para editar datos",
                    )
                    .with_detail("connection", profile.id().as_str()));
                }
            }
        }

        if profile.environment().is_production()
            && message.confirm_typed.as_deref() != Some(profile.name().as_str())
        {
            return Err(DomainError::new(
                "data.confirmation-required",
                "La confirmación tipada no coincide con el nombre de la conexión",
            )
            .with_detail("connection", profile.id().as_str())
            .with_detail("expected", profile.name().as_str()));
        }

        let mut patches = Vec::with_capacity(message.changes.len());
        for row in message.changes {
            let primary_key = row
                .primary_key
                .into_iter()
                .map(change_from_dto)
                .collect::<AppResult<Vec<_>>>()?;
            let changes = row
                .changes
                .into_iter()
                .map(change_from_dto)
                .collect::<AppResult<Vec<_>>>()?;
            let expected = row
                .expected
                .into_iter()
                .map(change_from_dto)
                .collect::<AppResult<Vec<_>>>()?;
            patches.push(RowPatch::new(primary_key, changes)?.with_expected(expected)?);
        }

        let request = DataApplyRequest::new(
            message.database,
            message.schema,
            message.table,
            patches,
            message.confirm_typed,
        )?;

        let secrets = self.secrets.resolve(&profile)?;
        let started = self.audit.as_ref().map(AuditTrail::now);
        let result = self.writer.apply(&profile, &secrets, &request, ctx).await;
        if let (Some(audit), Some(started)) = (&self.audit, started) {
            let risk = if request.patches().iter().any(RowPatch::is_delete) {
                AuditRisk::Destructive
            } else {
                AuditRisk::Write
            };
            audit.record(
                started,
                AuditEvent {
                    connection: profile.id().as_str().to_owned(),
                    action: "data.apply",
                    // La vista previa usa placeholders: nunca lleva valores.
                    sql_redacted: result
                        .as_ref()
                        .ok()
                        .map(|result| result.sql_preview().to_owned()),
                    risk,
                    rows: result.as_ref().ok().map(|result| result.affected()),
                    outcome: match &result {
                        Ok(_) => AuditOutcome::Success,
                        Err(_) if ctx.is_cancelled() => AuditOutcome::Cancelled,
                        Err(_) => AuditOutcome::Error,
                    },
                    origin: "data",
                },
            );
        }
        Ok(apply_result_to_dto(&result?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Mutex;

    use arka_db_contract::data::{ColumnChangeDto, RowChangeDto};
    use arka_db_contract::query::CellValueDto;

    use crate::connections::application::fakes::{FakeRepository, FakeSecrets, FakeSessionUnlocks};
    use crate::connections::application::ConnectionWriter;
    use crate::connections::domain::{
        ConnectionName, ConnectionProfile, ConnectionSecrets, Environment, SqlitePath,
    };
    use crate::data::domain::{DataApplyRequest as DomainApplyRequest, DataApplyResult};
    use crate::history::domain::{AuditOutcome, AuditRisk};
    use crate::query::CellValue;

    #[derive(Default)]
    struct FakeWriter {
        requests: Mutex<Vec<DomainApplyRequest>>,
        reject: bool,
    }

    impl FakeWriter {
        fn rejecting() -> Self {
            Self {
                reject: true,
                ..Self::default()
            }
        }
    }

    #[async_trait::async_trait]
    impl DataWriter for FakeWriter {
        async fn apply(
            &self,
            _profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            request: &DomainApplyRequest,
            _ctx: &Ctx,
        ) -> AppResult<DataApplyResult> {
            if self.reject {
                return Err(DomainError::new("data.execution-failed", "fallo simulado"));
            }
            self.requests.lock().expect("lock").push(request.clone());
            DataApplyResult::new(
                1,
                "UPDATE \"customers\" SET \"name\" = $1 WHERE \"id\" = $2",
            )
        }
    }

    fn profile(environment: Environment) -> ConnectionProfile {
        ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            SqlitePath::new("/tmp/shop.db").expect("ruta"),
            environment,
        )
        .expect("perfil")
    }

    fn handler(profile: ConnectionProfile, writer: Arc<FakeWriter>) -> ApplyDataChangesHandler {
        let repository = Arc::new(FakeRepository::default());
        repository.save(&profile).expect("guardar");
        ApplyDataChangesHandler::new(repository, Arc::new(FakeSecrets::default()), writer)
    }

    fn message(confirm_typed: Option<&str>) -> data_dto::DataApply {
        data_dto::DataApply {
            connection: "conn-1".to_owned(),
            database: String::new(),
            schema: String::new(),
            table: "customers".to_owned(),
            changes: vec![RowChangeDto {
                primary_key: vec![ColumnChangeDto {
                    column: "id".to_owned(),
                    value: CellValueDto::Int(7),
                }],
                changes: vec![ColumnChangeDto {
                    column: "name".to_owned(),
                    value: CellValueDto::Text("Ana".to_owned()),
                }],
                expected: Vec::new(),
            }],
            confirm_typed: confirm_typed.map(str::to_owned),
        }
    }

    #[test]
    fn f_08_2_apply_maps_the_request_and_returns_the_preview() {
        let writer = Arc::new(FakeWriter::default());
        let handler = handler(profile(Environment::Dev), Arc::clone(&writer));

        let result =
            pollster::block_on(handler.handle(message(None), &Ctx::new())).expect("aplicar");

        assert_eq!(result.affected, 1);
        assert!(result.sql_preview.contains("$1"));

        let requests = writer.requests.lock().expect("lock").clone();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].table(), "customers");
        assert_eq!(requests[0].patches().len(), 1);
        assert_eq!(
            requests[0].patches()[0].primary_key()[0].value(),
            &CellValue::Int(7)
        );
    }

    #[test]
    fn f_08_4_issue_67_original_values_reach_the_writer() {
        let writer = Arc::new(FakeWriter::default());
        let handler = handler(profile(Environment::Dev), Arc::clone(&writer));
        let mut message = message(None);
        message.changes[0].expected = vec![ColumnChangeDto {
            column: "name".to_owned(),
            value: CellValueDto::Text("Eva".to_owned()),
        }];

        pollster::block_on(handler.handle(message, &Ctx::new())).expect("aplicar");

        let requests = writer.requests.lock().expect("lock").clone();
        let expected = requests[0].patches()[0].expected();
        assert_eq!(expected.len(), 1);
        assert_eq!(expected[0].column(), "name");
        assert_eq!(expected[0].value(), &CellValue::Text("Eva".to_owned()));
    }

    #[test]
    fn f_11_3_issue_68_data_apply_is_audited_with_the_redacted_preview() {
        let (trail, store) = crate::history::application::audit_test_support::trail();
        let writer = Arc::new(FakeWriter::default());
        let handler = handler(profile(Environment::Dev), Arc::clone(&writer)).with_audit(trail);

        pollster::block_on(handler.handle(message(None), &Ctx::new())).expect("aplicar");

        let entries = store.audit.lock().expect("lock").clone();
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry.action(), "data.apply");
        assert_eq!(entry.connection(), Some("conn-1"));
        assert_eq!(entry.risk(), AuditRisk::Write);
        assert_eq!(entry.outcome(), AuditOutcome::Success);
        assert_eq!(entry.rows(), Some(1));
        let sql = entry.sql_redacted().expect("sql");
        assert!(sql.contains("$1") && !sql.contains("Ana"), "{sql}");
    }

    #[test]
    fn f_11_3_issue_68_failed_and_destructive_data_apply_are_audited() {
        let (trail, store) = crate::history::application::audit_test_support::trail();
        let handler =
            handler(profile(Environment::Dev), Arc::new(FakeWriter::rejecting())).with_audit(trail);
        let mut delete = message(None);
        delete.changes[0].changes.clear();

        pollster::block_on(handler.handle(delete, &Ctx::new())).expect_err("fallo");

        let entries = store.audit.lock().expect("lock").clone();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].risk(), AuditRisk::Destructive);
        assert_eq!(entries[0].outcome(), AuditOutcome::Error);
        assert_eq!(entries[0].sql_redacted(), None);
    }

    #[test]
    fn f_08_2_locked_connections_never_reach_the_writer() {
        let writer = Arc::new(FakeWriter::default());
        let handler = handler(profile(Environment::Prod), Arc::clone(&writer));

        let error = pollster::block_on(handler.handle(message(None), &Ctx::new()))
            .expect_err("solo lectura");

        assert_eq!(error.code(), "data.read-only");
        assert!(writer.requests.lock().expect("lock").is_empty());
    }

    #[test]
    fn f_08_4_production_requires_the_exact_connection_name() {
        let writer = Arc::new(FakeWriter::default());
        let session = Arc::new(FakeSessionUnlocks::default());
        session
            .unlock(&ConnectionId::new("conn-1").expect("id"))
            .expect("desbloqueo");
        let handler =
            handler(profile(Environment::Prod), Arc::clone(&writer)).with_session_unlocks(session);

        let error = pollster::block_on(handler.handle(message(None), &Ctx::new()))
            .expect_err("falta confirmación");
        assert_eq!(error.code(), "data.confirmation-required");

        let error = pollster::block_on(handler.handle(message(Some("otra")), &Ctx::new()))
            .expect_err("nombre incorrecto");
        assert_eq!(error.code(), "data.confirmation-required");
        assert!(writer.requests.lock().expect("lock").is_empty());

        pollster::block_on(handler.handle(message(Some("Tienda")), &Ctx::new()))
            .expect("nombre exacto");
        assert_eq!(writer.requests.lock().expect("lock").len(), 1);
    }

    #[test]
    fn f_08_3_apply_without_rows_is_rejected_before_the_writer() {
        let writer = Arc::new(FakeWriter::default());
        let handler = handler(profile(Environment::Dev), Arc::clone(&writer));
        let mut message = message(None);
        message.changes.clear();

        let error =
            pollster::block_on(handler.handle(message, &Ctx::new())).expect_err("sin cambios");
        assert_eq!(error.code(), "data.no-changes");
        assert!(writer.requests.lock().expect("lock").is_empty());
    }

    #[test]
    fn f_08_3_apply_requires_a_primary_key() {
        let writer = Arc::new(FakeWriter::default());
        let handler = handler(profile(Environment::Dev), Arc::clone(&writer));
        let mut message = message(None);
        message.changes[0].primary_key.clear();

        let error = pollster::block_on(handler.handle(message, &Ctx::new())).expect_err("sin PK");
        assert_eq!(error.code(), "data.primary-key-required");
        assert!(writer.requests.lock().expect("lock").is_empty());
    }

    #[test]
    fn f_08_2_writer_errors_are_propagated() {
        let writer = Arc::new(FakeWriter::rejecting());
        let handler = handler(profile(Environment::Dev), writer);

        let error = pollster::block_on(handler.handle(message(None), &Ctx::new()))
            .expect_err("error del motor");
        assert_eq!(error.code(), "data.execution-failed");
    }
}
