// SPDX-License-Identifier: GPL-3.0-or-later

//! Lectura y edición de datos para SQLite (F-08).
//!
//! `rusqlite` es síncrono: todo corre en `spawn_blocking`. La cancelación usa
//! `sqlite3_interrupt` y la escritura se aplica en una transacción. Los identificadores se citan
//! y los valores viajan como parámetros nativos.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use arka_db_core::connections::{ConnectionProfile, ConnectionSecrets};
use arka_db_core::data::{
    CellEdit, DataApplyRequest, DataApplyResult, DataPage, DataReader, DataWriter, PageRequest,
    RowPatch,
};
use arka_db_core::query::{CellValue, ColumnMeta};
use arka_db_core::shared::{AppResult, Ctx, DomainError};
use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{Connection, ErrorCode, OpenFlags};

use crate::data_sql::{
    ensure_row_matched, fetch_limit, guard_write, order_clause, preview, qualified_name,
    take_next_offset, DataDialect,
};

const CANCEL_POLL: Duration = Duration::from_millis(50);
const COUNT_TIMEOUT: Duration = Duration::from_secs(5);

/// Adaptador de datos SQLite.
pub struct SqliteData;

impl SqliteData {
    pub fn new() -> Self {
        Self
    }
}

impl Default for SqliteData {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl DataReader for SqliteData {
    async fn page(
        &self,
        profile: &ConnectionProfile,
        _secrets: &ConnectionSecrets,
        request: &PageRequest,
        ctx: &Ctx,
    ) -> AppResult<DataPage> {
        let path = sqlite_path(profile)?;
        let read_only = profile.read_only().is_locked();
        let request = request.clone();
        let ctx = ctx.clone();

        tokio::task::spawn_blocking(move || page_blocking(&path, read_only, &request, &ctx))
            .await
            .map_err(join_error)?
    }
}

#[async_trait::async_trait]
impl DataWriter for SqliteData {
    async fn apply(
        &self,
        profile: &ConnectionProfile,
        _secrets: &ConnectionSecrets,
        request: &DataApplyRequest,
        ctx: &Ctx,
    ) -> AppResult<DataApplyResult> {
        guard_write(profile, request)?;
        let path = sqlite_path(profile)?;
        let request = request.clone();
        let ctx = ctx.clone();

        tokio::task::spawn_blocking(move || apply_blocking(&path, &request, &ctx))
            .await
            .map_err(join_error)?
    }
}

fn page_blocking(
    path: &str,
    read_only: bool,
    request: &PageRequest,
    ctx: &Ctx,
) -> AppResult<DataPage> {
    if ctx.is_cancelled() {
        return Err(cancelled());
    }

    let connection = open(path, read_only)?;
    let schema = schema_name(request);
    let shape = read_shape(&connection, &schema, request.table())?;
    let select = select_sql(&schema, request, &shape)?;

    let _interrupt = InterruptGuard::start(connection.get_interrupt_handle(), ctx.clone(), None);
    let mut statement = connection
        .prepare(&select)
        .map_err(|error| sqlite_error(error, ctx))?;
    let limit = fetch_limit(request);
    let offset = i64::from(request.offset());
    let mut rows = statement
        .query(rusqlite::params![limit, offset])
        .map_err(|error| sqlite_error(error, ctx))?;

    let mut data = Vec::with_capacity(request.limit() as usize);
    loop {
        if ctx.is_cancelled() {
            return Err(cancelled());
        }
        let row = match rows.next() {
            Ok(Some(row)) => row,
            Ok(None) => break,
            Err(error) => return Err(sqlite_error(error, ctx)),
        };

        let mut values = Vec::with_capacity(shape.columns.len());
        for (index, column) in shape.columns.iter().enumerate() {
            let value = row
                .get_ref(index)
                .map_err(|error| sqlite_error(error, ctx))?;
            values.push(cell_from_sqlite(value, &column.data_type));
        }
        data.push(values);
    }
    drop(rows);
    drop(statement);

    let next_offset = take_next_offset(&mut data, request);
    let total = match (request.offset(), next_offset) {
        (0, None) => u64::try_from(data.len()).ok(),
        (0, Some(_)) => count_rows(&connection, &schema, request.table(), ctx, COUNT_TIMEOUT),
        _ => None,
    };
    if ctx.is_cancelled() {
        return Err(cancelled());
    }

    let columns = shape
        .columns
        .iter()
        .map(|column| {
            ColumnMeta::new(
                column.name.as_str(),
                column.data_type.as_str(),
                column.nullable,
            )
        })
        .collect::<AppResult<Vec<_>>>()?;

    DataPage::new(columns, data, total, next_offset)
}

fn apply_blocking(path: &str, request: &DataApplyRequest, ctx: &Ctx) -> AppResult<DataApplyResult> {
    if ctx.is_cancelled() {
        return Err(cancelled());
    }

    let mut connection = open(path, false)?;
    let schema = schema_name_apply(request);
    let shape = read_shape(&connection, &schema, request.table())?;
    if shape.primary_key.is_empty() {
        return Err(DomainError::new(
            "data.no-primary-key",
            "La tabla no tiene clave primaria: la edición está deshabilitada",
        )
        .with_detail("table", request.table()));
    }
    for patch in request.patches() {
        validate_patch(patch, &shape, request.table())?;
    }

    let sql_preview = preview(
        DataDialect::Sqlite,
        &schema,
        request.table(),
        request.patches(),
    )?;

    let _interrupt = InterruptGuard::start(connection.get_interrupt_handle(), ctx.clone(), None);
    let transaction = connection
        .transaction()
        .map_err(|error| sqlite_error(error, ctx))?;
    let mut affected = 0u64;

    for (row, patch) in request.patches().iter().enumerate() {
        if ctx.is_cancelled() {
            let _ = transaction.rollback();
            return Err(cancelled());
        }
        let (sql, values) = patch_sql(&schema, request.table(), patch)?;
        let changed = transaction
            .execute(&sql, rusqlite::params_from_iter(values.iter()))
            .map_err(|error| sqlite_error(error, ctx))?;
        if let Err(conflict) = ensure_row_matched(changed as u64, row) {
            let _ = transaction.rollback();
            return Err(conflict);
        }
        affected = affected.saturating_add(changed as u64);
    }

    transaction
        .commit()
        .map_err(|error| sqlite_error(error, ctx))?;

    DataApplyResult::new(affected, sql_preview)
}

fn open(path: &str, read_only: bool) -> AppResult<Connection> {
    let flags = if read_only {
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX
    } else {
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX
    };
    Connection::open_with_flags(path, flags).map_err(|error| {
        if error.sqlite_error_code() == Some(ErrorCode::CannotOpen) {
            DomainError::new("sqlite.open-failed", "No se pudo abrir el archivo SQLite")
                .with_detail("cause", error.to_string())
        } else {
            sqlite_error(error, &Ctx::new())
        }
    })
}

fn sqlite_path(profile: &ConnectionProfile) -> AppResult<String> {
    profile
        .location()
        .sqlite_path()
        .map(|path| path.as_str().to_owned())
        .ok_or_else(|| {
            DomainError::new(
                "sqlite.invalid-location",
                "La conexión no apunta a un archivo SQLite",
            )
        })
}

fn schema_name(request: &PageRequest) -> String {
    request
        .schema()
        .or_else(|| request.database())
        .unwrap_or("main")
        .to_owned()
}

fn schema_name_apply(request: &DataApplyRequest) -> String {
    request
        .schema()
        .or_else(|| request.database())
        .unwrap_or("main")
        .to_owned()
}

#[derive(Debug)]
struct ColumnShape {
    name: String,
    data_type: String,
    nullable: bool,
}

#[derive(Debug)]
struct TableShape {
    columns: Vec<ColumnShape>,
    primary_key: Vec<String>,
}

impl TableShape {
    fn has_column(&self, name: &str) -> bool {
        self.columns.iter().any(|column| column.name == name)
    }
}

fn read_shape(connection: &Connection, schema: &str, table: &str) -> AppResult<TableShape> {
    let dialect = DataDialect::Sqlite;
    let sql = format!(
        "PRAGMA {}.table_info({})",
        dialect.quote(schema)?,
        dialect.quote(table)?
    );
    let mut statement = connection
        .prepare(&sql)
        .map_err(|error| sqlite_error(error, &Ctx::new()))?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(5)?,
            ))
        })
        .map_err(|error| sqlite_error(error, &Ctx::new()))?;

    let mut columns = Vec::new();
    let mut primary_key: Vec<(i64, String)> = Vec::new();
    for row in rows {
        let (name, data_type, not_null, pk_order) =
            row.map_err(|error| sqlite_error(error, &Ctx::new()))?;
        let data_type = if data_type.trim().is_empty() {
            "UNKNOWN".to_owned()
        } else {
            data_type
        };
        if pk_order > 0 {
            primary_key.push((pk_order, name.clone()));
        }
        columns.push(ColumnShape {
            name,
            data_type,
            nullable: not_null == 0,
        });
    }

    if columns.is_empty() {
        return Err(DomainError::new(
            "data.unknown-table",
            "No existe la tabla o vista solicitada",
        )
        .with_detail("schema", schema)
        .with_detail("table", table));
    }

    primary_key.sort_by_key(|(order, _)| *order);
    Ok(TableShape {
        columns,
        primary_key: primary_key.into_iter().map(|(_, name)| name).collect(),
    })
}

fn select_sql(schema: &str, request: &PageRequest, shape: &TableShape) -> AppResult<String> {
    let dialect = DataDialect::Sqlite;
    let target = qualified_name(dialect, schema, request.table())?;
    let columns = shape
        .columns
        .iter()
        .map(|column| dialect.quote(&column.name))
        .collect::<AppResult<Vec<_>>>()?
        .join(", ");

    if let Some(column) = request.order_by() {
        if !shape.has_column(column) {
            return Err(unknown_column(column));
        }
    }
    let order = order_clause(request, &shape.primary_key, |column| dialect.quote(column))?;

    Ok(format!(
        "SELECT {columns} FROM {target}{order} LIMIT ? OFFSET ?"
    ))
}

/// Total de la tabla, o `None` si no se pudo contar dentro de `budget`.
fn count_rows(
    connection: &Connection,
    schema: &str,
    table: &str,
    ctx: &Ctx,
    budget: Duration,
) -> Option<u64> {
    if ctx.is_cancelled() {
        return None;
    }
    let target = qualified_name(DataDialect::Sqlite, schema, table).ok()?;
    let _deadline =
        InterruptGuard::start(connection.get_interrupt_handle(), ctx.clone(), Some(budget));
    connection
        .query_row(&format!("SELECT COUNT(*) FROM {target}"), [], |row| {
            row.get::<_, i64>(0)
        })
        .ok()
        .and_then(|total| u64::try_from(total).ok())
}

fn validate_patch(patch: &RowPatch, shape: &TableShape, table: &str) -> AppResult<()> {
    let actual: HashSet<&str> = shape.primary_key.iter().map(String::as_str).collect();
    let given: HashSet<&str> = patch.primary_key().iter().map(CellEdit::column).collect();
    if given != actual || patch.primary_key().len() != shape.primary_key.len() {
        return Err(DomainError::new(
            "data.invalid-primary-key",
            "La clave primaria enviada no coincide con la de la tabla",
        )
        .with_detail("table", table));
    }

    for edit in patch
        .primary_key()
        .iter()
        .chain(patch.changes().iter())
        .chain(patch.expected().iter())
    {
        if !shape.has_column(edit.column()) {
            return Err(unknown_column(edit.column()));
        }
    }
    Ok(())
}

fn patch_sql(schema: &str, table: &str, patch: &RowPatch) -> AppResult<(String, Vec<SqlValue>)> {
    let dialect = DataDialect::Sqlite;
    let target = qualified_name(dialect, schema, table)?;
    let mut values = Vec::with_capacity(patch.primary_key().len() + patch.changes().len());

    if patch.is_delete() {
        let mut conditions = Vec::with_capacity(patch.primary_key().len());
        for edit in patch.primary_key() {
            conditions.push(format!("{} = ?", dialect.quote(edit.column())?));
            values.push(sqlite_value(edit.value())?);
        }
        push_expected(patch, &mut conditions, &mut values)?;
        return Ok((
            format!("DELETE FROM {target} WHERE {}", conditions.join(" AND ")),
            values,
        ));
    }

    let mut assignments = Vec::with_capacity(patch.changes().len());
    for edit in patch.changes() {
        assignments.push(format!("{} = ?", dialect.quote(edit.column())?));
        values.push(sqlite_value(edit.value())?);
    }
    let mut conditions = Vec::with_capacity(patch.primary_key().len());
    for edit in patch.primary_key() {
        conditions.push(format!("{} = ?", dialect.quote(edit.column())?));
        values.push(sqlite_value(edit.value())?);
    }
    push_expected(patch, &mut conditions, &mut values)?;

    Ok((
        format!(
            "UPDATE {target} SET {} WHERE {}",
            assignments.join(", "),
            conditions.join(" AND ")
        ),
        values,
    ))
}

/// Valores originales en el `WHERE` (concurrencia optimista, #67).
fn push_expected(
    patch: &RowPatch,
    conditions: &mut Vec<String>,
    values: &mut Vec<SqlValue>,
) -> AppResult<()> {
    let dialect = DataDialect::Sqlite;
    for edit in patch.expected() {
        conditions.push(dialect.null_safe_equals(&dialect.quote(edit.column())?, "?"));
        values.push(sqlite_value(edit.value())?);
    }
    Ok(())
}

fn sqlite_value(value: &CellValue) -> AppResult<SqlValue> {
    Ok(match value {
        CellValue::Null => SqlValue::Null,
        CellValue::Bool(value) => SqlValue::Integer(if *value { 1 } else { 0 }),
        CellValue::Int(value) => SqlValue::Integer(*value),
        CellValue::Float(value) => SqlValue::Real(*value),
        CellValue::Decimal(value)
        | CellValue::Text(value)
        | CellValue::Json(value)
        | CellValue::Date(value)
        | CellValue::Time(value)
        | CellValue::Timestamp(value) => SqlValue::Text(value.clone()),
        CellValue::Bytes(value) => SqlValue::Blob(decode_hex(value)?),
    })
}

fn decode_hex(value: &str) -> AppResult<Vec<u8>> {
    let hex = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .unwrap_or(value);
    if !hex.len().is_multiple_of(2) || !hex.chars().all(|character| character.is_ascii_hexdigit()) {
        return Err(DomainError::new(
            "data.invalid-value",
            "El valor binario debe ser hexadecimal (0x…)",
        ));
    }

    (0..hex.len())
        .step_by(2)
        .map(|index| {
            u8::from_str_radix(&hex[index..index + 2], 16).map_err(|_| {
                DomainError::new(
                    "data.invalid-value",
                    "El valor binario debe ser hexadecimal (0x…)",
                )
            })
        })
        .collect()
}

fn cell_from_sqlite(value: ValueRef<'_>, data_type: &str) -> CellValue {
    let upper = data_type.to_ascii_uppercase();
    match value {
        ValueRef::Null => CellValue::Null,
        ValueRef::Integer(number) => {
            // SQLite no limita una columna BOOLEAN a 0 y 1.
            match (upper.contains("BOOL"), number) {
                (true, 0 | 1) => CellValue::Bool(number == 1),
                _ => CellValue::Int(number),
            }
        }
        ValueRef::Real(number) => CellValue::Float(number),
        ValueRef::Text(bytes) => {
            let text = String::from_utf8_lossy(bytes).into_owned();
            if upper.contains("JSON") {
                CellValue::Json(text)
            } else if upper.contains("TIMESTAMP") || upper.contains("DATETIME") {
                CellValue::Timestamp(text)
            } else if upper.contains("TIME") {
                CellValue::Time(text)
            } else if upper.contains("DATE") {
                CellValue::Date(text)
            } else if upper.contains("DECIMAL") || upper.contains("NUMERIC") {
                CellValue::Decimal(text)
            } else {
                CellValue::Text(text)
            }
        }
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

fn unknown_column(column: &str) -> DomainError {
    DomainError::new("data.invalid-column", "La columna no existe en la tabla")
        .with_detail("column", column)
}

fn cancelled() -> DomainError {
    DomainError::new("data.cancelled", "La operación de datos fue cancelada")
}

fn join_error(error: tokio::task::JoinError) -> DomainError {
    DomainError::new(
        "data.execution-failed",
        "La operación de datos SQLite se interrumpió",
    )
    .with_detail("cause", error.to_string())
}

fn sqlite_error(error: rusqlite::Error, ctx: &Ctx) -> DomainError {
    if ctx.is_cancelled() || error.sqlite_error_code() == Some(ErrorCode::OperationInterrupted) {
        return cancelled();
    }
    super::errors::sqlite_domain_error(
        &error,
        (
            "data.execution-failed",
            "No se pudo ejecutar la operación de datos SQLite",
        ),
    )
}

/// Hilo que llama a `sqlite3_interrupt` al cancelarse el contexto o vencer el plazo.
struct InterruptGuard {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl InterruptGuard {
    fn start(interrupt: rusqlite::InterruptHandle, ctx: Ctx, budget: Option<Duration>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let started = Instant::now();
        let handle = std::thread::spawn(move || {
            while !thread_stop.load(Ordering::SeqCst) {
                let expired = budget.is_some_and(|budget| started.elapsed() >= budget);
                if ctx.is_cancelled() || expired {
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

    use arka_db_core::connections::{ConnectionId, ConnectionName, Environment, SqlitePath};
    use arka_db_core::data::{CellEdit, DataApplyRequest, PageRequest, RowPatch};
    use arka_db_core::query::CellValue;
    use arka_db_core::shared::{CancelToken, Ctx};

    fn profile(path: &std::path::Path, environment: Environment) -> ConnectionProfile {
        ConnectionProfile::sqlite(
            ConnectionId::new("data-conn").expect("id"),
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
                "CREATE TABLE customers (
                     id INTEGER PRIMARY KEY,
                     name TEXT NOT NULL,
                     active INTEGER NOT NULL DEFAULT 1
                 );
                 INSERT INTO customers (id, name, active) VALUES
                     (1, 'Ana', 1),
                     (2, 'Luis', 0);",
            )
            .expect("datos");
    }

    fn page_request() -> PageRequest {
        PageRequest::new("", "main", "customers", 10, 0, Some("id".to_owned()), false)
            .expect("página")
    }

    fn patch_id(id: i64) -> CellEdit {
        CellEdit::new("id", CellValue::Int(id)).expect("id")
    }

    #[tokio::test]
    async fn f_08_1_sqlite_pages_columns_rows_total_and_next_offset() {
        let directory = tempfile::tempdir().expect("dir");
        let path = directory.path().join("data.db");
        seed(&path);

        let page = SqliteData::new()
            .page(
                &profile(&path, Environment::Dev),
                &ConnectionSecrets::default(),
                &page_request(),
                &Ctx::new(),
            )
            .await
            .expect("página");

        assert_eq!(page.columns().len(), 3);
        assert_eq!(page.columns()[0].name(), "id");
        assert_eq!(page.columns()[1].name(), "name");
        assert_eq!(page.rows().len(), 2);
        assert_eq!(page.rows()[0][0], CellValue::Int(1));
        assert_eq!(page.rows()[0][1], CellValue::Text("Ana".to_owned()));
        assert_eq!(page.total(), Some(2));
        assert_eq!(page.next_offset(), None);
    }

    #[tokio::test]
    async fn f_08_1_sqlite_orders_descending_and_computes_the_next_offset() {
        let directory = tempfile::tempdir().expect("dir");
        let path = directory.path().join("data.db");
        seed(&path);

        let request = PageRequest::new("", "main", "customers", 1, 0, Some("id".to_owned()), true)
            .expect("página");
        let page = SqliteData::new()
            .page(
                &profile(&path, Environment::Dev),
                &ConnectionSecrets::default(),
                &request,
                &Ctx::new(),
            )
            .await
            .expect("página");

        assert_eq!(page.rows().len(), 1);
        assert_eq!(page.rows()[0][0], CellValue::Int(2));
        assert_eq!(page.total(), Some(2));
        assert_eq!(page.next_offset(), Some(1));

        let error = SqliteData::new()
            .page(
                &profile(&path, Environment::Dev),
                &ConnectionSecrets::default(),
                &PageRequest::new(
                    "",
                    "main",
                    "customers",
                    1,
                    0,
                    Some("missing".to_owned()),
                    false,
                )
                .expect("petición"),
                &Ctx::new(),
            )
            .await
            .expect_err("columna inexistente");
        assert_eq!(error.code(), "data.invalid-column");
    }

    #[tokio::test]
    async fn f_08_2_sqlite_updates_and_deletes_by_primary_key() {
        let directory = tempfile::tempdir().expect("dir");
        let path = directory.path().join("data.db");
        seed(&path);
        let adapter = SqliteData::new();
        let profile = profile(&path, Environment::Dev);
        let secrets = ConnectionSecrets::default();

        let update = RowPatch::new(
            vec![patch_id(1)],
            vec![CellEdit::new("name", CellValue::Text("Ana María".to_owned())).expect("nombre")],
        )
        .expect("fila");
        let request =
            DataApplyRequest::new("", "main", "customers", vec![update], None).expect("petición");
        let result = adapter
            .apply(&profile, &secrets, &request, &Ctx::new())
            .await
            .expect("update");
        assert_eq!(result.affected(), 1);
        assert!(result
            .sql_preview()
            .contains("UPDATE \"main\".\"customers\""));
        assert!(result.sql_preview().contains("\"name\" = ?"));
        assert!(!result.sql_preview().contains("Ana María"));

        let page = adapter
            .page(&profile, &secrets, &page_request(), &Ctx::new())
            .await
            .expect("página");
        assert_eq!(
            page.rows()[0][1],
            CellValue::Text("Ana María".to_owned()),
            "el update se persiste"
        );

        let delete = RowPatch::new(vec![patch_id(2)], Vec::new()).expect("borrado");
        let request =
            DataApplyRequest::new("", "main", "customers", vec![delete], None).expect("petición");
        let result = adapter
            .apply(&profile, &secrets, &request, &Ctx::new())
            .await
            .expect("delete");
        assert_eq!(result.affected(), 1);
        assert!(result
            .sql_preview()
            .starts_with("DELETE FROM \"main\".\"customers\""));

        let page = adapter
            .page(&profile, &secrets, &page_request(), &Ctx::new())
            .await
            .expect("página");
        assert_eq!(page.rows().len(), 1);
        assert_eq!(page.total(), Some(1));
    }

    #[tokio::test]
    async fn f_08_4_issue_67_a_row_changed_by_someone_else_is_a_conflict_not_a_lost_update() {
        let directory = tempfile::tempdir().expect("dir");
        let path = directory.path().join("data.db");
        seed(&path);
        let adapter = SqliteData::new();
        let profile = profile(&path, Environment::Dev);
        let secrets = ConnectionSecrets::default();
        let text = |value: &str| CellValue::Text(value.to_owned());
        let name = |value: &str| CellEdit::new("name", text(value)).expect("nombre");

        // Otra sesión renombra a «Ana» después de que la leyéramos.
        Connection::open(&path)
            .expect("abrir")
            .execute("UPDATE customers SET name = 'Ana B' WHERE id = 1", [])
            .expect("edición concurrente");

        let stale = RowPatch::new(vec![patch_id(1)], vec![name("Ana María")])
            .expect("fila")
            .with_expected(vec![name("Ana")])
            .expect("original");
        let second = RowPatch::new(
            vec![patch_id(2)],
            vec![CellEdit::new("name", text("Luisa")).expect("nombre")],
        )
        .expect("fila");
        let request = DataApplyRequest::new("", "main", "customers", vec![second, stale], None)
            .expect("petición");
        let error = adapter
            .apply(&profile, &secrets, &request, &Ctx::new())
            .await
            .expect_err("conflicto");
        assert_eq!(error.code(), "data.conflict");
        assert_eq!(error.details().get("row").map(String::as_str), Some("2"));

        let page = adapter
            .page(&profile, &secrets, &page_request(), &Ctx::new())
            .await
            .expect("página");
        assert_eq!(page.rows()[0][1], text("Ana B"), "no se sobrescribe");
        assert_eq!(
            page.rows()[1][1],
            text("Luis"),
            "la transacción se revierte"
        );

        // Con el original correcto (y NULL-safe) la edición se aplica.
        let fresh = RowPatch::new(vec![patch_id(1)], vec![name("Ana María")])
            .expect("fila")
            .with_expected(vec![name("Ana B")])
            .expect("original");
        let request =
            DataApplyRequest::new("", "main", "customers", vec![fresh], None).expect("petición");
        let result = adapter
            .apply(&profile, &secrets, &request, &Ctx::new())
            .await
            .expect("sin conflicto");
        assert_eq!(result.affected(), 1);
    }

    #[tokio::test]
    async fn f_08_3_sqlite_tables_without_primary_key_are_read_only() {
        let directory = tempfile::tempdir().expect("dir");
        let path = directory.path().join("data.db");
        let connection = Connection::open(&path).expect("abrir");
        connection
            .execute_batch(
                "CREATE TABLE logs (message TEXT);
                 INSERT INTO logs (message) VALUES ('hola');",
            )
            .expect("datos");
        drop(connection);

        let adapter = SqliteData::new();
        let profile = profile(&path, Environment::Dev);
        let secrets = ConnectionSecrets::default();

        let page = adapter
            .page(
                &profile,
                &secrets,
                &PageRequest::new("", "main", "logs", 10, 0, None, false).expect("página"),
                &Ctx::new(),
            )
            .await
            .expect("lectura");
        assert_eq!(page.rows().len(), 1);

        let patch = RowPatch::new(
            vec![CellEdit::new("rowid", CellValue::Int(1)).expect("rowid")],
            vec![CellEdit::new("message", CellValue::Text("otra".to_owned())).expect("texto")],
        )
        .expect("fila");
        let request =
            DataApplyRequest::new("", "main", "logs", vec![patch], None).expect("petición");
        let error = adapter
            .apply(&profile, &secrets, &request, &Ctx::new())
            .await
            .expect_err("sin PK");
        assert_eq!(error.code(), "data.no-primary-key");
    }

    #[tokio::test]
    async fn f_08_4_sqlite_locked_connections_read_but_never_write() {
        let directory = tempfile::tempdir().expect("dir");
        let path = directory.path().join("data.db");
        seed(&path);
        let adapter = SqliteData::new();
        let profile = profile(&path, Environment::Prod);
        let secrets = ConnectionSecrets::default();

        let page = adapter
            .page(&profile, &secrets, &page_request(), &Ctx::new())
            .await
            .expect("lectura permitida");
        assert_eq!(page.rows().len(), 2);

        let patch = RowPatch::new(
            vec![patch_id(1)],
            vec![CellEdit::new("name", CellValue::Text("X".to_owned())).expect("texto")],
        )
        .expect("fila");
        let request =
            DataApplyRequest::new("", "main", "customers", vec![patch], None).expect("petición");
        let error = adapter
            .apply(&profile, &secrets, &request, &Ctx::new())
            .await
            .expect_err("solo lectura");
        assert_eq!(error.code(), "data.read-only");
    }

    #[tokio::test]
    async fn f_08_1_sqlite_counts_once_and_pages_in_primary_key_order() {
        let directory = tempfile::tempdir().expect("dir");
        let path = directory.path().join("data.db");
        Connection::open(&path)
            .expect("abrir")
            .execute_batch(
                "CREATE TABLE t (id TEXT, same INT, PRIMARY KEY (id));
                 INSERT INTO t VALUES ('c', 0), ('a', 0), ('d', 0), ('b', 0);",
            )
            .expect("datos");
        let adapter = SqliteData::new();
        let profile = profile(&path, Environment::Dev);
        let secrets = ConnectionSecrets::default();
        let mut seen = Vec::new();
        for (offset, total, next) in [(0, Some(4), Some(2)), (2, None, None)] {
            let request =
                PageRequest::new("", "main", "t", 2, offset, Some("same".to_owned()), false)
                    .expect("página");
            let page = adapter
                .page(&profile, &secrets, &request, &Ctx::new())
                .await
                .expect("página");
            assert_eq!((page.total(), page.next_offset()), (total, next));
            seen.extend(page.rows().iter().map(|row| row[0].clone()));
        }
        let text = |value: &str| CellValue::Text(value.to_owned());
        assert_eq!(seen, [text("a"), text("b"), text("c"), text("d")]);
    }

    #[test]
    fn f_08_1_sqlite_count_stops_when_its_budget_expires() {
        let connection = Connection::open_in_memory().expect("memoria");
        connection
            .execute_batch(
                "CREATE VIEW slow AS WITH RECURSIVE n (i) AS
                     (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT i FROM n;",
            )
            .expect("vista infinita");
        let started = Instant::now();
        let budget = Duration::from_millis(100);
        assert_eq!(
            count_rows(&connection, "main", "slow", &Ctx::new(), budget),
            None
        );
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn f_08_4_sqlite_free_form_values_round_trip() {
        let directory = tempfile::tempdir().expect("dir");
        let path = directory.path().join("data.db");
        Connection::open(&path)
            .expect("abrir")
            .execute_batch(
                "CREATE TABLE t (at TIMESTAMP PRIMARY KEY, d DATE, n DECIMAL, j JSON, b BLOB, ok BOOLEAN);
                 INSERT INTO t VALUES ('2026-12-31T10:00:00Z', '31/12/2026', 'N/A', '', x'', 5);",
            )
            .expect("datos");
        let adapter = SqliteData::new();
        let profile = profile(&path, Environment::Dev);
        let secrets = ConnectionSecrets::default();
        let request = PageRequest::new("", "main", "t", 10, 0, None, false).expect("página");
        let page = adapter
            .page(&profile, &secrets, &request, &Ctx::new())
            .await
            .expect("página");
        let edits: Vec<CellEdit> = page
            .columns()
            .iter()
            .zip(&page.rows()[0])
            .map(|(column, value)| CellEdit::new(column.name(), value.clone()).expect("celda"))
            .collect();
        let patch = RowPatch::new(vec![edits[0].clone()], edits[1..].to_vec())
            .expect("fila")
            .with_expected(edits[1..].to_vec())
            .expect("originales");
        let request = DataApplyRequest::new("", "main", "t", vec![patch], None).expect("petición");
        let result = adapter
            .apply(&profile, &secrets, &request, &Ctx::new())
            .await
            .expect("sin conflicto");
        assert_eq!(result.affected(), 1);
    }

    #[tokio::test]
    async fn f_08_1_sqlite_reports_unknown_tables_and_cancellation() {
        let directory = tempfile::tempdir().expect("dir");
        let path = directory.path().join("data.db");
        seed(&path);
        let adapter = SqliteData::new();
        let profile = profile(&path, Environment::Dev);

        let error = adapter
            .page(
                &profile,
                &ConnectionSecrets::default(),
                &PageRequest::new("", "main", "missing", 10, 0, None, false).expect("petición"),
                &Ctx::new(),
            )
            .await
            .expect_err("tabla inexistente");
        assert_eq!(error.code(), "data.unknown-table");

        let token = CancelToken::new();
        token.cancel();
        let error = adapter
            .page(
                &profile,
                &ConnectionSecrets::default(),
                &page_request(),
                &Ctx::with_cancel(token),
            )
            .await
            .expect_err("cancelada");
        assert_eq!(error.code(), "data.cancelled");
    }
}
