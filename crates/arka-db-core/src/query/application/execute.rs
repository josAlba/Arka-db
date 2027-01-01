// SPDX-License-Identifier: GPL-3.0-or-later

//! Ejecutar un script SQL sentencia a sentencia (F-06.4, F-07.1, F-07.2, F-07.8).
//!
//! El handler:
//! 1. divide el texto con [`SqlScript`] respetando cadenas, comentarios y `$tag$`;
//! 2. bloquea escrituras en conexiones de solo lectura;
//! 3. exige token de confirmación (y confirmación tipada en producción) para SQL destructivo;
//! 4. ejecuta una sentencia por llamada al [`QueryExecutor`], emitiendo su estado;
//! 5. agrega el resumen final con `statements`, `phases`, tiempos y filas.
//!
//! Los errores de validación previos emiten `query.failed`. Un error de motor durante la
//! ejecución se refleja en la sentencia y en el resumen, sin abortar el comando.

use std::sync::Arc;

use arka_db_contract::query::{
    ExecuteQuery, QueryStatementDto, QueryStatementStateDto, QUERY_FAILED, QUERY_FINISHED,
    QUERY_STATEMENT,
};
use arka_db_contract::{ErrorDto, MutationId, StreamEvent};

use crate::connections::application::{ConnectionReader, SecretReader, SessionUnlocks};
use crate::connections::domain::{ConnectionId, ConnectionProfile, EngineKind};
use crate::query::application::{
    error_dto, statement_to_dto, summary_to_dto, syntax_for, ConfirmationSigner, QueryExecutor,
    QueryRecord, QueryRecordState, QueryRecorder, QueryRisk,
};
use crate::query::domain::{ColumnMeta, QueryOptions, QueryOutcome, SqlScript, StatementKind};
use crate::shared::{redact_secrets, AppResult, Clock, Ctx, DomainError, Handler, IdGenerator};

pub struct ExecuteQueryHandler {
    repository: Arc<dyn ConnectionReader>,
    secrets: Arc<dyn SecretReader>,
    executor: Arc<dyn QueryExecutor>,
    signer: Arc<dyn ConfirmationSigner>,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn IdGenerator>,
    session: Arc<dyn SessionUnlocks>,
    recorder: Arc<dyn QueryRecorder>,
}

impl ExecuteQueryHandler {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        repository: Arc<dyn ConnectionReader>,
        secrets: Arc<dyn SecretReader>,
        executor: Arc<dyn QueryExecutor>,
        signer: Arc<dyn ConfirmationSigner>,
        clock: Arc<dyn Clock>,
        ids: Arc<dyn IdGenerator>,
        session: Arc<dyn SessionUnlocks>,
        recorder: Arc<dyn QueryRecorder>,
    ) -> Self {
        Self {
            repository,
            secrets,
            executor,
            signer,
            clock,
            ids,
            session,
            recorder,
        }
    }

    async fn run(&self, message: ExecuteQuery, ctx: &Ctx) -> AppResult<MutationId> {
        let connection = ConnectionId::new(message.connection.clone())?;
        let mut profile = self.repository.find(&connection)?.ok_or_else(|| {
            DomainError::new("connections.not-found", "La conexión no existe")
                .with_detail("connection", connection.as_str())
        })?;
        let script = SqlScript::parse_with(message.sql.clone(), syntax_for(profile.engine()))?;

        // La comprobación semántica es un error temprano; el motor también abre en solo
        // lectura cuando la sesión está bloqueada (garantía de última línea).
        //
        // Una sesión desbloqueada lo está para todo el script, también para `BEGIN` o `SELECT`:
        // si no, `BEGIN` y el `UPDATE` siguiente caerían en sesiones distintas (ADR-0019).
        if profile.read_only().is_locked() {
            if self.session.is_unlocked(profile.id()) {
                profile = profile.with_session_unlock();
            } else if script.is_write() {
                return Err(DomainError::new(
                    "query.read-only",
                    "La conexión está en solo lectura: desbloquea la sesión para ejecutar escrituras",
                )
                .with_detail("connection", profile.id().as_str()));
            }
        }

        if script.is_destructive() {
            self.confirm(&profile, &message, &script)?;
        }

        // La base abierta en el workspace manda sobre la del perfil. Sin esto, una conexión
        // guardada sin base por defecto ejecuta contra ninguna y el motor responde 1046.
        if let Some(database) = message
            .database
            .as_deref()
            .map(str::trim)
            .filter(|database| !database.is_empty())
        {
            if matches!(
                profile.engine(),
                EngineKind::MySql | EngineKind::MariaDb | EngineKind::Postgres
            ) {
                profile = profile.with_database(database)?;
            }
        }

        let secrets = self.secrets.resolve(&profile)?;
        let options = QueryOptions::from_optional(message.max_rows)
            .with_statement_timeout_ms(message.statement_timeout_ms.unwrap_or(0));
        let started = self.clock.now();

        let mut states: Vec<QueryStatementDto> = script
            .statements()
            .iter()
            .enumerate()
            .map(|(index, statement)| {
                statement_to_dto(index, statement, QueryStatementStateDto::Pending)
            })
            .collect();
        let mut aggregate = Aggregate::default();
        let mut stop = false;

        for (index, statement) in script.statements().iter().enumerate() {
            if stop || ctx.is_cancelled() {
                states[index].state = QueryStatementStateDto::Skipped;
                emit_statement(ctx, &states[index])?;
                continue;
            }

            states[index].state = QueryStatementStateDto::Running;
            emit_statement(ctx, &states[index])?;

            let statement_started = self.clock.now().as_unix_millis();
            let outcome = self
                .executor
                .execute(
                    &profile,
                    &secrets,
                    statement,
                    options.with_script_start(index == 0),
                    ctx,
                )
                .await;
            let elapsed = self
                .clock
                .now()
                .as_unix_millis()
                .saturating_sub(statement_started);
            states[index].duration_ms = Some(u64::try_from(elapsed).unwrap_or(u64::MAX));

            match outcome {
                Ok(outcome) => {
                    states[index].rows = Some(outcome.rows());
                    states[index].affected_rows = outcome.affected_rows();
                    states[index].truncated = outcome.truncated();
                    if outcome.cancelled() || ctx.is_cancelled() {
                        states[index].state = QueryStatementStateDto::Cancelled;
                        aggregate.cancelled = true;
                        stop = true;
                    } else {
                        states[index].state = QueryStatementStateDto::Ok;
                    }
                    aggregate.add(&outcome);
                    emit_statement(ctx, &states[index])?;
                }
                Err(error) => {
                    if ctx.is_cancelled() {
                        states[index].state = QueryStatementStateDto::Cancelled;
                        aggregate.cancelled = true;
                        stop = true;
                    } else {
                        states[index].state = QueryStatementStateDto::Error;
                        states[index].error = Some(error_dto(&error));
                        if !message.continue_on_error {
                            stop = true;
                        }
                    }
                    emit_statement(ctx, &states[index])?;
                }
            }
        }

        let elapsed = self
            .clock
            .now()
            .as_unix_millis()
            .saturating_sub(started.as_unix_millis());
        let kind = aggregate
            .kind
            .or_else(|| {
                script
                    .statements()
                    .first()
                    .map(|statement| statement.kind())
            })
            .unwrap_or(StatementKind::Other);
        let duration_ms = u64::try_from(elapsed).unwrap_or(u64::MAX);

        // El registro es best-effort: la consulta ya terminó y un fallo del almacén local no
        // debe cambiar su resultado. Solo se registra lo que llegó a ejecutarse.
        let record = QueryRecord {
            connection: profile.id().as_str().to_owned(),
            sql_redacted: redact_secrets(&message.sql),
            started_at: started,
            duration_ms,
            rows: aggregate.rows,
            state: record_state(&aggregate, ctx, &states),
            error: states.iter().find_map(|statement| {
                statement
                    .error
                    .as_ref()
                    .map(|error| redact_secrets(&error_text(error)))
            }),
            kind,
            risk: record_risk(&script),
        };
        let _ = self.recorder.record(&record);

        let outcome = QueryOutcome::new(
            aggregate.columns,
            aggregate.rows,
            aggregate.affected_rows,
            0,
            aggregate.cancelled,
            kind,
        )
        .with_phases(aggregate.phases)
        .with_duration_ms(duration_ms);

        let payload = serde_json::to_value(summary_to_dto(&outcome, states)).map_err(|error| {
            DomainError::new(
                "query.serialization-failed",
                "No se pudo serializar el resumen de la consulta",
            )
            .with_detail("cause", error.to_string())
        })?;
        ctx.emit(StreamEvent::new(QUERY_FINISHED, payload));

        Ok(MutationId::new(self.ids.next_id()))
    }

    fn confirm(
        &self,
        profile: &ConnectionProfile,
        message: &ExecuteQuery,
        script: &SqlScript,
    ) -> AppResult<()> {
        let Some(confirmation) = &message.confirmation else {
            return Err(confirmation_required(script));
        };

        if !self
            .signer
            .verify(&confirmation.token, profile.id().as_str(), &message.sql)?
        {
            return Err(confirmation_required(script));
        }

        if profile.environment().is_production() {
            let typed = confirmation.typed.as_deref().unwrap_or_default();
            if typed != profile.name().as_str() {
                return Err(DomainError::new(
                    "query.confirmation-required",
                    "La confirmación tipada no coincide con el nombre de la conexión",
                )
                .with_detail("connection", profile.id().as_str())
                .with_detail("expected", profile.name().as_str())
                .with_detail("typed", typed));
            }
        }

        Ok(())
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

/// Mensaje de la aplicación más la causa que dio el motor: «columna desconocida» sirve, «no se
/// pudo consultar» no (F-07.3).
fn error_text(error: &ErrorDto) -> String {
    match error.details.get("cause") {
        Some(cause) => format!("{}: {cause}", error.message),
        None => error.message.clone(),
    }
}

fn record_state(
    aggregate: &Aggregate,
    ctx: &Ctx,
    states: &[QueryStatementDto],
) -> QueryRecordState {
    if aggregate.cancelled || ctx.is_cancelled() {
        QueryRecordState::Cancelled
    } else if states
        .iter()
        .any(|statement| statement.state == QueryStatementStateDto::Error)
    {
        QueryRecordState::Error
    } else {
        QueryRecordState::Ok
    }
}

fn record_risk(script: &SqlScript) -> QueryRisk {
    if script.is_destructive() {
        QueryRisk::Destructive
    } else if script.is_write() {
        QueryRisk::Write
    } else {
        QueryRisk::Read
    }
}

#[derive(Default)]
struct Aggregate {
    columns: Vec<ColumnMeta>,
    rows: u64,
    affected_rows: Option<u64>,
    cancelled: bool,
    kind: Option<StatementKind>,
    phases: Vec<crate::query::domain::PhaseTiming>,
}

impl Aggregate {
    fn add(&mut self, outcome: &QueryOutcome) {
        self.rows = self.rows.saturating_add(outcome.rows());
        if let Some(affected) = outcome.affected_rows() {
            self.affected_rows = Some(self.affected_rows.unwrap_or(0).saturating_add(affected));
        }
        self.cancelled |= outcome.cancelled();
        // El resumen conserva el último result set y su línea de tiempo; los estados por
        // sentencia viven en `statements`.
        self.columns = outcome.columns().to_vec();
        self.kind = Some(outcome.kind());
        self.phases = outcome.phases().to_vec();
    }
}

fn confirmation_required(script: &SqlScript) -> DomainError {
    let mut index = 0usize;
    let mut range = 0usize..0usize;
    for (candidate, statement) in script.statements().iter().enumerate() {
        if statement.is_destructive() {
            index = candidate;
            range = statement.range();
            break;
        }
    }

    DomainError::new(
        "query.confirmation-required",
        "La sentencia es destructiva: revisa el SQL y confirma antes de ejecutarla",
    )
    .with_detail("statementIndex", index.to_string())
    .with_detail("start", range.start.to_string())
    .with_detail("end", range.end.to_string())
}

fn emit_statement(ctx: &Ctx, statement: &QueryStatementDto) -> AppResult<()> {
    let payload = serde_json::to_value(statement).map_err(|error| {
        DomainError::new(
            "query.serialization-failed",
            "No se pudo serializar el estado de la sentencia",
        )
        .with_detail("cause", error.to_string())
    })?;
    ctx.emit(StreamEvent::new(QUERY_STATEMENT, payload));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
    use std::sync::Mutex;

    use arka_db_contract::connection::UnlockConnection;
    use arka_db_contract::query::{QueryConfirmationDto, QUERY_PHASE, QUERY_STARTED};
    use serde_json::json;

    use crate::connections::application::fakes::{FakeRepository, FakeSecrets, FakeSessionUnlocks};
    use crate::connections::application::UnlockConnectionHandler;
    use crate::connections::application::{ConnectionWriter, SessionUnlocks};
    use crate::connections::domain::{
        ConnectionName, ConnectionProfile, ConnectionSecrets, Environment, ServerTarget, SqlitePath,
    };
    use crate::query::domain::{ColumnMeta, PhaseStatus, PhaseTiming, QueryPhase};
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

    fn message(sql: &str) -> ExecuteQuery {
        ExecuteQuery {
            connection: "conn-1".to_owned(),
            database: None,
            sql: sql.to_owned(),
            max_rows: Some(50),
            statement_timeout_ms: None,
            continue_on_error: false,
            confirmation: None,
        }
    }

    /// #46 · El límite de filas y el timeout de sentencia llegan al adaptador, ya acotados.
    #[test]
    fn f_07_2_row_limit_and_statement_timeout_reach_the_executor() {
        let executor = Arc::new(FakeExecutor::scripted(vec![Ok(outcome(false))]));
        let (handler, _signer, _clock) = handler(executor.clone(), Environment::Dev);
        let mut request = message("SELECT 1");
        request.max_rows = Some(500_000);
        request.statement_timeout_ms = Some(2_500);

        pollster::block_on(handler.handle(request, &Ctx::new())).expect("consulta válida");

        let options = executor.options.lock().expect("lock")[0];
        assert_eq!(options.max_rows, 100_000);
        assert_eq!(
            options.statement_timeout(),
            Some(std::time::Duration::from_millis(2_500))
        );
    }

    fn confirmed(sql: &str, typed: Option<&str>) -> ExecuteQuery {
        let mut message = message(sql);
        message.confirmation = Some(QueryConfirmationDto {
            token: "token-1".to_owned(),
            typed: typed.map(str::to_owned),
        });
        message
    }

    struct FakeExecutor {
        results: Mutex<VecDeque<AppResult<QueryOutcome>>>,
        calls: AtomicU32,
        options: Mutex<Vec<QueryOptions>>,
        statements: Mutex<Vec<String>>,
        databases: Mutex<Vec<Option<String>>>,
    }

    impl FakeExecutor {
        fn scripted(results: Vec<AppResult<QueryOutcome>>) -> Self {
            Self {
                results: Mutex::new(results.into()),
                calls: AtomicU32::new(0),
                options: Mutex::new(Vec::new()),
                statements: Mutex::new(Vec::new()),
                databases: Mutex::new(Vec::new()),
            }
        }

        fn returning(outcome: QueryOutcome) -> Self {
            Self::scripted(vec![Ok(outcome)])
        }

        fn failing(error: DomainError) -> Self {
            Self::scripted(vec![Err(error)])
        }

        fn calls(&self) -> u32 {
            self.calls.load(Ordering::SeqCst)
        }

        fn databases(&self) -> Vec<Option<String>> {
            self.databases.lock().expect("lock").clone()
        }
    }

    #[async_trait::async_trait]
    impl QueryExecutor for FakeExecutor {
        async fn execute(
            &self,
            profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            statement: &crate::query::domain::SqlStatement,
            options: QueryOptions,
            _ctx: &Ctx,
        ) -> AppResult<QueryOutcome> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.options.lock().expect("lock").push(options);
            self.databases.lock().expect("lock").push(
                profile
                    .location()
                    .server_target()
                    .and_then(|target| target.database().map(str::to_owned)),
            );
            self.statements
                .lock()
                .expect("lock")
                .push(statement.text().to_owned());
            self.results
                .lock()
                .expect("lock")
                .pop_front()
                .unwrap_or_else(|| {
                    Err(DomainError::new(
                        "test.no-outcome",
                        "El fake no tiene resultado",
                    ))
                })
        }
    }

    #[derive(Default)]
    struct FakeSigner {
        valid: bool,
        verified: Mutex<Vec<(String, String, String)>>,
    }

    impl FakeSigner {
        fn valid() -> Self {
            Self {
                valid: true,
                verified: Mutex::new(Vec::new()),
            }
        }

        fn invalid() -> Self {
            Self::default()
        }
    }

    impl ConfirmationSigner for FakeSigner {
        fn issue(&self, _connection: &str, _sql: &str, _expires_ms: u64) -> AppResult<String> {
            Ok("token-1".to_owned())
        }

        fn verify(&self, token: &str, connection: &str, sql: &str) -> AppResult<bool> {
            self.verified.lock().expect("lock").push((
                token.to_owned(),
                connection.to_owned(),
                sql.to_owned(),
            ));
            Ok(self.valid)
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
    struct FakeRecorder {
        records: Mutex<Vec<QueryRecord>>,
    }

    impl FakeRecorder {
        fn records(&self) -> Vec<QueryRecord> {
            self.records.lock().expect("lock").clone()
        }
    }

    impl QueryRecorder for FakeRecorder {
        fn record(&self, record: &QueryRecord) -> AppResult<()> {
            self.records.lock().expect("lock").push(record.clone());
            Ok(())
        }
    }

    /// Recorder que falla: la consulta debe seguir funcionando.
    struct FailingRecorder;

    impl QueryRecorder for FailingRecorder {
        fn record(&self, _record: &QueryRecord) -> AppResult<()> {
            Err(DomainError::new(
                "history.storage",
                "El historial no está disponible",
            ))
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
    ) -> (ExecuteQueryHandler, Arc<FakeSigner>, Arc<StepClock>) {
        handler_with_signer(executor, environment, Arc::new(FakeSigner::valid()))
    }

    fn handler_with_signer(
        executor: Arc<FakeExecutor>,
        environment: Environment,
        signer: Arc<FakeSigner>,
    ) -> (ExecuteQueryHandler, Arc<FakeSigner>, Arc<StepClock>) {
        handler_with_session(
            executor,
            environment,
            signer,
            Arc::new(FakeSessionUnlocks::default()),
        )
    }

    fn handler_with_session(
        executor: Arc<FakeExecutor>,
        environment: Environment,
        signer: Arc<FakeSigner>,
        session: Arc<FakeSessionUnlocks>,
    ) -> (ExecuteQueryHandler, Arc<FakeSigner>, Arc<StepClock>) {
        let (handler, clock) = build_handler(
            executor,
            environment,
            signer.clone(),
            session,
            Arc::new(FakeRecorder::default()),
        );
        (handler, signer, clock)
    }

    fn build_handler(
        executor: Arc<FakeExecutor>,
        environment: Environment,
        signer: Arc<FakeSigner>,
        session: Arc<dyn SessionUnlocks>,
        recorder: Arc<dyn QueryRecorder>,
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
            signer,
            clock.clone(),
            Arc::new(FixedIds("mut-1")),
            session,
            recorder,
        );

        (handler, clock)
    }

    fn summary(sink: &RecordingSink) -> StreamEvent {
        sink.events
            .lock()
            .expect("lock")
            .iter()
            .find(|event| event.kind == QUERY_FINISHED)
            .cloned()
            .expect("evento query.finished")
    }

    fn statement_events(sink: &RecordingSink) -> Vec<serde_json::Value> {
        sink.events
            .lock()
            .expect("lock")
            .iter()
            .filter(|event| event.kind == QUERY_STATEMENT)
            .map(|event| event.payload.clone())
            .collect()
    }

    #[test]
    fn f_07_execute_uses_the_database_open_in_the_workspace() {
        let executor = Arc::new(FakeExecutor::returning(outcome(false)));
        let repository = Arc::new(FakeRepository::default());
        let postgres = ConnectionProfile::postgres(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            ServerTarget::new("db.local", 5432, None, Some("ana".to_owned())).expect("destino"),
            Environment::Dev,
        )
        .expect("perfil");
        repository.save(&postgres).expect("perfil guardado");

        let handler = ExecuteQueryHandler::new(
            repository,
            Arc::new(FakeSecrets::default()),
            executor.clone(),
            Arc::new(FakeSigner::valid()),
            Arc::new(StepClock::starting_at(1_000)),
            Arc::new(FixedIds("mut-1")),
            Arc::new(FakeSessionUnlocks::default()),
            Arc::new(FakeRecorder::default()),
        );
        let mut message = message("SELECT 1");
        message.database = Some("app".to_owned());

        pollster::block_on(handler.handle(message, &Ctx::new())).expect("consulta");

        assert_eq!(executor.databases(), [Some("app".to_owned())]);
    }

    #[test]
    fn f_07_1_read_only_connections_block_writes() {
        let executor = Arc::new(FakeExecutor::returning(outcome(false)));
        let (handler, _signer, _clock) = handler(executor.clone(), Environment::Prod);

        let error = pollster::block_on(
            handler.handle(confirmed("DELETE FROM customers", None), &Ctx::new()),
        )
        .expect_err("la conexión de producción está bloqueada");

        assert_eq!(error.code(), "query.read-only");
        assert_eq!(executor.calls(), 0, "no se llega a ejecutar nada");
    }

    #[test]
    fn f_07_8_read_only_blocks_a_write_hidden_after_a_select() {
        let executor = Arc::new(FakeExecutor::returning(outcome(false)));
        let (handler, _signer, _clock) = handler(executor.clone(), Environment::Prod);

        let error = pollster::block_on(
            handler.handle(message("SELECT 1; DELETE FROM customers"), &Ctx::new()),
        )
        .expect_err("la segunda sentencia es una escritura");

        assert_eq!(error.code(), "query.read-only");
        assert_eq!(executor.calls(), 0, "no se ejecuta ni el SELECT");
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
            Arc::new(FakeSigner::valid()),
            Arc::new(StepClock::starting_at(1_000)),
            Arc::new(FixedIds("mut-1")),
            session,
            Arc::new(FakeRecorder::default()),
        );
        pollster::block_on(
            handler.handle(message("INSERT INTO customers VALUES (1)"), &Ctx::new()),
        )
        .expect("escritura permitida tras desbloquear");
        assert_eq!(executor.calls(), 1);
    }

    #[test]
    fn f_06_4_destructive_sql_requires_explicit_confirmation() {
        let executor = Arc::new(FakeExecutor::returning(outcome(false)));
        let (handler, _signer, _clock) = handler(executor.clone(), Environment::Dev);

        let error =
            pollster::block_on(handler.handle(message("DROP TABLE customers"), &Ctx::new()))
                .expect_err("falta la confirmación");

        assert_eq!(error.code(), "query.confirmation-required");
        assert_eq!(
            error.details().get("statementIndex").map(String::as_str),
            Some("0")
        );
        assert_eq!(error.details().get("start").map(String::as_str), Some("0"));
        assert_eq!(error.details().get("end").map(String::as_str), Some("20"));
        assert_eq!(executor.calls(), 0);
    }

    #[test]
    fn f_07_8_confirmation_points_at_the_destructive_statement() {
        let executor = Arc::new(FakeExecutor::returning(outcome(false)));
        let (handler, _signer, _clock) = handler(executor.clone(), Environment::Dev);

        let error = pollster::block_on(
            handler.handle(message("SELECT 1; DROP TABLE customers"), &Ctx::new()),
        )
        .expect_err("la segunda sentencia es destructiva");

        assert_eq!(error.code(), "query.confirmation-required");
        assert_eq!(
            error.details().get("statementIndex").map(String::as_str),
            Some("1")
        );
        assert_eq!(executor.calls(), 0);
    }

    #[test]
    fn f_07_8_a_valid_token_allows_destructive_sql_in_dev() {
        let executor = Arc::new(FakeExecutor::returning(outcome(false)));
        let (handler, signer, _clock) = handler(executor.clone(), Environment::Dev);

        pollster::block_on(handler.handle(confirmed("DROP TABLE customers", None), &Ctx::new()))
            .expect("token válido");

        assert_eq!(executor.calls(), 1);
        let verified = signer.verified.lock().expect("lock").clone();
        assert_eq!(verified.len(), 1);
        assert_eq!(verified[0].0, "token-1");
        assert_eq!(verified[0].1, "conn-1");
        assert_eq!(verified[0].2, "DROP TABLE customers");
    }

    #[test]
    fn f_07_8_an_invalid_token_is_rejected_without_executing() {
        let executor = Arc::new(FakeExecutor::returning(outcome(false)));
        let (handler, _signer, _clock) = handler_with_signer(
            executor.clone(),
            Environment::Dev,
            Arc::new(FakeSigner::invalid()),
        );

        let error = pollster::block_on(
            handler.handle(confirmed("DROP TABLE customers", None), &Ctx::new()),
        )
        .expect_err("token inválido");

        assert_eq!(error.code(), "query.confirmation-required");
        assert_eq!(executor.calls(), 0);
    }

    #[test]
    fn f_07_8_production_also_requires_the_typed_connection_name() {
        let executor = Arc::new(FakeExecutor::returning(outcome(false)));
        let session = Arc::new(FakeSessionUnlocks::default());
        session
            .unlock(&ConnectionId::new("conn-1").expect("id"))
            .expect("desbloqueo de sesión");
        let (handler, _signer, _clock) = handler_with_session(
            executor.clone(),
            Environment::Prod,
            Arc::new(FakeSigner::valid()),
            session,
        );

        let error = pollster::block_on(
            handler.handle(confirmed("DROP TABLE customers", Some("otra")), &Ctx::new()),
        )
        .expect_err("confirmación tipada incorrecta");
        assert_eq!(error.code(), "query.confirmation-required");
        assert_eq!(executor.calls(), 0);

        pollster::block_on(handler.handle(
            confirmed("DROP TABLE customers", Some("Tienda")),
            &Ctx::new(),
        ))
        .expect("nombre exacto");
        assert_eq!(executor.calls(), 1);
    }

    #[test]
    fn f_07_8_cte_delete_and_explain_analyze_delete_are_destructive() {
        for sql in [
            "WITH removed AS (DELETE FROM customers WHERE id = 1 RETURNING *) SELECT * FROM removed",
            "EXPLAIN ANALYZE DELETE FROM customers WHERE id = 1",
        ] {
            let executor = Arc::new(FakeExecutor::returning(outcome(false)));
            let (handler, _signer, _clock) = handler(executor.clone(), Environment::Dev);
            let error = pollster::block_on(handler.handle(message(sql), &Ctx::new()))
                .expect_err("SQL destructivo sin confirmación");
            assert_eq!(error.code(), "query.confirmation-required", "SQL: {sql}");
            assert_eq!(executor.calls(), 0);
        }
    }

    #[test]
    fn f_07_8_success_emits_statement_states_then_the_summary() {
        let executor = Arc::new(FakeExecutor::scripted(vec![
            Ok(outcome(false)),
            Ok(outcome(false)),
        ]));
        let (handler, _signer, _clock) = handler(executor.clone(), Environment::Dev);
        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());

        let id = pollster::block_on(handler.handle(message("SELECT 1; SELECT 2"), &ctx))
            .expect("consulta válida");

        assert_eq!(id.as_str(), "mut-1");
        assert_eq!(executor.calls(), 2);
        assert_eq!(
            executor.statements.lock().expect("lock").clone(),
            vec!["SELECT 1".to_owned(), "SELECT 2".to_owned()],
            "el adaptador recibe una sentencia cada vez"
        );
        assert_eq!(executor.options.lock().expect("lock")[0].max_rows, 50);

        let states: Vec<String> = statement_events(&sink)
            .into_iter()
            .map(|payload| payload["state"].as_str().unwrap_or_default().to_owned())
            .collect();
        assert_eq!(
            states,
            vec!["running", "ok", "running", "ok"],
            "cada sentencia emite arranque y estado final"
        );

        let event = summary(&sink);
        assert_eq!(event.payload["rows"], json!(2));
        assert_eq!(event.payload["cancelled"], json!(false));
        assert_eq!(event.payload["kind"], json!("select"));
        assert_eq!(event.payload["statements"][0]["state"], json!("ok"));
        assert_eq!(event.payload["statements"][1]["state"], json!("ok"));
        assert_eq!(event.payload["statements"][0]["start"], json!(0));
        assert_eq!(event.payload["statements"][1]["start"], json!(10));
    }

    #[test]
    fn f_07_8_success_includes_phases_in_the_final_summary() {
        let executor = Arc::new(FakeExecutor::returning(phased_outcome(false)));
        let (handler, _signer, _clock) = handler(executor, Environment::Dev);
        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());

        pollster::block_on(handler.handle(message("SELECT id FROM customers"), &ctx))
            .expect("consulta válida");

        let event = summary(&sink);
        assert_eq!(event.payload["phases"][0]["phase"], json!("connect"));
        assert_eq!(event.payload["phases"][0]["status"], json!("done"));
        assert_eq!(event.payload["phases"][1]["phase"], json!("prepare"));
        assert_eq!(event.payload["phases"][1]["status"], json!("skipped"));
        assert_eq!(
            event.payload["phases"][1]["detail"],
            json!("protocolo simple")
        );
    }

    #[test]
    fn f_07_8_a_failure_skips_the_remaining_statements_by_default() {
        let executor = Arc::new(FakeExecutor::scripted(vec![
            Ok(outcome(false)),
            Err(DomainError::new(
                "pg.syntax_error",
                "La sentencia no compila",
            )),
            Ok(outcome(false)),
        ]));
        let (handler, _signer, _clock) = handler(executor.clone(), Environment::Dev);
        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());

        pollster::block_on(handler.handle(message("SELECT 1; SELECT FROM; SELECT 3"), &ctx))
            .expect("el comando termina con el resumen");

        assert_eq!(executor.calls(), 2, "la tercera no se ejecuta");

        let event = summary(&sink);
        assert_eq!(event.payload["statements"][0]["state"], json!("ok"));
        assert_eq!(event.payload["statements"][1]["state"], json!("error"));
        assert_eq!(
            event.payload["statements"][1]["error"]["code"],
            json!("pg.syntax_error")
        );
        assert_eq!(event.payload["statements"][2]["state"], json!("skipped"));

        let states: Vec<String> = statement_events(&sink)
            .into_iter()
            .map(|payload| payload["state"].as_str().unwrap_or_default().to_owned())
            .collect();
        assert_eq!(
            states,
            vec!["running", "ok", "running", "error", "skipped"],
            "cada sentencia emite su estado, incluidas las omitidas"
        );
    }

    #[test]
    fn f_07_8_continue_on_error_runs_all_statements() {
        let executor = Arc::new(FakeExecutor::scripted(vec![
            Ok(outcome(false)),
            Err(DomainError::new(
                "pg.syntax_error",
                "La sentencia no compila",
            )),
            Ok(outcome(false)),
        ]));
        let (handler, _signer, _clock) = handler(executor.clone(), Environment::Dev);
        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());
        let mut message = message("SELECT 1; SELECT FROM; SELECT 3");
        message.continue_on_error = true;

        pollster::block_on(handler.handle(message, &ctx)).expect("sigue en error");

        assert_eq!(executor.calls(), 3);
        let event = summary(&sink);
        assert_eq!(event.payload["statements"][2]["state"], json!("ok"));
        assert_eq!(event.payload["rows"], json!(2), "se suman las correctas");
    }

    #[test]
    fn f_07_2_cancelled_queries_are_reported_in_the_summary() {
        let executor = Arc::new(FakeExecutor::returning(phased_outcome(true)));
        let (handler, _signer, _clock) = handler(executor, Environment::Dev);
        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());

        pollster::block_on(handler.handle(message("SELECT 1"), &ctx)).expect("consulta cancelada");

        let event = summary(&sink);
        assert_eq!(event.payload["cancelled"], json!(true));
        assert_eq!(event.payload["statements"][0]["state"], json!("cancelled"));
        assert_eq!(
            event.payload["phases"].as_array().map(Vec::len),
            Some(2),
            "la cancelación conserva las fases completadas"
        );
    }

    #[test]
    fn f_07_8_cancellation_marks_the_current_statement_and_skips_the_rest() {
        let executor = Arc::new(FakeExecutor::scripted(vec![Ok(outcome(true))]));
        let (handler, _signer, _clock) = handler(executor.clone(), Environment::Dev);
        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());

        pollster::block_on(handler.handle(message("SELECT 1; SELECT 2"), &ctx)).expect("cancelada");

        assert_eq!(executor.calls(), 1);
        let event = summary(&sink);
        assert_eq!(event.payload["statements"][0]["state"], json!("cancelled"));
        assert_eq!(event.payload["statements"][1]["state"], json!("skipped"));
    }

    #[test]
    fn f_07_8_errors_do_not_invent_phases() {
        let executor = Arc::new(FakeExecutor::failing(DomainError::new(
            "pg.syntax_error",
            "La sentencia no compila",
        )));
        let (handler, _signer, _clock) = handler(executor, Environment::Dev);
        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());

        pollster::block_on(handler.handle(message("SELECT FROM"), &ctx))
            .expect("el resumen lleva el error de la sentencia");

        assert!(
            sink.events
                .lock()
                .expect("lock")
                .iter()
                .all(|event| event.kind != QUERY_PHASE),
            "el handler no inventa fases de motor"
        );
        let event = summary(&sink);
        assert_eq!(event.payload["statements"][0]["state"], json!("error"));
        assert_eq!(
            event.payload["statements"][0]["error"]["code"],
            json!("pg.syntax_error")
        );
        assert_eq!(event.payload["phases"], json!([]));
    }

    #[test]
    fn f_07_2_executor_errors_are_reported_per_statement_and_keep_the_summary() {
        let executor = Arc::new(FakeExecutor::failing(
            DomainError::new("pg.unknown_table", "No existe la tabla")
                .with_detail("table", "customers"),
        ));
        let (handler, _signer, _clock) = handler(executor, Environment::Dev);
        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());

        pollster::block_on(handler.handle(message("SELECT * FROM customers"), &ctx))
            .expect("el comando no aborta la sesión");

        let event = summary(&sink);
        assert_eq!(
            event.payload["statements"][0]["error"]["code"],
            json!("pg.unknown_table")
        );
        assert_eq!(
            event.payload["statements"][0]["error"]["details"]["table"],
            json!("customers")
        );
    }

    #[test]
    fn f_07_8_validation_errors_emit_query_failed() {
        let executor = Arc::new(FakeExecutor::returning(outcome(false)));
        let (handler, _signer, _clock) = handler(executor, Environment::Dev);
        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());

        let error = pollster::block_on(handler.handle(message("DROP TABLE customers"), &ctx))
            .expect_err("sin confirmación");

        assert_eq!(error.code(), "query.confirmation-required");
        let events = sink.events.lock().expect("lock").clone();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, QUERY_FAILED);
        assert_eq!(
            events[0].payload["code"],
            json!("query.confirmation-required")
        );
    }

    // El handler no emite el arranque ni las filas: es responsabilidad del adaptador.
    #[test]
    fn f_07_1_started_and_rows_events_belong_to_the_executor() {
        let executor = Arc::new(FakeExecutor::returning(outcome(false)));
        let (handler, _signer, _clock) = handler(executor, Environment::Dev);
        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());

        pollster::block_on(handler.handle(message("SELECT 1"), &ctx)).expect("consulta");

        let events = sink.events.lock().expect("lock").clone();
        assert!(events.iter().all(|event| event.kind != QUERY_STARTED));
        assert!(events.iter().all(|event| event.kind != "query.rows"));
    }

    #[test]
    fn f_11_1_a_successful_query_is_recorded_with_redacted_sql() {
        let executor = Arc::new(FakeExecutor::returning(QueryOutcome::new(
            Vec::new(),
            2,
            None,
            0,
            false,
            StatementKind::Select,
        )));
        let recorder = Arc::new(FakeRecorder::default());
        let (handler, _clock) = build_handler(
            executor,
            Environment::Dev,
            Arc::new(FakeSigner::valid()),
            Arc::new(FakeSessionUnlocks::default()),
            recorder.clone(),
        );

        pollster::block_on(handler.handle(
            message("SELECT * FROM users WHERE name = 'Ana' AND id = 123456"),
            &Ctx::new(),
        ))
        .expect("consulta");

        let records = recorder.records();
        assert_eq!(records.len(), 1);
        let record = &records[0];
        assert_eq!(record.connection, "conn-1");
        assert_eq!(
            record.sql_redacted,
            "SELECT * FROM users WHERE name = '?' AND id = ?"
        );
        assert_eq!(record.started_at.as_unix_millis(), 1_000);
        assert_eq!(record.rows, 2);
        assert_eq!(record.state, QueryRecordState::Ok);
        assert_eq!(record.error, None);
        assert_eq!(record.kind, StatementKind::Select);
        assert_eq!(record.risk, QueryRisk::Read);
        assert!(record.duration_ms > 0);
    }

    #[test]
    fn f_11_1_a_failed_statement_is_recorded_as_error() {
        let executor = Arc::new(FakeExecutor::failing(
            DomainError::new("pg.unknown_table", "No existe la tabla")
                .with_detail("table", "customers"),
        ));
        let recorder = Arc::new(FakeRecorder::default());
        let (handler, _clock) = build_handler(
            executor,
            Environment::Dev,
            Arc::new(FakeSigner::valid()),
            Arc::new(FakeSessionUnlocks::default()),
            recorder.clone(),
        );

        pollster::block_on(handler.handle(message("SELECT * FROM customers"), &Ctx::new()))
            .expect("el resumen conserva el error");

        let records = recorder.records();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].state, QueryRecordState::Error);
        assert_eq!(records[0].error.as_deref(), Some("No existe la tabla"));
        assert_eq!(records[0].risk, QueryRisk::Read);
    }

    #[test]
    fn f_11_3_query_risk_distinguishes_write_and_destructive() {
        let executor = Arc::new(FakeExecutor::scripted(vec![
            Ok(QueryOutcome::new(
                Vec::new(),
                1,
                Some(1),
                0,
                false,
                StatementKind::Insert,
            )),
            Ok(QueryOutcome::new(
                Vec::new(),
                0,
                Some(1),
                0,
                false,
                StatementKind::Ddl,
            )),
        ]));
        let recorder = Arc::new(FakeRecorder::default());
        let (handler, _clock) = build_handler(
            executor,
            Environment::Dev,
            Arc::new(FakeSigner::valid()),
            Arc::new(FakeSessionUnlocks::default()),
            recorder.clone(),
        );

        pollster::block_on(
            handler.handle(message("INSERT INTO customers VALUES (1)"), &Ctx::new()),
        )
        .expect("escritura");
        pollster::block_on(handler.handle(confirmed("DROP TABLE customers", None), &Ctx::new()))
            .expect("destructiva confirmada");

        let records = recorder.records();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].risk, QueryRisk::Write);
        assert_eq!(records[0].kind, StatementKind::Insert);
        assert_eq!(records[1].risk, QueryRisk::Destructive);
        assert_eq!(records[1].kind, StatementKind::Ddl);
    }

    #[test]
    fn f_11_1_validation_failures_are_not_recorded() {
        let executor = Arc::new(FakeExecutor::returning(outcome(false)));
        let recorder = Arc::new(FakeRecorder::default());
        let (handler, _clock) = build_handler(
            executor,
            Environment::Dev,
            Arc::new(FakeSigner::valid()),
            Arc::new(FakeSessionUnlocks::default()),
            recorder.clone(),
        );

        pollster::block_on(handler.handle(message("DROP TABLE customers"), &Ctx::new()))
            .expect_err("falta confirmación");

        assert!(recorder.records().is_empty());
    }

    #[test]
    fn f_11_1_a_recorder_failure_does_not_break_the_query() {
        let executor = Arc::new(FakeExecutor::returning(outcome(false)));
        let (handler, _clock) = build_handler(
            executor,
            Environment::Dev,
            Arc::new(FakeSigner::valid()),
            Arc::new(FakeSessionUnlocks::default()),
            Arc::new(FailingRecorder),
        );
        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());

        pollster::block_on(handler.handle(message("SELECT 1"), &ctx)).expect("consulta");

        assert!(sink
            .events
            .lock()
            .expect("lock")
            .iter()
            .any(|event| event.kind == QUERY_FINISHED));
    }
}
