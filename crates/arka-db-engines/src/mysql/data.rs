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
    CellEdit, DataApplyRequest, DataApplyResult, DataPage, DataReader, DataWriter, PageRequest,
    RowPatch,
};
use arka_db_core::query::{CellValue, ColumnMeta};
use arka_db_core::shared::{AppResult, Ctx, DomainError};
use mysql_async::prelude::Queryable;
use mysql_async::{Conn, Pool, Row, TxOpts, Value};

use super::catalog::{connect_cancellable, connect_for_data_writes, mysql_error};
use crate::data_sql::{ensure_row_matched, guard_write, preview, qualified_name, DataDialect};

const CANCEL_POLL: Duration = Duration::from_millis(50);
const CANCEL_TIMEOUT: Duration = Duration::from_secs(5);
const COUNT_TIMEOUT: Duration = Duration::from_secs(5);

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
        .exec(
            &select,
            (i64::from(request.limit()), i64::from(request.offset())),
        )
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

    let total = count_rows(connection, schema, request.table(), ctx).await;
    if ctx.is_cancelled() {
        return Err(cancelled());
    }
    let next_offset = next_offset(request.offset(), request.limit(), data.len(), total);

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
        let (sql, params) = patch_sql(schema, request.table(), patch)?;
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
            "SELECT COLUMN_NAME, DATA_TYPE, COLUMN_TYPE, IS_NULLABLE, COLUMN_KEY \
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
    let mut primary_key = Vec::new();
    for (name, data_type, column_type, nullable, key) in rows {
        if key == "PRI" {
            primary_key.push(name.clone());
        }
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

type ColumnRow = (String, String, String, String, String);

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

    let order = match request.order_by() {
        Some(column) => {
            if !shape.has_column(column) {
                return Err(unknown_column(column));
            }
            format!(
                " ORDER BY {} {}",
                dialect.quote(column)?,
                if request.descending() { "DESC" } else { "ASC" }
            )
        }
        None => String::new(),
    };

    Ok(format!(
        "SELECT {columns} FROM {target}{order} LIMIT ? OFFSET ?"
    ))
}

async fn count_rows(connection: &mut Conn, schema: &str, table: &str, ctx: &Ctx) -> Option<u64> {
    if ctx.is_cancelled() {
        return None;
    }
    let target = qualified_name(DataDialect::MySql, schema, table).ok()?;
    let count = format!("SELECT COUNT(*) FROM {target}");
    match tokio::time::timeout(COUNT_TIMEOUT, connection.query_first::<u64, _>(count)).await {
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

fn patch_sql(schema: &str, table: &str, patch: &RowPatch) -> AppResult<(String, Vec<Value>)> {
    let dialect = DataDialect::MySql;
    let target = qualified_name(dialect, schema, table)?;
    let mut values = Vec::with_capacity(patch.primary_key().len() + patch.changes().len());

    if patch.is_delete() {
        let mut conditions = Vec::with_capacity(patch.primary_key().len());
        for edit in patch.primary_key() {
            conditions.push(format!("{} = ?", dialect.quote(edit.column())?));
            values.push(mysql_value(edit.value())?);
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
        values.push(mysql_value(edit.value())?);
    }
    let mut conditions = Vec::with_capacity(patch.primary_key().len());
    for edit in patch.primary_key() {
        conditions.push(format!("{} = ?", dialect.quote(edit.column())?));
        values.push(mysql_value(edit.value())?);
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

/// Valores originales en el `WHERE` (concurrencia optimista, #67). `<=>` es la igualdad
/// NULL-safe; un JSON se compara por su texto normalizado, que es el que se leyó.
fn push_expected(
    patch: &RowPatch,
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
        conditions.push(dialect.null_safe_equals(&column, "?"));
        values.push(mysql_value(edit.value())?);
    }
    Ok(())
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
    Some((negative, 0, hours.parse().ok()?, minutes, seconds, micros))
}

fn cell_from_mysql(value: Option<&Value>, column: &ColumnShape) -> CellValue {
    let upper = column.data_type.to_ascii_uppercase();
    let column_type = column.column_type.to_ascii_lowercase();
    match value {
        None | Some(Value::NULL) => CellValue::Null,
        Some(Value::Int(number)) => {
            if column_type.starts_with("tinyint(1)") || upper == "BOOLEAN" {
                CellValue::Bool(*number != 0)
            } else {
                CellValue::Int(*number)
            }
        }
        Some(Value::UInt(number)) => match i64::try_from(*number) {
            Ok(number) => CellValue::Int(number),
            Err(_) => CellValue::Decimal(number.to_string()),
        },
        Some(Value::Float(number)) => CellValue::Float(f64::from(*number)),
        Some(Value::Double(number)) => CellValue::Float(*number),
        Some(Value::Bytes(bytes)) => match String::from_utf8(bytes.clone()) {
            Ok(text) => classify_text(text, &upper, &column_type),
            Err(_) => CellValue::Bytes(to_hex(bytes)),
        },
        Some(Value::Date(year, month, day, hour, minute, second, micros)) => {
            if *hour == 0 && *minute == 0 && *second == 0 && *micros == 0 {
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

fn next_offset(offset: u32, limit: u32, rows: usize, total: Option<u64>) -> Option<u32> {
    if rows < limit as usize {
        return None;
    }
    let next = offset.saturating_add(limit);
    match total {
        Some(total) if u64::from(next) >= total => None,
        _ => Some(next),
    }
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

    let mapped = mysql_error(error);
    if matches!(
        mapped.code(),
        "mysql.auth-failed" | "mysql.connection-failed"
    ) {
        return mapped;
    }
    DomainError::new(
        "data.execution-failed",
        "No se pudo ejecutar la operación de datos MySQL",
    )
    .with_detail("cause", mapped.message().to_owned())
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

        let (sql, values) = patch_sql("shop", "customers", &patch).expect("sql");

        assert_eq!(
            sql,
            "UPDATE `shop`.`customers` SET `name` = ? WHERE `id` = ? AND `name` <=> ? \
             AND CAST(`meta` AS CHAR) <=> ?"
        );
        assert_eq!(values.len(), 4);
    }
}
