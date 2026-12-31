// SPDX-License-Identifier: GPL-3.0-or-later

//! Lectura y edición de datos para MySQL/MariaDB (F-08).
//!
//! Usa el protocolo binario preparado de `mysql_async` (`exec`/`exec_drop`) para enlazar los
//! valores. Las sentencias de escritura se aplican en una transacción y la cancelación usa
//! `KILL QUERY` desde otra conexión del mismo pool.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use arka_db_core::connections::{ConnectionProfile, ConnectionSecrets, ServerTarget};
use arka_db_core::data::{
    split_offset, CellEdit, DataApplyRequest, DataApplyResult, DataPage, DataReader, DataWriter,
    PageRequest, RowPatch,
};
use arka_db_core::query::{CellValue, ColumnMeta};
use arka_db_core::shared::{AppResult, Ctx, DomainError};
use mysql_async::prelude::Queryable;
use mysql_async::{Conn, Pool, Row, TxOpts, Value};

use super::catalog::{connect_cancellable, connect_for_data_writes, mysql_error};
use crate::data_sql::{
    ensure_row_matched, fetch_limit, guard_write, order_clause, preview, qualified_name,
    take_next_offset, DataDialect,
};

const CANCEL_POLL: Duration = Duration::from_millis(50);
const CANCEL_TIMEOUT: Duration = Duration::from_secs(5);
const COUNT_TIMEOUT: Duration = Duration::from_secs(5);
/// Margen local por si el servidor no llega a responder.
const COUNT_GRACE: Duration = Duration::from_secs(2);

/// Adaptador de datos MySQL/MariaDB.
pub struct MySqlData;

impl MySqlData {
    pub fn new() -> Self {
        Self
    }
}

impl Default for MySqlData {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl DataReader for MySqlData {
    async fn page(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        request: &PageRequest,
        ctx: &Ctx,
    ) -> AppResult<DataPage> {
        let target = network_target(profile)?;
        let (pool, mut connection) = connect_cancellable(
            target,
            profile.tls(),
            secrets,
            profile.read_only().is_locked(),
            ctx,
        )
        .await?;
        let schema = schema_for(request.schema(), request.database(), target)?;

        let stop = Arc::new(AtomicBool::new(false));
        let cancel_task = spawn_cancel_watcher(
            pool.clone(),
            connection.id(),
            ctx.clone(),
            Arc::clone(&stop),
        );
        let outcome = page_connected(&mut connection, &schema, request, ctx).await;
        stop.store(true, Ordering::SeqCst);
        let _ = cancel_task.await;
        drop(connection);
        let _ = pool.disconnect().await;

        outcome
    }
}

#[async_trait::async_trait]
impl DataWriter for MySqlData {
    async fn apply(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        request: &DataApplyRequest,
        ctx: &Ctx,
    ) -> AppResult<DataApplyResult> {
        guard_write(profile, request)?;
        let target = network_target(profile)?;
        let (pool, mut connection) =
            connect_for_data_writes(target, profile.tls(), secrets, ctx).await?;
        let schema = schema_for(request.schema(), request.database(), target)?;

        let stop = Arc::new(AtomicBool::new(false));
        let cancel_task = spawn_cancel_watcher(
            pool.clone(),
            connection.id(),
            ctx.clone(),
            Arc::clone(&stop),
        );
        let outcome = apply_connected(&mut connection, &schema, request, ctx).await;
        stop.store(true, Ordering::SeqCst);
        let _ = cancel_task.await;
        drop(connection);
        let _ = pool.disconnect().await;

        outcome
    }
}

fn network_target(profile: &ConnectionProfile) -> AppResult<&ServerTarget> {
    profile.location().server_target().ok_or_else(|| {
        DomainError::new(
            "mysql.invalid-location",
            "La conexión MySQL/MariaDB no tiene destino de red",
        )
    })
}

fn schema_for(
    schema: Option<&str>,
    database: Option<&str>,
    target: &ServerTarget,
) -> AppResult<String> {
    schema
        .or(database)
        .or_else(|| target.database())
        .map(str::to_owned)
        .ok_or_else(|| {
            DomainError::new(
                "data.invalid-request",
                "Indica la base de datos para leer o editar la tabla",
            )
        })
}

fn spawn_cancel_watcher(
    pool: Pool,
    connection_id: u32,
    ctx: Ctx,
    stop: Arc<AtomicBool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            if ctx.is_cancelled() {
                if let Ok(Ok(mut killer)) =
                    tokio::time::timeout(CANCEL_TIMEOUT, pool.get_conn()).await
                {
                    // `KILL QUERY` no admite marcadores: el id es un entero del propio driver.
                    let _ = tokio::time::timeout(
                        CANCEL_TIMEOUT,
                        killer.query_drop(format!("KILL QUERY {connection_id}")),
                    )
                    .await;
                }
                break;
            }
            tokio::time::sleep(CANCEL_POLL).await;
        }
    })
}

async fn page_connected(
    connection: &mut Conn,
    schema: &str,
    request: &PageRequest,
    ctx: &Ctx,
) -> AppResult<DataPage> {
    if ctx.is_cancelled() {
        return Err(cancelled());
    }
    let shape = read_shape(connection, schema, request.table()).await?;
    let select = select_sql(schema, request, &shape)?;

    let rows: Vec<Row> = connection
        .exec(&select, (fetch_limit(request), i64::from(request.offset())))
        .await
        .map_err(|error| mysql_data_error(error, ctx))?;

    let mut data = Vec::with_capacity(rows.len());
    for row in &rows {
        let mut values = Vec::with_capacity(shape.columns.len());
        for (index, column) in shape.columns.iter().enumerate() {
            values.push(cell_from_mysql(row.as_ref(index), column));
        }
        data.push(values);
    }

    let next_offset = take_next_offset(&mut data, request);
    let total = match (request.offset(), next_offset) {
        (0, None) => u64::try_from(data.len()).ok(),
        (0, Some(_)) => count_rows(connection, schema, request.table(), ctx).await,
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

async fn apply_connected(
    connection: &mut Conn,
    schema: &str,
    request: &DataApplyRequest,
    ctx: &Ctx,
) -> AppResult<DataApplyResult> {
    if ctx.is_cancelled() {
        return Err(cancelled());
    }
    let shape = read_shape(connection, schema, request.table()).await?;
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
        DataDialect::MySql,
        schema,
        request.table(),
        request.patches(),
    )?;

    let mut transaction = connection
        .start_transaction(TxOpts::default())
        .await
        .map_err(|error| mysql_data_error(error, ctx))?;
    let mut affected = 0u64;

    for (row, patch) in request.patches().iter().enumerate() {
        if ctx.is_cancelled() {
            let _ = transaction.rollback().await;
            return Err(cancelled());
        }
        let (sql, params) = patch_sql(schema, request.table(), patch, &shape)?;
        if let Err(error) = transaction.exec_drop(&sql, params).await {
            let _ = transaction.rollback().await;
            return Err(mysql_data_error(error, ctx));
        }
        // Con CLIENT_FOUND_ROWS, `affected_rows` cuenta filas encontradas: reescribir el mismo
        // valor no se confunde con un conflicto.
        let changed = transaction.affected_rows();
        if let Err(conflict) = ensure_row_matched(changed, row) {
            let _ = transaction.rollback().await;
            return Err(conflict);
        }
        affected = affected.saturating_add(changed);
    }

    transaction
        .commit()
        .await
        .map_err(|error| mysql_data_error(error, ctx))?;

    DataApplyResult::new(affected, sql_preview)
}

async fn read_shape(connection: &mut Conn, schema: &str, table: &str) -> AppResult<TableShape> {
    let rows: Vec<ColumnRow> = connection
        .exec(
            "SELECT COLUMN_NAME, DATA_TYPE, COLUMN_TYPE, IS_NULLABLE \
             FROM INFORMATION_SCHEMA.COLUMNS \
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? \
             ORDER BY ORDINAL_POSITION",
            (schema.to_owned(), table.to_owned()),
        )
        .await
        .map_err(|error| mysql_data_error(error, &Ctx::new()))?;

    if rows.is_empty() {
        return Err(DomainError::new(
            "data.unknown-table",
            "No existe la tabla o vista solicitada",
        )
        .with_detail("schema", schema)
        .with_detail("table", table));
    }

    let mut columns = Vec::with_capacity(rows.len());
    let primary_key: Vec<String> = connection
        .exec(
            "SELECT COLUMN_NAME FROM INFORMATION_SCHEMA.KEY_COLUMN_USAGE \
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? AND CONSTRAINT_NAME = 'PRIMARY' \
             ORDER BY ORDINAL_POSITION",
            (schema.to_owned(), table.to_owned()),
        )
        .await
        .map_err(|error| mysql_data_error(error, &Ctx::new()))?;
    for (name, data_type, column_type, nullable) in rows {
        columns.push(ColumnShape {
            name,
            data_type,
            column_type,
            nullable: nullable == "YES",
        });
    }

    Ok(TableShape {
        columns,
        primary_key,
    })
}

type ColumnRow = (String, String, String, String);

#[derive(Debug)]
struct ColumnShape {
    name: String,
    data_type: String,
    column_type: String,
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

    fn column(&self, name: &str) -> AppResult<&ColumnShape> {
        self.columns
            .iter()
            .find(|column| column.name == name)
            .ok_or_else(|| unknown_column(name))
    }
}

impl ColumnShape {
    fn is_type(&self, names: &[&str]) -> bool {
        names
            .iter()
            .any(|name| self.data_type.eq_ignore_ascii_case(name))
    }

    fn is_binary(&self) -> bool {
        self.is_type(&[
            "binary",
            "varbinary",
            "tinyblob",
            "blob",
            "mediumblob",
            "longblob",
        ])
    }
}

fn select_sql(schema: &str, request: &PageRequest, shape: &TableShape) -> AppResult<String> {
    let dialect = DataDialect::MySql;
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

/// Total de la tabla dentro del presupuesto. El límite lo aplica el servidor: soltar la espera
/// local dejaría el recuento corriendo allí. MariaDB no entiende el hint de MySQL.
async fn count_rows(connection: &mut Conn, schema: &str, table: &str, ctx: &Ctx) -> Option<u64> {
    if ctx.is_cancelled() {
        return None;
    }
    let target = qualified_name(DataDialect::MySql, schema, table).ok()?;
    let counted = async {
        let version: Option<String> = connection.query_first("SELECT VERSION()").await?;
        let count = if version.is_some_and(|version| version.contains("MariaDB")) {
            format!(
                "SET STATEMENT max_statement_time = {} FOR SELECT COUNT(*) FROM {target}",
                COUNT_TIMEOUT.as_secs()
            )
        } else {
            format!(
                "SELECT /*+ MAX_EXECUTION_TIME({}) */ COUNT(*) FROM {target}",
                COUNT_TIMEOUT.as_millis()
            )
        };
        connection.query_first::<u64, _>(count).await
    };
    match tokio::time::timeout(COUNT_TIMEOUT + COUNT_GRACE, counted).await {
        Ok(Ok(value)) => value,
        _ => None,
    }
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

fn patch_sql(
    schema: &str,
    table: &str,
    patch: &RowPatch,
    shape: &TableShape,
) -> AppResult<(String, Vec<Value>)> {
    let dialect = DataDialect::MySql;
    let target = qualified_name(dialect, schema, table)?;
    let mut values = Vec::with_capacity(patch.primary_key().len() + patch.changes().len());

    if patch.is_delete() {
        let mut conditions = Vec::with_capacity(patch.primary_key().len());
        for edit in patch.primary_key() {
            conditions.push(format!(
                "{} = {}",
                dialect.quote(edit.column())?,
                bind(shape, edit, &mut values)?
            ));
        }
        push_expected(patch, shape, &mut conditions, &mut values)?;
        return Ok((
            format!("DELETE FROM {target} WHERE {}", conditions.join(" AND ")),
            values,
        ));
    }

    let mut assignments = Vec::with_capacity(patch.changes().len());
    for edit in patch.changes() {
        assignments.push(format!(
            "{} = {}",
            dialect.quote(edit.column())?,
            bind(shape, edit, &mut values)?
        ));
    }
    let mut conditions = Vec::with_capacity(patch.primary_key().len());
    for edit in patch.primary_key() {
        conditions.push(format!(
            "{} = {}",
            dialect.quote(edit.column())?,
            bind(shape, edit, &mut values)?
        ));
    }
    push_expected(patch, shape, &mut conditions, &mut values)?;

    Ok((
        format!(
            "UPDATE {target} SET {} WHERE {}",
            assignments.join(", "),
            conditions.join(" AND ")
        ),
        values,
    ))
}

/// Valores originales en el `WHERE` (concurrencia optimista, #67). `<=>` es la igualdad
/// NULL-safe; un JSON se compara por su texto normalizado, que es el que se leyó.
fn push_expected(
    patch: &RowPatch,
    shape: &TableShape,
    conditions: &mut Vec<String>,
    values: &mut Vec<Value>,
) -> AppResult<()> {
    let dialect = DataDialect::MySql;
    for edit in patch.expected() {
        let column = dialect.quote(edit.column())?;
        let column = if matches!(edit.value(), CellValue::Json(_)) {
            format!("CAST({column} AS CHAR)")
        } else {
            column
        };
        let value = bind(shape, edit, values)?;
        conditions.push(dialect.null_safe_equals(&column, &value));
    }
    Ok(())
}

/// Añade el valor de una celda a los parámetros y devuelve la expresión que lo recibe.
fn bind(shape: &TableShape, edit: &CellEdit, values: &mut Vec<Value>) -> AppResult<String> {
    let column = shape.column(edit.column())?;
    if column.is_type(&["bit"]) {
        values.push(bit_value(edit)?);
        return Ok("?".to_owned());
    }
    if let CellValue::Timestamp(text) | CellValue::Time(text) = edit.value() {
        if let Some((clock, Some(offset))) = split_offset(text) {
            if !column.is_type(&["timestamp", "datetime"]) {
                return Err(invalid_value(
                    edit.column(),
                    "Esta columna no guarda zona horaria: quita el desfase",
                ));
            }
            // MariaDB no admite el desfase en el literal; así se convierte igual en ambos.
            values.push(mysql_value(&CellValue::Timestamp(clock.to_owned()))?);
            values.push(Value::Bytes(offset.into_bytes()));
            return Ok("CONVERT_TZ(?, ?, @@session.time_zone)".to_owned());
        }
    }
    values.push(mysql_value(edit.value())?);
    Ok("?".to_owned())
}

/// `BIT` es un número: enviado como texto, MySQL guardaría el código de sus caracteres.
fn bit_value(edit: &CellEdit) -> AppResult<Value> {
    let number = match edit.value() {
        CellValue::Null => return Ok(Value::NULL),
        CellValue::Bool(value) => Some(u64::from(*value)),
        CellValue::Int(value) => u64::try_from(*value).ok(),
        CellValue::Decimal(text) | CellValue::Text(text) => {
            let text = text.trim();
            match text
                .strip_prefix("b'")
                .and_then(|bits| bits.strip_suffix('\''))
            {
                Some(bits) => u64::from_str_radix(bits, 2).ok(),
                None => text.parse().ok(),
            }
        }
        CellValue::Bytes(hex) => {
            let bytes = decode_hex(hex)?;
            (bytes.len() <= 8).then(|| bits_to_number(&bytes))
        }
        _ => None,
    };
    number.map(Value::UInt).ok_or_else(|| {
        invalid_value(
            edit.column(),
            "Una columna BIT se escribe como un número entero sin signo",
        )
    })
}

fn bits_to_number(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0, |number, byte| (number << 8) | u64::from(*byte))
}

fn unsigned_cell(number: u64) -> CellValue {
    i64::try_from(number)
        .map(CellValue::Int)
        .unwrap_or_else(|_| CellValue::Decimal(number.to_string()))
}

fn invalid_value(column: &str, message: &'static str) -> DomainError {
    DomainError::new("data.invalid-value", message).with_detail("column", column)
}

fn mysql_value(value: &CellValue) -> AppResult<Value> {
    Ok(match value {
        CellValue::Null => Value::NULL,
        CellValue::Bool(value) => Value::Int(if *value { 1 } else { 0 }),
        CellValue::Int(value) => Value::Int(*value),
        CellValue::Float(value) => Value::Double(*value),
        CellValue::Decimal(value) | CellValue::Text(value) | CellValue::Json(value) => {
            Value::Bytes(value.as_bytes().to_vec())
        }
        CellValue::Bytes(value) => Value::Bytes(decode_hex(value)?),
        CellValue::Date(value) => parse_date(value)
            .map(|(year, month, day)| Value::Date(year, month, day, 0, 0, 0, 0))
            .unwrap_or_else(|| Value::Bytes(value.as_bytes().to_vec())),
        CellValue::Time(value) => parse_time(value)
            .map(|(negative, days, hours, minutes, seconds, micros)| {
                Value::Time(negative, days, hours, minutes, seconds, micros)
            })
            .unwrap_or_else(|| Value::Bytes(value.as_bytes().to_vec())),
        CellValue::Timestamp(value) => parse_timestamp(value)
            .map(|(year, month, day, hour, minute, second, micros)| {
                Value::Date(year, month, day, hour, minute, second, micros)
            })
            .unwrap_or_else(|| Value::Bytes(value.as_bytes().to_vec())),
    })
}

fn parse_date(text: &str) -> Option<(u16, u8, u8)> {
    let mut parts = text.split('-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let day = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((year, month, day))
}

fn parse_timestamp(text: &str) -> Option<(u16, u8, u8, u8, u8, u8, u32)> {
    let (date, rest) = text.split_once(['T', ' '])?;
    let (year, month, day) = parse_date(date)?;
    let (negative, days, hours, minutes, seconds, micros) = parse_time(rest)?;
    if negative || days != 0 {
        return None;
    }
    Some((year, month, day, hours, minutes, seconds, micros))
}

fn parse_time(text: &str) -> Option<(bool, u32, u8, u8, u8, u32)> {
    let mut parts = text.split(':');
    let hours = parts.next()?;
    let minutes = parts.next()?.parse().ok()?;
    let seconds = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let (seconds, micros) = match seconds.split_once('.') {
        Some((seconds, fraction)) => {
            let micros = format!("{fraction:0<6}");
            (seconds.parse().ok()?, micros[..6].parse().ok()?)
        }
        None => (seconds.parse().ok()?, 0),
    };
    let (negative, hours) = match hours.strip_prefix('-') {
        Some(hours) => (true, hours),
        None => (false, hours),
    };
    // `TIME` llega a 838 horas: el protocolo las separa en días y horas.
    let hours: u32 = hours.parse().ok()?;
    let clock_hours = u8::try_from(hours % 24).ok()?;
    Some((negative, hours / 24, clock_hours, minutes, seconds, micros))
}

fn cell_from_mysql(value: Option<&Value>, column: &ColumnShape) -> CellValue {
    let upper = column.data_type.to_ascii_uppercase();
    let column_type = column.column_type.to_ascii_lowercase();
    match value {
        None | Some(Value::NULL) => CellValue::Null,
        Some(Value::Int(number)) => {
            // `tinyint(1)` también guarda 5 o -3: solo 0 y 1 son un booleano.
            match (column_type.starts_with("tinyint(1)"), *number) {
                (true, 0 | 1) => CellValue::Bool(*number == 1),
                _ => CellValue::Int(*number),
            }
        }
        Some(Value::UInt(number)) => unsigned_cell(*number),
        Some(Value::Float(number)) => CellValue::Float(f64::from(*number)),
        Some(Value::Double(number)) => CellValue::Float(*number),
        Some(Value::Bytes(bytes)) if column.is_type(&["bit"]) => {
            unsigned_cell(bits_to_number(bytes))
        }
        // Un binario es hexadecimal aunque sus bytes formen texto: el editor espera lo mismo.
        Some(Value::Bytes(bytes)) if column.is_binary() => CellValue::Bytes(to_hex(bytes)),
        Some(Value::Bytes(bytes)) => match String::from_utf8(bytes.clone()) {
            Ok(text) => classify_text(text, &upper, &column_type),
            Err(_) => CellValue::Bytes(to_hex(bytes)),
        },
        Some(Value::Date(year, month, day, hour, minute, second, micros)) => {
            if column.is_type(&["date"]) {
                CellValue::Date(format!("{year:04}-{month:02}-{day:02}"))
            } else {
                CellValue::Timestamp(format!(
                    "{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}.{micros:06}"
                ))
            }
        }
        Some(Value::Time(negative, days, hours, minutes, seconds, micros)) => {
            let total_hours = u32::from(*hours) + days * 24;
            let sign = if *negative { "-" } else { "" };
            CellValue::Time(format!(
                "{sign}{total_hours:02}:{minutes:02}:{seconds:02}.{micros:06}"
            ))
        }
    }
}

fn classify_text(text: String, data_type: &str, column_type: &str) -> CellValue {
    if data_type == "JSON" {
        CellValue::Json(text)
    } else if column_type.starts_with("decimal")
        || column_type.starts_with("numeric")
        || column_type.starts_with("dec")
        || column_type.starts_with("fixed")
    {
        CellValue::Decimal(text)
    } else if column_type.starts_with("datetime") || column_type.starts_with("timestamp") {
        CellValue::Timestamp(text)
    } else if column_type.starts_with("date") {
        CellValue::Date(text)
    } else if column_type.starts_with("time") {
        CellValue::Time(text)
    } else {
        CellValue::Text(text)
    }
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

fn mysql_data_error(error: mysql_async::Error, ctx: &Ctx) -> DomainError {
    if ctx.is_cancelled() {
        return cancelled();
    }
    if let mysql_async::Error::Server(server) = &error {
        let mapped = match server.code {
            1146 => Some((
                "data.unknown-table",
                "No existe la tabla o vista solicitada",
            )),
            1054 => Some(("data.invalid-column", "La columna no existe en la tabla")),
            1062 | 1452 => Some((
                "mysql.constraint-violation",
                "El cambio viola una restricción de la tabla",
            )),
            _ => None,
        };
        if let Some((code, message)) = mapped {
            return DomainError::new(code, message).with_detail("cause", error.to_string());
        }
    }

    if matches!(error, mysql_async::Error::Server(_)) {
        return DomainError::new(
            "data.execution-failed",
            "No se pudo ejecutar la operación de datos MySQL",
        )
        .with_detail("cause", error.to_string());
    }
    mysql_error(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_core::data::CellEdit;

    #[test]
    fn f_08_4_issue_67_original_values_use_the_null_safe_operator() {
        let edit = |column: &str, value: CellValue| CellEdit::new(column, value).expect("celda");
        let patch = RowPatch::new(
            vec![edit("id", CellValue::Int(1))],
            vec![edit("name", CellValue::Text("Ana".to_owned()))],
        )
        .expect("fila")
        .with_expected(vec![
            edit("name", CellValue::Text("Eva".to_owned())),
            edit("meta", CellValue::Json("{\"a\": 1}".to_owned())),
        ])
        .expect("originales");

        let column = |name: &str, data_type: &str| ColumnShape {
            name: name.to_owned(),
            data_type: data_type.to_owned(),
            column_type: data_type.to_owned(),
            nullable: true,
        };
        let shape = TableShape {
            columns: vec![
                column("id", "int"),
                column("name", "varchar"),
                column("meta", "json"),
            ],
            primary_key: vec!["id".to_owned()],
        };
        let (sql, values) = patch_sql("shop", "customers", &patch, &shape).expect("sql");

        assert_eq!(
            sql,
            "UPDATE `shop`.`customers` SET `name` = ? WHERE `id` = ? AND `name` <=> ? \
             AND CAST(`meta` AS CHAR) <=> ?"
        );
        assert_eq!(values.len(), 4);
    }
}
