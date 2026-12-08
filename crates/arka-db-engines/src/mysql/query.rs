// SPDX-License-Identifier: GPL-3.0-or-later

//! Ejecución y streaming para MySQL/MariaDB (F-07.1, F-07.2).
//!
//! Consume `query_iter` por lotes y comprueba la cancelación entre llamadas a `next`. La
//! cancelación real se intenta con `KILL QUERY <id>` en una conexión auxiliar del mismo pool; si
//! el servidor no la admite, la consulta se abandona al cerrar el pool.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use arka_db_core::connections::{ConnectionProfile, ConnectionSecrets};
use arka_db_core::query::{
    CellValue, ColumnMeta, QueryExecutor, QueryOptions, QueryOutcome, SqlStatement,
};
use arka_db_core::shared::{AppResult, Ctx, DomainError};
use mysql_async::{prelude::Queryable, Pool, Value};

use super::catalog::{connect, mysql_error};

const BATCH_SIZE: usize = 256;
const CANCEL_POLL: Duration = Duration::from_millis(50);
const CANCEL_TIMEOUT: Duration = Duration::from_secs(5);

pub struct MySqlQueryExecutor;

impl MySqlQueryExecutor {
    pub fn new() -> Self {
        Self
    }
}

impl Default for MySqlQueryExecutor {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl QueryExecutor for MySqlQueryExecutor {
    async fn execute(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        statement: &SqlStatement,
        options: QueryOptions,
        ctx: &Ctx,
    ) -> AppResult<QueryOutcome> {
        crate::ensure_writable(profile, statement)?;

        let target = profile.location().server_target().ok_or_else(|| {
            DomainError::new(
                "mysql.invalid-location",
                "La conexión MySQL/MariaDB no tiene destino de red",
            )
        })?;
        let (pool, mut connection) = connect(target, profile.tls(), secrets).await?;

        let connection_id = connection.id();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel_task =
            spawn_cancel_watcher(pool.clone(), connection_id, ctx.clone(), Arc::clone(&stop));

        let outcome = run_query(&mut connection, statement, options, ctx).await;

        stop.store(true, Ordering::SeqCst);
        let _ = cancel_task.await;

        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(error) => {
                drop(connection);
                let _ = pool.disconnect().await;
                return Err(error);
            }
        };

        drop(connection);
        let _ = pool.disconnect().await;
        Ok(outcome)
    }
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
                    // `KILL QUERY` no admite marcadores; el id es un entero del propio driver.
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

async fn run_query(
    connection: &mut mysql_async::Conn,
    statement: &SqlStatement,
    options: QueryOptions,
    ctx: &Ctx,
) -> AppResult<QueryOutcome> {
    let mut result = connection
        .query_iter(statement.text())
        .await
        .map_err(mysql_query_error)?;

    let has_columns = result.columns().is_some_and(|columns| !columns.is_empty());
    let columns: Vec<ColumnMeta> = result
        .columns()
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|column| {
            ColumnMeta::new(
                column.name_str().into_owned(),
                format!("{:?}", column.column_type()),
                true,
            )
        })
        .collect::<AppResult<Vec<_>>>()?;

    if has_columns {
        crate::emit_started(ctx, &columns, statement.kind())?;
    }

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

        match result.next().await {
            Ok(Some(row)) => {
                let mut values = Vec::with_capacity(row.len());
                for index in 0..row.len() {
                    values.push(cell(row.as_ref(index)));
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
                return Err(mysql_query_error(error));
            }
        }
    }

    if !buffer.is_empty() {
        crate::emit_row_batch(ctx, batch_index, &mut buffer)?;
    }

    if ctx.is_cancelled() {
        cancelled = true;
    }

    let affected_rows = if has_columns || cancelled {
        None
    } else {
        Some(result.affected_rows())
    };

    Ok(QueryOutcome::new(
        columns,
        rows_count,
        affected_rows,
        0,
        cancelled,
        statement.kind(),
    ))
}

fn cell(value: Option<&Value>) -> CellValue {
    match value {
        None | Some(Value::NULL) => CellValue::Null,
        Some(Value::Int(number)) => CellValue::Int(*number),
        Some(Value::UInt(number)) => match i64::try_from(*number) {
            Ok(number) => CellValue::Int(number),
            Err(_) => CellValue::Decimal(number.to_string()),
        },
        Some(Value::Float(number)) => CellValue::Float(f64::from(*number)),
        Some(Value::Double(number)) => CellValue::Float(*number),
        Some(Value::Bytes(bytes)) => match String::from_utf8(bytes.clone()) {
            Ok(text) => CellValue::Text(text),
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

fn to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;

    let mut output = String::with_capacity(2 + bytes.len() * 2);
    output.push_str("0x");
    for byte in bytes {
        let _ = write!(output, "{byte:02x}");
    }
    output
}

fn mysql_query_error(error: mysql_async::Error) -> DomainError {
    if let mysql_async::Error::Server(server) = &error {
        let stable = match server.code {
            1051 | 1146 => Some((
                "mysql.unknown_table",
                "No existe la tabla o vista solicitada",
            )),
            1064 => Some((
                "mysql.syntax-error",
                "La sentencia tiene un error de sintaxis",
            )),
            _ => None,
        };
        if let Some((code, message)) = stable {
            return DomainError::new(code, message).with_detail("cause", error.to_string());
        }
    }

    let mapped = mysql_error(error);
    if mapped.code() != "mysql.connection-failed" {
        return mapped;
    }
    let mut result = DomainError::new("mysql.query-failed", mapped.message());
    for (key, value) in mapped.details() {
        result = result.with_detail(key.clone(), value.clone());
    }
    result
}
