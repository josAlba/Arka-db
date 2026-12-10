// SPDX-License-Identifier: GPL-3.0-or-later

//! Ejecución y streaming para MySQL/MariaDB (F-07.1, F-07.2).
//!
//! Consume `query_iter` por lotes y comprueba la cancelación entre llamadas a `next`. La
//! cancelación real se intenta con `KILL QUERY <id>` en una conexión auxiliar del mismo pool; si
//! el servidor no la admite, la consulta se abandona al cerrar el pool.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use arka_db_core::connections::{ConnectionProfile, ConnectionSecrets};
use arka_db_core::query::{
    CellValue, ColumnMeta, QueryExecutor, QueryOptions, QueryOutcome, QueryPhase, SqlStatement,
};
use arka_db_core::shared::{AppResult, Ctx, DomainError};
use mysql_async::{prelude::Queryable, Pool, Value};

use super::catalog::{connect_cancellable, mysql_error};
use crate::connect_guard::{bounded_connect, CONNECT_TIMEOUT};
use crate::session_cache::{connect_detail, session_key, SessionCache};

const BATCH_SIZE: usize = 256;
const CANCEL_POLL: Duration = Duration::from_millis(50);
const CANCEL_TIMEOUT: Duration = Duration::from_secs(5);

pub struct MySqlQueryExecutor {
    // El pool cacheado se reutiliza entre consultas; solo se desconecta si no hay clave (SSH).
    sessions: SessionCache<Pool>,
}

impl MySqlQueryExecutor {
    pub fn new() -> Self {
        Self {
            sessions: SessionCache::new(),
        }
    }
}

impl Default for MySqlQueryExecutor {
    fn default() -> Self {
        Self::new()
    }
}

impl arka_db_core::query::application::SessionInvalidator for MySqlQueryExecutor {
    fn invalidate(&self, connection: &arka_db_core::connections::ConnectionId) {
        self.sessions.remove_connection(connection.as_str());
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
        let mut timeline = crate::PhaseTimeline::new(ctx);

        timeline.start(QueryPhase::Connect)?;
        let connect_started = Instant::now();
        let target = match profile.location().server_target() {
            Some(target) => target,
            None => {
                let error = DomainError::new(
                    "mysql.invalid-location",
                    "La conexión MySQL/MariaDB no tiene destino de red",
                );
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
        };
        let key = session_key(profile);
        let (pool, mut connection, reused) =
            match key.as_deref().and_then(|key| self.sessions.get(key)) {
                Some(pool) => match bounded_connect(
                    "mysql",
                    async { pool.get_conn().await.map_err(mysql_error) },
                    ctx,
                    CONNECT_TIMEOUT,
                )
                .await
                {
                    Ok(connection) => (pool, connection, true),
                    Err(error) => {
                        if let Some(key) = &key {
                            self.sessions.remove(key);
                        }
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
                None => match connect_cancellable(
                    target,
                    profile.tls(),
                    secrets,
                    profile.read_only().is_locked(),
                    ctx,
                )
                .await
                {
                    Ok((pool, connection)) => {
                        if let Some(key) = &key {
                            self.sessions.insert(key.clone(), pool.clone());
                        }
                        (pool, connection, false)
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
        timeline.skipped(QueryPhase::Prepare, "sin preparación (text protocol)")?;

        let connection_id = connection.id();
        let stop = Arc::new(AtomicBool::new(false));
        let deadline = Arc::new(crate::StatementDeadline::start(&options));
        let cancel_task = spawn_cancel_watcher(
            pool.clone(),
            connection_id,
            ctx.clone(),
            Arc::clone(&stop),
            Arc::clone(&deadline),
        );

        let outcome = run_query(&mut connection, statement, options, ctx, &mut timeline).await;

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
        drop(connection);
        if key.is_none() {
            // Sin caché (túnel SSH) el pool es efímero: se cierra al terminar.
            let _ = pool.disconnect().await;
        }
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

/// `mysql_query_error` pliega los fallos de driver/conexión en `mysql.query-failed`; cualquiera
/// de esos códigos invalida el pool para que la siguiente consulta reconecte.
fn is_connection_failure(error: &DomainError) -> bool {
    matches!(
        error.code(),
        "mysql.connection-failed" | "mysql.auth-failed" | "mysql.query-failed"
    )
}

fn spawn_cancel_watcher(
    pool: Pool,
    connection_id: u32,
    ctx: Ctx,
    stop: Arc<AtomicBool>,
    deadline: Arc<crate::StatementDeadline>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            if ctx.is_cancelled() || deadline.expired() {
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
    timeline: &mut crate::PhaseTimeline<'_>,
) -> AppResult<QueryOutcome> {
    timeline.start(QueryPhase::Send)?;
    let send_started = Instant::now();
    let mut result = match connection.query_iter(statement.text()).await {
        Ok(result) => result,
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
            return Err(mysql_query_error(error));
        }
    };
    timeline.done(
        QueryPhase::Send,
        send_started,
        Some("protocolo de texto".to_owned()),
    )?;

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
    let mut batches: u32 = 0;
    let mut buffer: Vec<Vec<CellValue>> = Vec::with_capacity(BATCH_SIZE);
    let mut cancelled = false;
    let mut failure: Option<DomainError> = None;
    let mut no_rows = false;

    let mut current = QueryPhase::Execute;
    let execute_started = Instant::now();
    let mut current_started = execute_started;
    timeline.start(QueryPhase::Execute)?;

    if ctx.is_cancelled() {
        cancelled = true;
    } else {
        match result.next().await {
            Ok(Some(row)) => {
                timeline.done(
                    QueryPhase::Execute,
                    execute_started,
                    Some("primera fila disponible".to_owned()),
                )?;
                timeline.start(QueryPhase::FirstRow)?;
                let first_started = Instant::now();
                push_cells(&mut buffer, &row);
                rows_count = 1;
                if buffer.len() >= BATCH_SIZE {
                    crate::emit_row_batch(ctx, batches, &mut buffer)?;
                    batches = batches.saturating_add(1);
                }
                timeline.done(QueryPhase::FirstRow, first_started, None)?;
                timeline.start(QueryPhase::Stream)?;
                current = QueryPhase::Stream;
                current_started = Instant::now();
            }
            Ok(None) => {
                timeline.done(
                    QueryPhase::Execute,
                    execute_started,
                    Some("sin filas".to_owned()),
                )?;
                timeline.skipped(QueryPhase::FirstRow, "la sentencia no devolvió filas")?;
                timeline.skipped(QueryPhase::Stream, "la sentencia no devolvió filas")?;
                no_rows = true;
            }
            Err(error) => {
                if ctx.is_cancelled() {
                    cancelled = true;
                } else {
                    failure = Some(mysql_query_error(error));
                }
            }
        }
    }

    while !cancelled && failure.is_none() && !no_rows && rows_count < max_rows {
        if ctx.is_cancelled() {
            cancelled = true;
            break;
        }

        match result.next().await {
            Ok(Some(row)) => {
                push_cells(&mut buffer, &row);
                rows_count = rows_count.saturating_add(1);

                if buffer.len() >= BATCH_SIZE {
                    crate::emit_row_batch(ctx, batches, &mut buffer)?;
                    batches = batches.saturating_add(1);
                }
            }
            Ok(None) => break,
            Err(error) => {
                if ctx.is_cancelled() {
                    cancelled = true;
                } else {
                    failure = Some(mysql_query_error(error));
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
    } else if !no_rows {
        timeline.done(
            QueryPhase::Stream,
            current_started,
            Some(format!("{batches} lotes · {rows_count} filas")),
        )?;
    }

    let affected_rows = if has_columns || cancelled {
        None
    } else {
        Some(result.affected_rows())
    };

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

fn push_cells(buffer: &mut Vec<Vec<CellValue>>, row: &mysql_async::Row) {
    let mut values = Vec::with_capacity(row.len());
    for index in 0..row.len() {
        values.push(cell(row.as_ref(index)));
    }
    buffer.push(values);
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
