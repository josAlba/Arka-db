// SPDX-License-Identifier: GPL-3.0-or-later

//! Ejecución y streaming para SQLite (F-07.1, F-07.2).
//!
//! `rusqlite` es síncrono: la consulta corre en `spawn_blocking`. La cancelación usa
//! `sqlite3_interrupt` mediante un hilo que vigila el `Ctx`; la conexión se abre en solo lectura
//! cuando la política de la conexión está bloqueada.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use arka_db_core::connections::{ConnectionProfile, ConnectionSecrets};
use arka_db_core::query::{
    CellValue, ColumnMeta, QueryExecutor, QueryOptions, QueryOutcome, SqlStatement, StatementKind,
};
use arka_db_core::shared::{AppResult, Ctx, DomainError};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};

const BATCH_SIZE: usize = 256;
const CANCEL_POLL: Duration = Duration::from_millis(50);

pub struct SqliteQueryExecutor;

impl SqliteQueryExecutor {
    pub fn new() -> Self {
        Self
    }
}

impl Default for SqliteQueryExecutor {
    fn default() -> Self {
        Self::new()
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
        let sql = statement.text().to_owned();
        let kind = statement.kind();
        let ctx = ctx.clone();

        tokio::task::spawn_blocking(move || run(&path, read_only, &sql, kind, options, &ctx))
            .await
            .map_err(|error| {
                DomainError::new(
                    "sqlite.query-failed",
                    "La ejecución de SQLite se interrumpió",
                )
                .with_detail("cause", error.to_string())
            })?
    }
}

fn run(
    path: &str,
    read_only: bool,
    sql: &str,
    kind: StatementKind,
    options: QueryOptions,
    ctx: &Ctx,
) -> AppResult<QueryOutcome> {
    let flags = if read_only {
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX
    } else {
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX
    };
    let connection = Connection::open_with_flags(path, flags).map_err(sqlite_query_error)?;
    let mut statement = connection.prepare(sql).map_err(sqlite_query_error)?;

    if statement.column_count() == 0 {
        let affected_rows = statement.execute([]).map_err(sqlite_query_error)?;
        return Ok(QueryOutcome::new(
            Vec::new(),
            0,
            Some(affected_rows as u64),
            0,
            false,
            kind,
        ));
    }

    let columns = statement
        .columns()
        .iter()
        .map(|column| ColumnMeta::new(column.name(), column.decl_type().unwrap_or("text"), true))
        .collect::<AppResult<Vec<_>>>()?;

    crate::emit_started(ctx, &columns, kind)?;

    let _interrupt = InterruptGuard::start(connection.get_interrupt_handle(), ctx.clone());
    let mut rows = statement.query([]).map_err(sqlite_query_error)?;

    let max_rows = u64::from(options.max_rows);
    let mut rows_count: u64 = 0;
    let mut batch_index: u32 = 0;
    let mut buffer: Vec<Vec<CellValue>> = Vec::with_capacity(BATCH_SIZE);
    let mut cancelled = false;

    loop {
        if ctx.is_cancelled() {
            cancelled = true;
            break;
        }

        match rows.next() {
            Ok(Some(row)) => {
                let mut values = Vec::with_capacity(columns.len());
                for index in 0..columns.len() {
                    let value = row.get_ref(index).map_err(sqlite_query_error)?;
                    values.push(cell(value));
                }
                buffer.push(values);
                rows_count = rows_count.saturating_add(1);

                if buffer.len() >= BATCH_SIZE {
                    crate::emit_row_batch(ctx, batch_index, &mut buffer)?;
                    batch_index = batch_index.saturating_add(1);
                }
                if rows_count >= max_rows {
                    break;
                }
            }
            Ok(None) => break,
            Err(error) => {
                if ctx.is_cancelled() {
                    cancelled = true;
                    break;
                }
                return Err(sqlite_query_error(error));
            }
        }
    }

    if !buffer.is_empty() {
        crate::emit_row_batch(ctx, batch_index, &mut buffer)?;
    }

    if ctx.is_cancelled() {
        cancelled = true;
    }

    Ok(QueryOutcome::new(
        columns, rows_count, None, 0, cancelled, kind,
    ))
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
    DomainError::new(
        "sqlite.query-failed",
        "No se pudo ejecutar la consulta SQLite",
    )
    .with_detail("cause", error.to_string())
}

/// Hilo que llama a `sqlite3_interrupt` mientras el contexto siga cancelado.
struct InterruptGuard {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl InterruptGuard {
    fn start(interrupt: rusqlite::InterruptHandle, ctx: Ctx) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            while !thread_stop.load(Ordering::SeqCst) {
                if ctx.is_cancelled() {
                    interrupt.interrupt();
                    break;
                }
                std::thread::sleep(CANCEL_POLL);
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
    use arka_db_core::query::{StreamEvent, QUERY_ROWS, QUERY_STARTED};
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
        assert_eq!(events[0].kind, QUERY_STARTED);
        assert_eq!(events[0].payload["kind"], json!("select"));
        assert_eq!(events[0].payload["columns"][0]["name"], json!("id"));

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
        assert!(sink.events.lock().expect("lock").is_empty());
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
}
