// SPDX-License-Identifier: GPL-3.0-or-later

//! Ejecución y streaming para PostgreSQL (F-07.1, F-07.2).
//!
//! Usa el protocolo simple (`simple_query_raw`) para no depender de tipos binarios: las celdas
//! llegan como texto y se clasifican con una heurística conservadora. La cancelación real se pide
//! con el `CancelToken` del cliente, reutilizando la misma verificación TLS del catálogo.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use arka_db_core::connections::{ConnectionProfile, ConnectionSecrets};
use arka_db_core::query::{
    CellValue, ColumnMeta, QueryExecutor, QueryOptions, QueryOutcome, SqlStatement,
};
use arka_db_core::shared::{AppResult, Ctx, DomainError};
use futures_util::TryStreamExt;
use tokio_postgres::{Client, SimpleQueryMessage};

use super::catalog::{connect, pg_error, tls_connector};

const BATCH_SIZE: usize = 256;
const CANCEL_POLL: Duration = Duration::from_millis(50);
const CANCEL_TIMEOUT: Duration = Duration::from_secs(5);

pub struct PostgresQueryExecutor;

impl PostgresQueryExecutor {
    pub fn new() -> Self {
        Self
    }
}

impl Default for PostgresQueryExecutor {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl QueryExecutor for PostgresQueryExecutor {
    async fn execute(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        statement: &SqlStatement,
        options: QueryOptions,
        ctx: &Ctx,
    ) -> AppResult<QueryOutcome> {
        crate::ensure_writable(profile, statement)?;

        let client = connect(profile, secrets).await?;
        let cancel_token = client.cancel_token();
        let connector = tls_connector(profile)?;
        let stop = Arc::new(AtomicBool::new(false));
        let cancel_now = Arc::new(AtomicBool::new(false));
        let cancel_task = spawn_cancel_watcher(
            cancel_token,
            connector,
            ctx.clone(),
            Arc::clone(&stop),
            Arc::clone(&cancel_now),
        );

        let outcome = run_query(&client, statement, options, ctx, &cancel_now).await;

        stop.store(true, Ordering::SeqCst);
        let _ = cancel_task.await;

        outcome
    }
}

fn spawn_cancel_watcher(
    token: tokio_postgres::CancelToken,
    connector: postgres_native_tls::MakeTlsConnector,
    ctx: Ctx,
    stop: Arc<AtomicBool>,
    cancel_now: Arc<AtomicBool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            if cancel_now.load(Ordering::SeqCst) || ctx.is_cancelled() {
                let _ = tokio::time::timeout(CANCEL_TIMEOUT, token.cancel_query(connector)).await;
                break;
            }
            if stop.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(CANCEL_POLL).await;
        }
    })
}

async fn run_query(
    client: &Client,
    statement: &SqlStatement,
    options: QueryOptions,
    ctx: &Ctx,
    cancel_now: &AtomicBool,
) -> AppResult<QueryOutcome> {
    let stream = client
        .simple_query_raw(statement.text())
        .await
        .map_err(pg_query_error)?;
    let mut stream = Box::pin(stream);

    let mut columns: Vec<ColumnMeta> = Vec::new();
    let mut rows_count: u64 = 0;
    let mut affected_rows: Option<u64> = None;
    let mut batch_index: u32 = 0;
    let mut buffer: Vec<Vec<CellValue>> = Vec::with_capacity(BATCH_SIZE);
    let mut cancelled = false;
    let max_rows = u64::from(options.max_rows);

    loop {
        if ctx.is_cancelled() {
            cancelled = true;
            break;
        }

        let message = match stream.try_next().await {
            Ok(Some(message)) => message,
            Ok(None) => break,
            Err(error) => {
                if ctx.is_cancelled() {
                    cancelled = true;
                    break;
                }
                return Err(pg_query_error(error));
            }
        };

        match message {
            SimpleQueryMessage::RowDescription(description) => {
                columns = description
                    .iter()
                    .map(|column| ColumnMeta::new(column.name(), "text", true))
                    .collect::<AppResult<Vec<_>>>()?;
                crate::emit_started(ctx, &columns, statement.kind())?;
            }
            SimpleQueryMessage::Row(row) => {
                let mut values = Vec::with_capacity(row.len());
                for index in 0..row.len() {
                    values.push(cell_from_text(row.get(index)));
                }
                buffer.push(values);
                rows_count = rows_count.saturating_add(1);

                if buffer.len() >= BATCH_SIZE {
                    crate::emit_row_batch(ctx, batch_index, &mut buffer)?;
                    batch_index = batch_index.saturating_add(1);
                }
                if rows_count >= max_rows {
                    // Deja de consumir y pide al servidor que cancele lo restante.
                    cancel_now.store(true, Ordering::SeqCst);
                    break;
                }
            }
            SimpleQueryMessage::CommandComplete(rows) => {
                affected_rows = Some(rows);
            }
            _ => {}
        }
    }

    if !buffer.is_empty() {
        crate::emit_row_batch(ctx, batch_index, &mut buffer)?;
    }

    if ctx.is_cancelled() {
        cancelled = true;
    }

    Ok(QueryOutcome::new(
        columns,
        rows_count,
        affected_rows,
        0,
        cancelled,
        statement.kind(),
    ))
}

fn cell_from_text(value: Option<&str>) -> CellValue {
    let Some(value) = value else {
        return CellValue::Null;
    };
    match value {
        "t" => CellValue::Bool(true),
        "f" => CellValue::Bool(false),
        _ => {
            if let Ok(number) = value.parse::<i64>() {
                CellValue::Int(number)
            } else if looks_decimal(value) {
                CellValue::Decimal(value.to_owned())
            } else {
                CellValue::Text(value.to_owned())
            }
        }
    }
}

fn looks_decimal(value: &str) -> bool {
    if !value.contains(['.', 'e', 'E']) {
        return false;
    }
    value.parse::<f64>().is_ok()
}

fn pg_query_error(error: tokio_postgres::Error) -> DomainError {
    let mapped = pg_error(error);
    if mapped.code() != "pg.query_failed" {
        return mapped;
    }
    let mut result = DomainError::new("pg.query-failed", mapped.message());
    for (key, value) in mapped.details() {
        result = result.with_detail(key.clone(), value.clone());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_07_1_text_cells_are_classified_without_losing_precision() {
        assert_eq!(cell_from_text(None), CellValue::Null);
        assert_eq!(cell_from_text(Some("t")), CellValue::Bool(true));
        assert_eq!(cell_from_text(Some("f")), CellValue::Bool(false));
        assert_eq!(cell_from_text(Some("-42")), CellValue::Int(-42));
        assert_eq!(
            cell_from_text(Some("1234567890.123456789")),
            CellValue::Decimal("1234567890.123456789".to_owned())
        );
        assert_eq!(
            cell_from_text(Some("hola")),
            CellValue::Text("hola".to_owned())
        );
    }
}
