// SPDX-License-Identifier: GPL-3.0-or-later

//! Ejecutar una sentencia SQL (F-06.4, F-07.1, F-07.2).
//!
//! El handler valida solo lectura y SQL destructivo, mide la duración con `Clock`, delega en
//! [`QueryExecutor`] y emite `query.finished` o `query.failed`. El adaptador es quien emite
//! `query.started` y `query.rows` mientras hace streaming.

use std::sync::Arc;

use arka_db_contract::query::{ExecuteQuery, QUERY_FAILED, QUERY_FINISHED};
use arka_db_contract::{MutationId, StreamEvent};

use crate::connections::application::{ConnectionRepository, SecretStore, SessionUnlocks};
use crate::connections::domain::{ConnectionId, ReadOnlyPolicy};
use crate::query::application::{error_dto, summary_to_dto, QueryExecutor};
use crate::query::domain::{QueryOptions, SqlStatement};
use crate::shared::{AppResult, Clock, Ctx, DomainError, Handler, IdGenerator};

pub struct ExecuteQueryHandler {
    repository: Arc<dyn ConnectionRepository>,
    secrets: Arc<dyn SecretStore>,
    executor: Arc<dyn QueryExecutor>,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn IdGenerator>,
    session: Arc<dyn SessionUnlocks>,
}

impl ExecuteQueryHandler {
    pub fn new(
        repository: Arc<dyn ConnectionRepository>,
        secrets: Arc<dyn SecretStore>,
        executor: Arc<dyn QueryExecutor>,
        clock: Arc<dyn Clock>,
        ids: Arc<dyn IdGenerator>,
        session: Arc<dyn SessionUnlocks>,
    ) -> Self {
        Self {
            repository,
            secrets,
            executor,
            clock,
            ids,
            session,
        }
    }

    async fn run(&self, message: ExecuteQuery, ctx: &Ctx) -> AppResult<MutationId> {
        let connection = ConnectionId::new(message.connection)?;
        let mut profile = self.repository.find(&connection)?.ok_or_else(|| {
            DomainError::new("connections.not-found", "La conexión no existe")
                .with_detail("connection", connection.as_str())
        })?;
        let statement = SqlStatement::new(message.sql)?;

        if profile.read_only().is_locked() && statement.is_write() {
            if self.session.is_unlocked(profile.id()) {
                profile = profile.with_read_only(ReadOnlyPolicy::Writable);
            } else {
                return Err(DomainError::new(
                    "query.read-only",
                    "La conexión está en solo lectura: desbloquea la sesión para ejecutar escrituras",
                )
                .with_detail("connection", profile.id().as_str()));
            }
        }

        let secrets = self.secrets.resolve(&profile)?;

        if statement.is_destructive() && !message.confirm_destructive {
            return Err(DomainError::new(
                "query.confirmation-required",
                "La sentencia es destructiva: revisa el SQL y confirma antes de ejecutarla",
            )
            .with_detail("kind", statement.kind().as_str()));
        }

        let started = self.clock.now().as_unix_millis();
        let options = QueryOptions::from_optional(message.max_rows);
        let outcome = self
            .executor
            .execute(&profile, &secrets, &statement, options, ctx)
            .await?;

        let elapsed = self.clock.now().as_unix_millis().saturating_sub(started);
        let outcome = outcome.with_duration_ms(u64::try_from(elapsed).unwrap_or(u64::MAX));

        let payload = serde_json::to_value(summary_to_dto(&outcome)).map_err(|error| {
            DomainError::new(
                "query.serialization-failed",
                "No se pudo serializar el resumen de la consulta",
            )
            .with_detail("cause", error.to_string())
        })?;
        ctx.emit(StreamEvent::new(QUERY_FINISHED, payload));

        Ok(MutationId::new(self.ids.next_id()))
    }
}

#[async_trait::async_trait]
impl Handler<ExecuteQuery> for ExecuteQueryHandler {
    async fn handle(&self, message: ExecuteQuery, ctx: &Ctx) -> AppResult<MutationId> {
        match self.run(message, ctx).await {
            Ok(id) => Ok(id),
            Err(error) => {
                if let Ok(payload) = serde_json::to_value(error_dto(&error)) {
                    ctx.emit(StreamEvent::new(QUERY_FAILED, payload));
                }
                Err(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
    use std::sync::Mutex;

    use arka_db_contract::connection::UnlockConnection;
    use arka_db_contract::query::{QUERY_FINISHED, QUERY_PHASE, QUERY_STARTED};
    use serde_json::json;

    use crate::connections::application::fakes::{FakeRepository, FakeSecrets, FakeSessionUnlocks};
    use crate::connections::application::UnlockConnectionHandler;
    use crate::connections::domain::{
        ConnectionName, ConnectionProfile, ConnectionSecrets, Environment, SqlitePath,
    };
    use crate::query::domain::{
        ColumnMeta, PhaseStatus, PhaseTiming, QueryOutcome, QueryPhase, StatementKind,
    };
    use crate::shared::{EventSink, Timestamp};

    fn profile(environment: Environment) -> ConnectionProfile {
        ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            SqlitePath::new("/tmp/shop.db").expect("ruta"),
            environment,
        )
        .expect("perfil")
    }

    fn outcome(cancelled: bool) -> QueryOutcome {
        let column = ColumnMeta::new("id", "INTEGER", false).expect("columna");
        QueryOutcome::new(vec![column], 1, None, 0, cancelled, StatementKind::Select)
    }

    fn phased_outcome(cancelled: bool) -> QueryOutcome {
        outcome(cancelled).with_phases(vec![
            PhaseTiming::new(QueryPhase::Connect, PhaseStatus::Done, Some(2), None),
            PhaseTiming::new(
                QueryPhase::Prepare,
                PhaseStatus::Skipped,
                None,
                Some("protocolo simple".to_owned()),
            ),
        ])
    }

    fn message(sql: &str, confirm_destructive: bool) -> ExecuteQuery {
        ExecuteQuery {
            connection: "conn-1".to_owned(),
            sql: sql.to_owned(),
            max_rows: Some(50),
            confirm_destructive,
        }
    }

    struct FakeExecutor {
        result: Mutex<Option<AppResult<QueryOutcome>>>,
        calls: AtomicU32,
        options: Mutex<Vec<QueryOptions>>,
    }

    impl FakeExecutor {
        fn returning(outcome: QueryOutcome) -> Self {
            Self {
                result: Mutex::new(Some(Ok(outcome))),
                calls: AtomicU32::new(0),
                options: Mutex::new(Vec::new()),
            }
        }

        fn failing(error: DomainError) -> Self {
            Self {
                result: Mutex::new(Some(Err(error))),
                calls: AtomicU32::new(0),
                options: Mutex::new(Vec::new()),
            }
        }

        fn calls(&self) -> u32 {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait::async_trait]
    impl QueryExecutor for FakeExecutor {
        async fn execute(
            &self,
            _profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            _statement: &SqlStatement,
            options: QueryOptions,
            _ctx: &Ctx,
        ) -> AppResult<QueryOutcome> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.options.lock().expect("lock").push(options);
            self.result
                .lock()
                .expect("lock")
                .clone()
                .unwrap_or_else(|| {
                    Err(DomainError::new(
                        "test.no-outcome",
                        "El fake no tiene resultado",
                    ))
                })
        }
    }

    struct StepClock {
        next: AtomicI64,
    }

    impl StepClock {
        fn starting_at(millis: i64) -> Self {
            Self {
                next: AtomicI64::new(millis),
            }
        }
    }

    impl Clock for StepClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_unix_millis(self.next.fetch_add(10, Ordering::SeqCst))
        }
    }

    struct FixedIds(&'static str);

    impl IdGenerator for FixedIds {
        fn next_id(&self) -> String {
            self.0.to_owned()
        }
    }

    #[derive(Default)]
    struct RecordingSink {
        events: Mutex<Vec<StreamEvent>>,
    }

    impl EventSink for RecordingSink {
        fn emit(&self, event: StreamEvent) {
            self.events.lock().expect("lock").push(event);
        }
    }

    fn handler(
        executor: Arc<FakeExecutor>,
        environment: Environment,
    ) -> (ExecuteQueryHandler, Arc<StepClock>) {
        let repository = Arc::new(FakeRepository::default());
        repository
            .save(&profile(environment))
            .expect("perfil guardado");
        let clock = Arc::new(StepClock::starting_at(1_000));

        let handler = ExecuteQueryHandler::new(
            repository,
            Arc::new(FakeSecrets::default()),
            executor,
            clock.clone(),
            Arc::new(FixedIds("mut-1")),
            Arc::new(FakeSessionUnlocks::default()),
        );

        (handler, clock)
    }

    #[test]
    fn f_07_1_read_only_connections_block_writes() {
        let executor = Arc::new(FakeExecutor::returning(outcome(false)));
        let (handler, _clock) = handler(executor.clone(), Environment::Prod);

        let error =
            pollster::block_on(handler.handle(message("DELETE FROM customers", true), &Ctx::new()))
                .expect_err("la conexión de producción está bloqueada");

        assert_eq!(error.code(), "query.read-only");
        assert_eq!(executor.calls(), 0, "no se llega a ejecutar nada");
    }

    #[test]
    fn f_01_3_unlock_requires_the_exact_name_and_then_allows_writes() {
        let executor = Arc::new(FakeExecutor::returning(outcome(false)));
        let repository = Arc::new(FakeRepository::default());
        let session = Arc::new(FakeSessionUnlocks::default());
        repository
            .save(&profile(Environment::Prod))
            .expect("perfil guardado");

        let unlock = UnlockConnectionHandler::new(repository.clone(), session.clone());
        let error = pollster::block_on(unlock.handle(
            UnlockConnection {
                connection: "conn-1".to_owned(),
                confirmation: "otra".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect_err("confirmación incorrecta");
        assert_eq!(error.code(), "connections.unlock-confirmation");
        assert_eq!(executor.calls(), 0);

        pollster::block_on(unlock.handle(
            UnlockConnection {
                connection: "conn-1".to_owned(),
                confirmation: "Tienda".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect("desbloqueo");

        let handler = ExecuteQueryHandler::new(
            repository,
            Arc::new(FakeSecrets::default()),
            executor.clone(),
            Arc::new(StepClock::starting_at(1_000)),
            Arc::new(FixedIds("mut-1")),
            session,
        );
        pollster::block_on(handler.handle(message("DELETE FROM customers", true), &Ctx::new()))
            .expect("escritura permitida tras desbloquear");
        assert_eq!(executor.calls(), 1);
    }

    #[test]
    fn f_06_4_destructive_sql_requires_explicit_confirmation() {
        let executor = Arc::new(FakeExecutor::returning(outcome(false)));
        let (handler, _clock) = handler(executor.clone(), Environment::Dev);

        let error =
            pollster::block_on(handler.handle(message("DROP TABLE customers", false), &Ctx::new()))
                .expect_err("falta la confirmación");

        assert_eq!(error.code(), "query.confirmation-required");
        assert_eq!(executor.calls(), 0);
    }

    #[test]
    fn f_07_1_success_emits_query_finished_and_returns_a_mutation_id() {
        let executor = Arc::new(FakeExecutor::returning(outcome(false)));
        let (handler, _clock) = handler(executor.clone(), Environment::Dev);
        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());

        let id =
            pollster::block_on(handler.handle(message("SELECT id FROM customers", false), &ctx))
                .expect("consulta válida");

        assert_eq!(id.as_str(), "mut-1");
        assert_eq!(executor.calls(), 1);
        assert_eq!(executor.options.lock().expect("lock")[0].max_rows, 50);

        let events = sink.events.lock().expect("lock").clone();
        assert_eq!(events.len(), 1, "solo el resumen final");
        assert_eq!(events[0].kind, QUERY_FINISHED);
        assert_eq!(events[0].payload["rows"], json!(1));
        assert_eq!(events[0].payload["durationMs"], json!(10));
        assert_eq!(events[0].payload["cancelled"], json!(false));
        assert_eq!(events[0].payload["kind"], json!("select"));
    }

    #[test]
    fn f_07_7_success_includes_phases_in_the_final_summary() {
        let executor = Arc::new(FakeExecutor::returning(phased_outcome(false)));
        let (handler, _clock) = handler(executor, Environment::Dev);
        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());

        pollster::block_on(handler.handle(message("SELECT id FROM customers", false), &ctx))
            .expect("consulta válida");

        let events = sink.events.lock().expect("lock").clone();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, QUERY_FINISHED);
        assert_eq!(events[0].payload["durationMs"], json!(10));
        assert_eq!(events[0].payload["phases"][0]["phase"], json!("connect"));
        assert_eq!(events[0].payload["phases"][0]["status"], json!("done"));
        assert_eq!(events[0].payload["phases"][1]["phase"], json!("prepare"));
        assert_eq!(events[0].payload["phases"][1]["status"], json!("skipped"));
        assert_eq!(
            events[0].payload["phases"][1]["detail"],
            json!("protocolo simple")
        );
    }

    #[test]
    fn f_07_2_cancelled_queries_are_reported_in_the_summary() {
        let executor = Arc::new(FakeExecutor::returning(phased_outcome(true)));
        let (handler, _clock) = handler(executor, Environment::Dev);
        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());

        pollster::block_on(handler.handle(message("SELECT 1", false), &ctx))
            .expect("consulta cancelada");

        let events = sink.events.lock().expect("lock").clone();
        assert_eq!(events[0].kind, QUERY_FINISHED);
        assert_eq!(events[0].payload["cancelled"], json!(true));
        assert_eq!(
            events[0].payload["phases"].as_array().map(Vec::len),
            Some(2),
            "la cancelación conserva las fases completadas"
        );
    }

    #[test]
    fn f_07_7_errors_do_not_invent_phases() {
        let executor = Arc::new(FakeExecutor::failing(DomainError::new(
            "pg.syntax_error",
            "La sentencia no compila",
        )));
        let (handler, _clock) = handler(executor, Environment::Dev);
        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());

        pollster::block_on(handler.handle(message("SELECT FROM", false), &ctx))
            .expect_err("el motor falló");

        let events = sink.events.lock().expect("lock").clone();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, QUERY_FAILED);
        assert!(
            events.iter().all(|event| event.kind != QUERY_PHASE),
            "el handler no inventa fases de motor"
        );
    }

    #[test]
    fn f_07_2_executor_errors_emit_query_failed_and_are_returned() {
        let executor = Arc::new(FakeExecutor::failing(
            DomainError::new("pg.unknown_table", "No existe la tabla")
                .with_detail("table", "customers"),
        ));
        let (handler, _clock) = handler(executor, Environment::Dev);
        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());

        let error =
            pollster::block_on(handler.handle(message("SELECT * FROM customers", false), &ctx))
                .expect_err("el motor falló");

        assert_eq!(error.code(), "pg.unknown_table");
        let events = sink.events.lock().expect("lock").clone();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, QUERY_FAILED);
        assert_eq!(events[0].payload["code"], json!("pg.unknown_table"));
        assert_eq!(events[0].payload["details"]["table"], json!("customers"));
    }

    // El handler no emite el arranque ni las filas: es responsabilidad del adaptador.
    #[test]
    fn f_07_1_started_and_rows_events_belong_to_the_executor() {
        let executor = Arc::new(FakeExecutor::returning(outcome(false)));
        let (handler, _clock) = handler(executor, Environment::Dev);
        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());

        pollster::block_on(handler.handle(message("SELECT 1", false), &ctx)).expect("consulta");

        let events = sink.events.lock().expect("lock").clone();
        assert!(events.iter().all(|event| event.kind != QUERY_STARTED));
        assert!(events.iter().all(|event| event.kind != "query.rows"));
    }
}
