// SPDX-License-Identifier: GPL-3.0-or-later

//! Ejecución y streaming para PostgreSQL (F-07.1, F-07.2).
//!
//! Usa el protocolo simple (`simple_query_raw`) para no depender de tipos binarios: las celdas
//! llegan como texto y se clasifican con una heurística conservadora. La cancelación real se pide
//! con el `CancelToken` del cliente, reutilizando la misma verificación TLS del catálogo.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use arka_db_core::connections::{ConnectionProfile, ConnectionSecrets};
use arka_db_core::query::{
    CellValue, ColumnMeta, QueryExecutor, QueryOptions, QueryOutcome, QueryPhase, SqlStatement,
};
use arka_db_core::shared::{AppResult, Ctx, DomainError};
use futures_util::TryStreamExt;
use tokio_postgres::{Client, SimpleQueryMessage};

use super::catalog::{connect, pg_error, tls_connector};
use crate::session_cache::{connect_detail, session_key, SessionCache};

const BATCH_SIZE: usize = 256;
const CANCEL_POLL: Duration = Duration::from_millis(50);
const CANCEL_TIMEOUT: Duration = Duration::from_secs(5);

/// Sesión PostgreSQL cacheada.
///
/// `Client` admite varias consultas concurrentes, pero `CancelToken` cancela la consulta en
/// curso de la conexión: compartir el cliente sin un gate podría cancelar la consulta equivocada.
/// El gate serializa el uso de la sesión; los clientes de perfiles distintos siguen en paralelo.
struct PostgresSession {
    client: Client,
    gate: tokio::sync::Mutex<()>,
}

pub struct PostgresQueryExecutor {
    // `tokio_postgres::Client` no implementa `Clone`: se comparte la sesión con `Arc` para
    // clonarla dentro del lock de la caché y soltarlo antes de esperar el gate.
    sessions: SessionCache<Arc<PostgresSession>>,
}

impl PostgresQueryExecutor {
    pub fn new() -> Self {
        Self {
            sessions: SessionCache::new(),
        }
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
        let mut timeline = crate::PhaseTimeline::new(ctx);

        let key = session_key(profile);
        timeline.start(QueryPhase::Connect)?;
        let connect_started = Instant::now();
        let (session, reused) = match key.as_deref().and_then(|key| self.sessions.get(key)) {
            Some(session) => (session, true),
            None => match connect(profile, secrets).await {
                Ok(client) => {
                    let session = Arc::new(PostgresSession {
                        client,
                        gate: tokio::sync::Mutex::new(()),
                    });
                    if let Some(key) = &key {
                        self.sessions.insert(key.clone(), Arc::clone(&session));
                    }
                    (session, false)
                }
                Err(error) => {
                    let _ = timeline.failed(
                        QueryPhase::Connect,
                        connect_started,
                        Some(error.message().to_owned()),
                    );
                    let _ = timeline.skip_remaining(
                        &[
                            QueryPhase::Prepare,
                            QueryPhase::Send,
                            QueryPhase::Execute,
                            QueryPhase::FirstRow,
                            QueryPhase::Stream,
                            QueryPhase::Finish,
                        ],
                        "la conexión falló",
                    );
                    return Err(error);
                }
            },
        };
        timeline.done(
            QueryPhase::Connect,
            connect_started,
            Some(connect_detail(profile.engine(), reused)),
        )?;
        timeline.skipped(QueryPhase::Prepare, "sin preparación (protocolo simple)")?;

        // Serializa el uso del cliente: el `CancelToken` pertenece a la conexión, no a una
        // consulta concreta. El guard se libera al terminar `execute`.
        let _gate = session.gate.lock().await;

        let cancel_token = session.client.cancel_token();
        let connector = match tls_connector(profile) {
            Ok(connector) => connector,
            Err(error) => {
                let _ = timeline.skip_remaining(
                    &[
                        QueryPhase::Send,
                        QueryPhase::Execute,
                        QueryPhase::FirstRow,
                        QueryPhase::Stream,
                        QueryPhase::Finish,
                    ],
                    "no se pudo configurar TLS",
                );
                return Err(error);
            }
        };
        let stop = Arc::new(AtomicBool::new(false));
        let cancel_now = Arc::new(AtomicBool::new(false));
        let deadline = Arc::new(crate::StatementDeadline::start(&options));
        let cancel_task = spawn_cancel_watcher(
            cancel_token,
            connector,
            ctx.clone(),
            Arc::clone(&stop),
            Arc::clone(&cancel_now),
            Arc::clone(&deadline),
        );

        let outcome = run_query(
            &session.client,
            statement,
            options,
            ctx,
            &cancel_now,
            &mut timeline,
        )
        .await;

        stop.store(true, Ordering::SeqCst);
        let _ = cancel_task.await;
        // Si el vigilante llegó a disparar, la sentencia superó el tiempo máximo aunque el driver
        // devuelva algo (MySQL responde `SLEEP` interrumpido con una fila): es un timeout.
        let outcome = if deadline.fired() {
            Err(options.timeout_error())
        } else {
            outcome
        };

        if let (Some(key), Err(error)) = (&key, &outcome) {
            if is_connection_failure(error) {
                self.sessions.remove(key);
            }
        }

        timeline.start(QueryPhase::Finish)?;
        let finish_started = Instant::now();
        match outcome {
            Ok(outcome) => {
                timeline.done(QueryPhase::Finish, finish_started, None)?;
                Ok(outcome.with_phases(timeline.take_phases()))
            }
            Err(error) => {
                let _ = timeline.done(QueryPhase::Finish, finish_started, None);
                Err(error)
            }
        }
    }
}

/// Una conexión cacheada puede morir entre consultas; la siguiente debe reconectar.
fn is_connection_failure(error: &DomainError) -> bool {
    matches!(error.code(), "pg.connection_failed" | "pg.auth_failed")
}

fn spawn_cancel_watcher(
    token: tokio_postgres::CancelToken,
    connector: postgres_native_tls::MakeTlsConnector,
    ctx: Ctx,
    stop: Arc<AtomicBool>,
    cancel_now: Arc<AtomicBool>,
    deadline: Arc<crate::StatementDeadline>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            if cancel_now.load(Ordering::SeqCst) || ctx.is_cancelled() || deadline.expired() {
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
    timeline: &mut crate::PhaseTimeline<'_>,
) -> AppResult<QueryOutcome> {
    timeline.start(QueryPhase::Send)?;
    let send_started = Instant::now();
    let stream = match client.simple_query_raw(statement.text()).await {
        Ok(stream) => stream,
        Err(error) => {
            let _ = timeline.failed(QueryPhase::Send, send_started, Some(error.to_string()));
            let _ = timeline.skip_remaining(
                &[
                    QueryPhase::Execute,
                    QueryPhase::FirstRow,
                    QueryPhase::Stream,
                ],
                "el envío falló",
            );
            return Err(pg_query_error(error));
        }
    };
    timeline.done(
        QueryPhase::Send,
        send_started,
        Some(statement.kind().as_str().to_owned()),
    )?;
    let mut stream = Box::pin(stream);

    let mut columns: Vec<ColumnMeta> = Vec::new();
    let mut rows_count: u64 = 0;
    let mut affected_rows: Option<u64> = None;
    let mut batches: u32 = 0;
    let mut buffer: Vec<Vec<CellValue>> = Vec::with_capacity(BATCH_SIZE);
    let mut cancelled = false;
    let mut failure: Option<DomainError> = None;
    let max_rows = u64::from(options.max_rows);

    let mut execute_done = false;
    let mut first_row_done = false;
    let mut current = QueryPhase::Execute;
    let execute_started = Instant::now();
    let mut current_started = execute_started;
    let mut first_row_started: Option<Instant> = None;
    timeline.start(QueryPhase::Execute)?;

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
                } else {
                    failure = Some(pg_query_error(error));
                }
                break;
            }
        };

        if !execute_done {
            timeline.done(
                QueryPhase::Execute,
                execute_started,
                Some("primer mensaje del servidor".to_owned()),
            )?;
            execute_done = true;
            let started = Instant::now();
            first_row_started = Some(started);
            current = QueryPhase::FirstRow;
            current_started = started;
            timeline.start(QueryPhase::FirstRow)?;
        }

        match message {
            SimpleQueryMessage::RowDescription(description) => {
                columns = description
                    .iter()
                    .map(|column| ColumnMeta::new(column.name(), "text", true))
                    .collect::<AppResult<Vec<_>>>()?;
                crate::emit_started(ctx, &columns, statement.kind())?;
            }
            SimpleQueryMessage::Row(row) => {
                if !first_row_done {
                    let started = first_row_started.unwrap_or(execute_started);
                    timeline.done(QueryPhase::FirstRow, started, None)?;
                    first_row_done = true;
                    current = QueryPhase::Stream;
                    current_started = Instant::now();
                    timeline.start(QueryPhase::Stream)?;
                }
                let mut values = Vec::with_capacity(row.len());
                for index in 0..row.len() {
                    values.push(cell_from_text(row.get(index)));
                }
                buffer.push(values);
                rows_count = rows_count.saturating_add(1);

                if buffer.len() >= BATCH_SIZE {
                    crate::emit_row_batch(ctx, batches, &mut buffer)?;
                    batches = batches.saturating_add(1);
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
        match current {
            QueryPhase::Execute => {
                let _ = timeline.skipped(QueryPhase::FirstRow, "consulta cancelada");
                let _ = timeline.skipped(QueryPhase::Stream, "consulta cancelada");
            }
            QueryPhase::FirstRow => {
                let _ = timeline.skipped(QueryPhase::Stream, "consulta cancelada");
            }
            _ => {}
        }
    } else if let Some(error) = &failure {
        let _ = timeline.failed(current, current_started, Some(error.message().to_owned()));
        match current {
            QueryPhase::Execute => {
                let _ = timeline.skipped(QueryPhase::FirstRow, "la ejecución falló");
                let _ = timeline.skipped(QueryPhase::Stream, "la ejecución falló");
            }
            QueryPhase::FirstRow => {
                let _ = timeline.skipped(QueryPhase::Stream, "la ejecución falló");
            }
            _ => {}
        }
    } else if !execute_done {
        timeline.done(
            QueryPhase::Execute,
            execute_started,
            Some("sin mensajes".to_owned()),
        )?;
        timeline.skipped(QueryPhase::FirstRow, "la sentencia no devolvió filas")?;
        timeline.skipped(QueryPhase::Stream, "la sentencia no devolvió filas")?;
    } else if !first_row_done {
        timeline.skipped(QueryPhase::FirstRow, "la sentencia no devolvió filas")?;
        timeline.skipped(QueryPhase::Stream, "la sentencia no devolvió filas")?;
    } else {
        timeline.done(
            QueryPhase::Stream,
            current_started,
            Some(format!("{batches} lotes · {rows_count} filas")),
        )?;
    }

    match failure {
        Some(error) => Err(error),
        None => Ok(QueryOutcome::new(
            columns,
            rows_count,
            affected_rows,
            0,
            cancelled,
            statement.kind(),
        )),
    }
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
