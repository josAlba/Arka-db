// SPDX-License-Identifier: GPL-3.0-or-later

//! Ejecución y streaming para SQLite (F-07.1, F-07.2).
//!
//! `rusqlite` es síncrono: la consulta corre en `spawn_blocking`. La cancelación usa
//! `sqlite3_interrupt` mediante un hilo que vigila el `Ctx`; la conexión se abre en solo lectura
//! cuando la política de la conexión está bloqueada.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, TryLockError};
use std::time::{Duration, Instant};

use arka_db_core::connections::{ConnectionProfile, ConnectionSecrets};
use arka_db_core::query::{
    CellValue, ColumnMeta, QueryExecutor, QueryOptions, QueryOutcome, QueryPhase, SqlStatement,
    StatementKind,
};
use arka_db_core::shared::{AppResult, Ctx, DomainError};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};

use crate::session_cache::{session_key, SessionCache};

const BATCH_SIZE: usize = 256;
const CANCEL_POLL: Duration = Duration::from_millis(50);
const TURN_POLL: Duration = Duration::from_millis(5);

/// Una conexión SQLite reutilizable; el mutex serializa el acceso a la misma base.
type SqliteSession = Arc<Mutex<Connection>>;

pub struct SqliteQueryExecutor {
    sessions: Arc<SessionCache<SqliteSession>>,
}

impl SqliteQueryExecutor {
    pub fn new() -> Self {
        Self {
            sessions: Arc::new(SessionCache::new()),
        }
    }
}

impl Default for SqliteQueryExecutor {
    fn default() -> Self {
        Self::new()
    }
}

impl arka_db_core::query::application::SessionInvalidator for SqliteQueryExecutor {
    fn invalidate(&self, connection: &arka_db_core::connections::ConnectionId) {
        self.sessions.remove_connection(connection.as_str());
    }
}

#[async_trait::async_trait]
impl QueryExecutor for SqliteQueryExecutor {
    async fn execute(
        &self,
        profile: &ConnectionProfile,
        _secrets: &ConnectionSecrets,
        statement: &SqlStatement,
        options: QueryOptions,
        ctx: &Ctx,
    ) -> AppResult<QueryOutcome> {
        crate::ensure_writable(profile, statement)?;

        let path = profile
            .location()
            .sqlite_path()
            .ok_or_else(|| {
                DomainError::new(
                    "sqlite.invalid-location",
                    "La conexión no apunta a un archivo SQLite",
                )
            })?
            .as_str()
            .to_owned();
        let read_only = profile.read_only().is_locked();
        let key = session_key(profile, options.session());
        let sessions = Arc::clone(&self.sessions);
        let sql = statement.text().to_owned();
        let kind = statement.kind();
        // `sqlite3_changes` conserva el valor de la última escritura: en `BEGIN` o DDL sobra.
        let counts_rows = statement.is_write() && kind != StatementKind::Ddl;
        let ctx = ctx.clone();
        let deadline = Arc::new(crate::StatementDeadline::waiting(&options));
        let watched = Arc::clone(&deadline);

        let outcome = tokio::task::spawn_blocking(move || {
            run(
                &sessions,
                key,
                &path,
                read_only,
                &sql,
                kind,
                counts_rows,
                options,
                &ctx,
                watched,
            )
        })
        .await
        .map_err(|error| {
            DomainError::new(
                "sqlite.query-failed",
                "La ejecución de SQLite se interrumpió",
            )
            .with_detail("cause", error.to_string())
        })?;
        // Si el vigilante llegó a disparar, la sentencia superó el tiempo máximo aunque el driver
        // devuelva algo (MySQL responde `SLEEP` interrumpido con una fila): es un timeout.
        if deadline.fired() {
            Err(options.timeout_error())
        } else {
            outcome
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run(
    sessions: &SessionCache<SqliteSession>,
    key: Option<String>,
    path: &str,
    read_only: bool,
    sql: &str,
    kind: StatementKind,
    counts_rows: bool,
    options: QueryOptions,
    ctx: &Ctx,
    deadline: Arc<crate::StatementDeadline>,
) -> AppResult<QueryOutcome> {
    let mut timeline = crate::PhaseTimeline::new(ctx);

    timeline.start(QueryPhase::Connect)?;
    let connect_started = Instant::now();
    let (session, reused) = match key.as_deref().and_then(|key| sessions.get(key)) {
        Some(session) => (session, true),
        None => {
            let flags = if read_only {
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX
            } else {
                OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX
            };
            let connection = match Connection::open_with_flags(path, flags) {
                Ok(connection) => connection,
                Err(error) => {
                    let _ = timeline.failed(
                        QueryPhase::Connect,
                        connect_started,
                        Some(error.to_string()),
                    );
                    let _ = timeline.skip_remaining(
                        &[
                            QueryPhase::Prepare,
                            QueryPhase::Execute,
                            QueryPhase::FirstRow,
                            QueryPhase::Stream,
                            QueryPhase::Finish,
                        ],
                        "la conexión falló",
                    );
                    return Err(sqlite_query_error(error));
                }
            };
            let session = Arc::new(Mutex::new(connection));
            if let Some(key) = &key {
                sessions.insert(key.clone(), Arc::clone(&session));
            }
            (session, false)
        }
    };
    let detail = if reused {
        "sesión reutilizada".to_owned()
    } else {
        format!("nueva sesión · SQLite {}", rusqlite::version())
    };
    timeline.done(QueryPhase::Connect, connect_started, Some(detail))?;

    // El guard serializa el uso de la conexión y se libera al terminar (sin cerrarla).
    let connection = loop {
        match session.try_lock() {
            Ok(guard) => break guard,
            Err(TryLockError::Poisoned(poisoned)) => break poisoned.into_inner(),
            // Estamos en un hilo de bloqueo; cancelar no obliga a esperar a la otra consulta.
            Err(TryLockError::WouldBlock) => {
                if ctx.is_cancelled() {
                    return Err(crate::cancelled_waiting());
                }
                std::thread::sleep(TURN_POLL);
            }
        }
    };
    deadline.arm();

    timeline.start(QueryPhase::Prepare)?;
    let prepare_started = Instant::now();
    let mut statement = match connection.prepare(sql) {
        Ok(statement) => statement,
        Err(error) => {
            evict_if_connection_failed(sessions, key.as_deref(), &error);
            let _ = timeline.failed(
                QueryPhase::Prepare,
                prepare_started,
                Some(error.to_string()),
            );
            let _ = timeline.skip_remaining(
                &[
                    QueryPhase::Execute,
                    QueryPhase::FirstRow,
                    QueryPhase::Stream,
                    QueryPhase::Finish,
                ],
                "la preparación falló",
            );
            return Err(sqlite_query_error(error));
        }
    };
    timeline.done(QueryPhase::Prepare, prepare_started, None)?;

    // Vigila cancelación y tiempo máximo en las dos ramas (con y sin filas).
    let interrupt = InterruptGuard::start(connection.get_interrupt_handle(), ctx.clone(), deadline);

    if statement.column_count() == 0 {
        timeline.start(QueryPhase::Execute)?;
        let execute_started = Instant::now();
        let affected_rows = match statement.execute([]) {
            Ok(rows) if counts_rows => rows,
            Ok(_) => 0,
            Err(error) => {
                evict_if_connection_failed(sessions, key.as_deref(), &error);
                let _ = timeline.failed(
                    QueryPhase::Execute,
                    execute_started,
                    Some(error.to_string()),
                );
                let _ = timeline.skipped(QueryPhase::FirstRow, "la ejecución falló");
                let _ = timeline.skipped(QueryPhase::Stream, "la ejecución falló");
                let _ = timeline.start(QueryPhase::Finish);
                let finish_started = Instant::now();
                drop(interrupt);
                drop(statement);
                drop(connection);
                let _ = timeline.done(QueryPhase::Finish, finish_started, None);
                return Err(sqlite_query_error(error));
            }
        };
        timeline.done(
            QueryPhase::Execute,
            execute_started,
            Some(format!("{affected_rows} filas afectadas")),
        )?;
        timeline.skipped(QueryPhase::FirstRow, "la sentencia no devuelve filas")?;
        timeline.skipped(QueryPhase::Stream, "la sentencia no devuelve filas")?;
        timeline.start(QueryPhase::Finish)?;
        let finish_started = Instant::now();
        drop(interrupt);
        drop(statement);
        drop(connection);
        timeline.done(QueryPhase::Finish, finish_started, None)?;
        return Ok(
            QueryOutcome::new(Vec::new(), 0, Some(affected_rows as u64), 0, false, kind)
                .with_phases(timeline.take_phases()),
        );
    }

    let columns = statement
        .columns()
        .map(|column| ColumnMeta::new(column.name(), column.decl_type().unwrap_or("text"), true))
        .collect::<AppResult<Vec<_>>>()?;

    crate::emit_started(ctx, &columns, kind)?;

    timeline.start(QueryPhase::Execute)?;
    let execute_started = Instant::now();
    let mut rows = match statement.query([]) {
        Ok(rows) => rows,
        Err(error) => {
            evict_if_connection_failed(sessions, key.as_deref(), &error);
            let _ = timeline.failed(
                QueryPhase::Execute,
                execute_started,
                Some(error.to_string()),
            );
            let _ = timeline.skip_remaining(
                &[QueryPhase::FirstRow, QueryPhase::Stream, QueryPhase::Finish],
                "la ejecución falló",
            );
            return Err(sqlite_query_error(error));
        }
    };
    timeline.done(
        QueryPhase::Execute,
        execute_started,
        Some(format!("{} columnas", columns.len())),
    )?;

    let max_rows = u64::from(options.max_rows);
    let mut rows_count: u64 = 0;
    let mut batches: u32 = 0;
    let mut buffer: Vec<Vec<CellValue>> = Vec::with_capacity(BATCH_SIZE);
    let mut cancelled = false;
    let mut truncated = false;
    let mut failure: Option<DomainError> = None;
    let mut no_rows = false;

    let mut current = QueryPhase::FirstRow;
    let mut current_started = Instant::now();
    timeline.start(QueryPhase::FirstRow)?;

    if ctx.is_cancelled() {
        cancelled = true;
    } else {
        match rows.next() {
            Ok(Some(row)) => match cells(row, columns.len()) {
                Ok(values) => {
                    buffer.push(values);
                    rows_count = 1;
                    timeline.done(QueryPhase::FirstRow, current_started, None)?;
                    timeline.start(QueryPhase::Stream)?;
                    current = QueryPhase::Stream;
                    current_started = Instant::now();
                }
                Err(error) => failure = Some(error),
            },
            Ok(None) => {
                timeline.skipped(QueryPhase::FirstRow, "la sentencia no devolvió filas")?;
                timeline.skipped(QueryPhase::Stream, "la sentencia no devolvió filas")?;
                no_rows = true;
            }
            Err(error) => {
                if ctx.is_cancelled() {
                    cancelled = true;
                } else {
                    evict_if_connection_failed(sessions, key.as_deref(), &error);
                    failure = Some(sqlite_query_error(error));
                }
            }
        }
    }

    while !cancelled && failure.is_none() && !no_rows {
        if ctx.is_cancelled() {
            cancelled = true;
            break;
        }

        match rows.next() {
            Ok(Some(_)) if rows_count >= max_rows => {
                truncated = true;
                break;
            }
            Ok(Some(row)) => match cells(row, columns.len()) {
                Ok(values) => {
                    buffer.push(values);
                    rows_count = rows_count.saturating_add(1);

                    if buffer.len() >= BATCH_SIZE {
                        crate::emit_row_batch(ctx, batches, &mut buffer)?;
                        batches = batches.saturating_add(1);
                    }
                }
                Err(error) => {
                    failure = Some(error);
                    break;
                }
            },
            Ok(None) => break,
            Err(error) => {
                if ctx.is_cancelled() {
                    cancelled = true;
                } else {
                    evict_if_connection_failed(sessions, key.as_deref(), &error);
                    failure = Some(sqlite_query_error(error));
                }
                break;
            }
        }
    }

    if !buffer.is_empty() {
        crate::emit_row_batch(ctx, batches, &mut buffer)?;
        batches = batches.saturating_add(1);
    }

    if ctx.is_cancelled() {
        cancelled = true;
    }

    if cancelled {
        let _ = timeline.failed(
            current,
            current_started,
            Some("cancelada por el usuario".to_owned()),
        );
        if current == QueryPhase::FirstRow {
            let _ = timeline.skipped(QueryPhase::Stream, "consulta cancelada");
        }
    } else if let Some(error) = &failure {
        let _ = timeline.failed(current, current_started, Some(error.message().to_owned()));
        if current == QueryPhase::FirstRow {
            let _ = timeline.skipped(QueryPhase::Stream, "la ejecución falló");
        }
    } else if !no_rows {
        timeline.done(
            QueryPhase::Stream,
            current_started,
            Some(format!("{batches} lotes · {rows_count} filas")),
        )?;
    }

    timeline.start(QueryPhase::Finish)?;
    let finish_started = Instant::now();
    drop(interrupt);
    drop(rows);
    drop(statement);
    drop(connection);
    match failure {
        Some(error) => {
            let _ = timeline.done(QueryPhase::Finish, finish_started, None);
            Err(error)
        }
        None => {
            timeline.done(QueryPhase::Finish, finish_started, None)?;
            Ok(
                QueryOutcome::new(columns, rows_count, None, 0, cancelled, kind)
                    .with_phases(timeline.take_phases())
                    .with_truncated(truncated),
            )
        }
    }
}

fn cells(row: &rusqlite::Row<'_>, columns: usize) -> AppResult<Vec<CellValue>> {
    (0..columns)
        .map(|index| row.get_ref(index).map(cell).map_err(sqlite_query_error))
        .collect()
}

fn cell(value: ValueRef<'_>) -> CellValue {
    match value {
        ValueRef::Null => CellValue::Null,
        ValueRef::Integer(number) => CellValue::Int(number),
        ValueRef::Real(number) => CellValue::Float(number),
        ValueRef::Text(bytes) => CellValue::Text(String::from_utf8_lossy(bytes).into_owned()),
        ValueRef::Blob(bytes) => CellValue::Bytes(to_hex(bytes)),
    }
}

fn to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;

    let mut output = String::with_capacity(2 + bytes.len() * 2);
    output.push_str("0x");
    for byte in bytes {
        let _ = write!(output, "{byte:02x}");
    }
    output
}

fn sqlite_query_error(error: rusqlite::Error) -> DomainError {
    super::errors::sqlite_domain_error(
        &error,
        (
            "sqlite.query-failed",
            "No se pudo ejecutar la consulta SQLite",
        ),
    )
}

fn evict_if_connection_failed(
    sessions: &SessionCache<SqliteSession>,
    key: Option<&str>,
    error: &rusqlite::Error,
) {
    if let Some(key) = key {
        if is_connection_failure(error) {
            sessions.remove(key);
        }
    }
}

/// Solo los errores que dejan la conexión inservible invalidan la entrada. `Busy`,
/// `OperationInterrupted` y los errores de SQL no cierran la sesión.
fn is_connection_failure(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(
            rusqlite::ErrorCode::DatabaseCorrupt
                | rusqlite::ErrorCode::SystemIoFailure
                | rusqlite::ErrorCode::NotADatabase
                | rusqlite::ErrorCode::DiskFull
                | rusqlite::ErrorCode::CannotOpen
        )
    )
}

/// Hilo que llama a `sqlite3_interrupt` cuando el contexto se cancela o vence el tiempo máximo.
struct InterruptGuard {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl InterruptGuard {
    fn start(
        interrupt: rusqlite::InterruptHandle,
        ctx: Ctx,
        deadline: Arc<crate::StatementDeadline>,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            while !thread_stop.load(Ordering::SeqCst) {
                if ctx.is_cancelled() || deadline.expired() {
                    interrupt.interrupt();
                    break;
                }
                std::thread::park_timeout(CANCEL_POLL);
            }
        });
        Self {
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for InterruptGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            handle.thread().unpark();
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Mutex;

    use arka_db_core::connections::{
        ConnectionId, ConnectionName, ConnectionSecrets, Environment, SqlitePath,
    };
    use arka_db_core::query::{
        PhaseStatus, QueryPhase, StreamEvent, QUERY_PHASE, QUERY_ROWS, QUERY_STARTED,
    };
    use arka_db_core::shared::{CancelToken, EventSink};
    use serde_json::json;

    #[derive(Default)]
    struct RecordingSink {
        events: Mutex<Vec<StreamEvent>>,
    }

    impl EventSink for RecordingSink {
        fn emit(&self, event: StreamEvent) {
            self.events.lock().expect("lock").push(event);
        }
    }

    fn profile(path: &std::path::Path, environment: Environment) -> ConnectionProfile {
        ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            SqlitePath::new(path.display().to_string()).expect("ruta"),
            environment,
        )
        .expect("perfil")
    }

    fn seed(path: &std::path::Path) {
        let connection = Connection::open(path).expect("abrir");
        connection
            .execute_batch(
                "CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
                 INSERT INTO customers (name) VALUES ('Ana'), ('Luis');",
            )
            .expect("datos");
    }

    #[tokio::test]
    async fn f_07_1_select_streams_started_rows_and_outcome() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("query.db");
        seed(&path);

        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());
        let statement =
            SqlStatement::new("SELECT id, name FROM customers ORDER BY id").expect("SQL");

        let outcome = SqliteQueryExecutor::new()
            .execute(
                &profile(&path, Environment::Dev),
                &ConnectionSecrets::default(),
                &statement,
                QueryOptions::default(),
                &ctx,
            )
            .await
            .expect("consulta");

        assert_eq!(outcome.rows(), 2);
        assert_eq!(outcome.columns().len(), 2);
        assert_eq!(outcome.columns()[0].name(), "id");
        assert!(!outcome.cancelled());

        let events = sink.events.lock().expect("lock").clone();
        let started_event = events
            .iter()
            .find(|event| event.kind == QUERY_STARTED)
            .expect("evento de arranque");
        assert_eq!(started_event.payload["kind"], json!("select"));
        assert_eq!(started_event.payload["columns"][0]["name"], json!("id"));

        let rows_event = events
            .iter()
            .find(|event| event.kind == QUERY_ROWS)
            .expect("lote de filas");
        let rows = rows_event.payload["rows"].as_array().expect("filas");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][0], json!({ "kind": "int", "value": 1 }));
        assert_eq!(rows[0][1], json!({ "kind": "text", "value": "Ana" }));
    }

    #[tokio::test]
    async fn nfr_15_repeated_queries_reuse_the_sqlite_connection() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("query.db");
        seed(&path);

        let executor = SqliteQueryExecutor::new();
        let profile = profile(&path, Environment::Dev);
        let statement = SqlStatement::new("SELECT 1 AS uno").expect("SQL");
        let secrets = ConnectionSecrets::default();

        let first = executor
            .execute(
                &profile,
                &secrets,
                &statement,
                QueryOptions::default(),
                &Ctx::new(),
            )
            .await
            .expect("primera consulta");
        let second = executor
            .execute(
                &profile,
                &secrets,
                &statement,
                QueryOptions::default(),
                &Ctx::new(),
            )
            .await
            .expect("segunda consulta");

        let first_connect = first
            .phases()
            .iter()
            .find(|phase| phase.phase() == QueryPhase::Connect)
            .expect("fase connect");
        let second_connect = second
            .phases()
            .iter()
            .find(|phase| phase.phase() == QueryPhase::Connect)
            .expect("fase connect");
        assert!(first_connect
            .detail()
            .is_some_and(|detail| detail.starts_with("nueva sesión")));
        assert_eq!(second_connect.detail(), Some("sesión reutilizada"));
        assert_eq!(second_connect.status(), PhaseStatus::Done);
        assert!(
            second_connect.duration_ms().unwrap_or(u64::MAX) < 50,
            "la reutilización no debe pagar apertura: {second_connect:?}"
        );
        assert_eq!(second.rows(), 1);
    }

    #[tokio::test]
    async fn f_18_2_issue_69_after_a_restore_the_first_query_sees_the_new_data() {
        use arka_db_core::query::application::SessionInvalidator;

        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("query.db");
        seed(&path);
        let executor = SqliteQueryExecutor::new();
        let profile = profile(&path, Environment::Dev);
        let secrets = ConnectionSecrets::default();
        let count = SqlStatement::new("SELECT COUNT(*) FROM customers").expect("SQL");
        executor
            .execute(
                &profile,
                &secrets,
                &count,
                QueryOptions::default(),
                &Ctx::new(),
            )
            .await
            .expect("sesión cacheada");

        // Restore: se escribe una copia y se mueve encima con `rename`, como el adaptador.
        let restored = directory.path().join("restored.db");
        let connection = Connection::open(&restored).expect("abrir");
        connection
            .execute_batch(
                "CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
                 INSERT INTO customers (name) VALUES ('Ana'), ('Luis'), ('Eva');",
            )
            .expect("datos");
        drop(connection);
        executor.invalidate(profile.id());
        std::fs::rename(&restored, &path).expect("reemplazo");
        executor.invalidate(profile.id());

        let sink = Arc::new(RecordingSink::default());
        executor
            .execute(
                &profile,
                &secrets,
                &count,
                QueryOptions::default(),
                &Ctx::with_sink(sink.clone()),
            )
            .await
            .expect("consulta tras el restore");
        let events = sink.events.lock().expect("lock").clone();
        let rows = events
            .iter()
            .find(|event| event.kind == QUERY_ROWS)
            .expect("filas");
        assert_eq!(
            rows.payload["rows"][0][0],
            json!({ "kind": "int", "value": 3 }),
            "la sesión antigua veía el inodo anterior"
        );
    }

    #[tokio::test]
    async fn f_07_7_select_reports_every_phase_and_emits_query_phase() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("query.db");
        seed(&path);

        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());
        let statement =
            SqlStatement::new("SELECT id, name FROM customers ORDER BY id").expect("SQL");

        let outcome = SqliteQueryExecutor::new()
            .execute(
                &profile(&path, Environment::Dev),
                &ConnectionSecrets::default(),
                &statement,
                QueryOptions::default(),
                &ctx,
            )
            .await
            .expect("consulta");

        let phases: Vec<QueryPhase> = outcome.phases().iter().map(|phase| phase.phase()).collect();
        assert_eq!(
            phases,
            vec![
                QueryPhase::Connect,
                QueryPhase::Prepare,
                QueryPhase::Execute,
                QueryPhase::FirstRow,
                QueryPhase::Stream,
                QueryPhase::Finish,
            ]
        );
        assert!(outcome
            .phases()
            .iter()
            .all(|phase| phase.status() == PhaseStatus::Done));
        assert!(outcome
            .phases()
            .iter()
            .all(|phase| phase.duration_ms().is_some()));
        assert!(outcome.phases()[0]
            .detail()
            .is_some_and(|detail| detail.contains("SQLite")));

        let events = sink.events.lock().expect("lock").clone();
        assert!(
            events
                .iter()
                .filter(|event| event.kind == QUERY_PHASE)
                .count()
                >= 12,
            "cada fase emite Running y su estado final"
        );
        assert!(events.iter().any(|event| event.kind == QUERY_PHASE
            && event.payload["phase"] == json!("connect")
            && event.payload["status"] == json!("done")));
        assert!(events.iter().any(|event| event.kind == QUERY_PHASE
            && event.payload["phase"] == json!("stream")
            && event.payload["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("filas"))));
    }

    #[tokio::test]
    async fn f_07_7_insert_skips_row_phases_with_a_reason() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("query.db");
        seed(&path);

        let statement =
            SqlStatement::new("INSERT INTO customers (name) VALUES ('Marta')").expect("SQL");
        let outcome = SqliteQueryExecutor::new()
            .execute(
                &profile(&path, Environment::Dev),
                &ConnectionSecrets::default(),
                &statement,
                QueryOptions::default(),
                &Ctx::new(),
            )
            .await
            .expect("insert");

        let first_row = outcome
            .phases()
            .iter()
            .find(|phase| phase.phase() == QueryPhase::FirstRow)
            .expect("fase primera fila");
        assert_eq!(first_row.status(), PhaseStatus::Skipped);
        assert_eq!(first_row.duration_ms(), None, "nunca 0 falsa");
        assert!(first_row.detail().is_some());
        let stream = outcome
            .phases()
            .iter()
            .find(|phase| phase.phase() == QueryPhase::Stream)
            .expect("fase stream");
        assert_eq!(stream.status(), PhaseStatus::Skipped);
        assert!(outcome.phases().iter().any(
            |phase| phase.phase() == QueryPhase::Finish && phase.status() == PhaseStatus::Done
        ));
    }

    #[tokio::test]
    async fn f_07_1_insert_reports_affected_rows_without_streaming_rows() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("query.db");
        seed(&path);

        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());
        let statement =
            SqlStatement::new("INSERT INTO customers (name) VALUES ('Marta')").expect("SQL");

        let outcome = SqliteQueryExecutor::new()
            .execute(
                &profile(&path, Environment::Dev),
                &ConnectionSecrets::default(),
                &statement,
                QueryOptions::default(),
                &ctx,
            )
            .await
            .expect("insert");

        assert_eq!(outcome.rows(), 0);
        assert_eq!(outcome.affected_rows(), Some(1));
        assert!(outcome.columns().is_empty());
        let events = sink.events.lock().expect("lock").clone();
        assert!(
            events
                .iter()
                .all(|event| event.kind != QUERY_STARTED && event.kind != QUERY_ROWS),
            "una sentencia sin columnas no emite arranque ni filas"
        );
    }

    #[tokio::test]
    async fn f_07_2_locked_connections_reject_writes() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("query.db");
        seed(&path);

        let statement =
            SqlStatement::new("INSERT INTO customers (name) VALUES ('Marta')").expect("SQL");
        let error = SqliteQueryExecutor::new()
            .execute(
                &profile(&path, Environment::Prod),
                &ConnectionSecrets::default(),
                &statement,
                QueryOptions::default(),
                &Ctx::new(),
            )
            .await
            .expect_err("solo lectura");

        assert_eq!(error.code(), "query.read-only");
    }

    #[tokio::test]
    async fn f_07_2_locked_connections_still_allow_reads() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("query.db");
        seed(&path);

        let statement = SqlStatement::new("SELECT count(*) AS total FROM customers").expect("SQL");
        let outcome = SqliteQueryExecutor::new()
            .execute(
                &profile(&path, Environment::Prod),
                &ConnectionSecrets::default(),
                &statement,
                QueryOptions::default(),
                &Ctx::new(),
            )
            .await
            .expect("lectura");

        assert_eq!(outcome.rows(), 1);
    }

    #[tokio::test]
    async fn f_07_1_max_rows_stops_the_stream() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("query.db");
        seed(&path);

        let statement = SqlStatement::new("SELECT id FROM customers ORDER BY id").expect("SQL");
        let outcome = SqliteQueryExecutor::new()
            .execute(
                &profile(&path, Environment::Dev),
                &ConnectionSecrets::default(),
                &statement,
                QueryOptions::new(1),
                &Ctx::new(),
            )
            .await
            .expect("consulta");

        assert_eq!(outcome.rows(), 1);
        assert!(!outcome.cancelled());
    }

    #[tokio::test]
    async fn f_07_2_cancellation_interrupts_a_running_query() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("query.db");
        seed(&path);

        let token = CancelToken::new();
        let ctx = Ctx::with_cancel(token.clone());
        let statement = SqlStatement::new(
            "WITH RECURSIVE counter(x) AS (
                 SELECT 1
                 UNION ALL
                 SELECT x + 1 FROM counter WHERE x < 100000000
             )
             SELECT sum(x) FROM counter",
        )
        .expect("SQL");
        let profile = profile(&path, Environment::Dev);

        let handle = tokio::spawn(async move {
            SqliteQueryExecutor::new()
                .execute(
                    &profile,
                    &ConnectionSecrets::default(),
                    &statement,
                    QueryOptions::new(1_000_000),
                    &ctx,
                )
                .await
        });

        tokio::time::sleep(Duration::from_millis(30)).await;
        token.cancel();

        let outcome = handle.await.expect("tarea").expect("consulta");
        assert!(outcome.cancelled());
    }

    /// #46 · El timeout de sentencia interrumpe la consulta con `query.timeout` y la sesión sigue usable.
    #[tokio::test]
    async fn f_07_2_statement_timeout_cancels_with_a_stable_error() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("query.db");
        seed(&path);
        let executor = SqliteQueryExecutor::new();
        let profile = profile(&path, Environment::Dev);
        let slow = SqlStatement::new(
            "WITH RECURSIVE counter(x) AS (
                 SELECT 1
                 UNION ALL
                 SELECT x + 1 FROM counter WHERE x < 1000000000
             )
             SELECT sum(x) FROM counter",
        )
        .expect("SQL");

        let started = Instant::now();
        let error = executor
            .execute(
                &profile,
                &ConnectionSecrets::default(),
                &slow,
                QueryOptions::default().with_statement_timeout_ms(100),
                &Ctx::new(),
            )
            .await
            .expect_err("timeout");

        assert_eq!(error.code(), "query.timeout");
        assert!(started.elapsed() < Duration::from_secs(5));

        let next = executor
            .execute(
                &profile,
                &ConnectionSecrets::default(),
                &SqlStatement::new("SELECT count(*) FROM customers").expect("SQL"),
                QueryOptions::default().with_statement_timeout_ms(5_000),
                &Ctx::new(),
            )
            .await
            .expect("la sesión sigue usable");
        assert_eq!(next.rows(), 1);
    }

    /// #56 · La consola SQL usa los mismos códigos estables que el grid de datos.
    #[tokio::test]
    async fn f_07_3_constraint_violation_has_the_same_code_as_the_data_grid() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("query.db");
        seed(&path);

        let duplicate =
            SqlStatement::new("INSERT INTO customers (id, name) VALUES (1, 'Otra')").expect("SQL");
        let error = SqliteQueryExecutor::new()
            .execute(
                &profile(&path, Environment::Dev),
                &ConnectionSecrets::default(),
                &duplicate,
                QueryOptions::default(),
                &Ctx::new(),
            )
            .await
            .expect_err("PK duplicada");

        assert_eq!(error.code(), "sqlite.constraint-violation");
    }

    /// #46 · El timeout también corta una escritura larga (sentencia sin columnas).
    #[tokio::test]
    async fn f_07_2_statement_timeout_also_applies_to_statements_without_rows() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("query.db");
        seed(&path);
        let slow_insert = SqlStatement::new(
            "INSERT INTO customers (name)
             WITH RECURSIVE counter(x) AS (
                 SELECT 1 UNION ALL SELECT x + 1 FROM counter WHERE x < 1000000000
             )
             SELECT 'n' || x FROM counter",
        )
        .expect("SQL");

        let error = SqliteQueryExecutor::new()
            .execute(
                &profile(&path, Environment::Dev),
                &ConnectionSecrets::default(),
                &slow_insert,
                QueryOptions::default().with_statement_timeout_ms(100),
                &Ctx::new(),
            )
            .await
            .expect_err("timeout");

        assert_eq!(error.code(), "query.timeout");
    }
}
