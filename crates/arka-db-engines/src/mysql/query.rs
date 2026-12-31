// SPDX-License-Identifier: GPL-3.0-or-later

//! Ejecución y streaming para MySQL/MariaDB (F-07.1, F-07.2).
//!
//! Cada base abierta tiene **una** conexión dedicada (ADR-0019): devolverla al pool entre
//! sentencias la reiniciaría, y con ella `BEGIN`, `USE`, las variables y la solo lectura.
//!
//! Consume `query_iter` por lotes y comprueba la cancelación entre llamadas a `next`. La
//! cancelación real se pide con `KILL QUERY <id>` en una conexión auxiliar del mismo pool.

use std::sync::Arc;
use std::time::{Duration, Instant};

use arka_db_core::connections::{ConnectionProfile, ConnectionSecrets};
use arka_db_core::query::TransactionControl;
use arka_db_core::query::{
    CellValue, ColumnMeta, QueryExecutor, QueryOptions, QueryOutcome, QueryPhase, SqlStatement,
};
use arka_db_core::shared::{AppResult, Ctx, DomainError};
use mysql_async::consts::ColumnType;
use mysql_async::{prelude::Queryable, Conn, Pool, Value};

use super::catalog::{connect_cancellable, mysql_error};
use crate::session_cache::{connect_detail, session_key, SessionCache};

const BATCH_SIZE: usize = 256;
/// Tras este tiempo sin usar la sesión se comprueba que el servidor no la haya cerrado.
const IDLE_CHECK: Duration = Duration::from_secs(30);
const CANCEL_TIMEOUT: Duration = Duration::from_secs(5);

/// Conexión dedicada de una base abierta y lo que hay que recordar de ella.
struct MySqlLink {
    connection: Conn,
    in_transaction: bool,
    /// Una sentencia `USE` cambió la base por defecto.
    switched_database: bool,
    last_used: Instant,
}

struct MySqlSession {
    /// Solo abre las conexiones auxiliares de `KILL QUERY`.
    pool: Pool,
    link: tokio::sync::Mutex<MySqlLink>,
}

pub struct MySqlQueryExecutor {
    sessions: SessionCache<Arc<MySqlSession>>,
}

impl MySqlQueryExecutor {
    pub fn new() -> Self {
        Self {
            sessions: SessionCache::new(),
        }
    }
}

impl MySqlQueryExecutor {
    /// Cierra las sesiones de una conexión; `true` si alguna tenía una transacción abierta.
    pub(crate) fn close_sessions(&self, connection: &str) -> bool {
        self.sessions
            .take_connection(connection)
            .iter()
            .any(|session| {
                session
                    .link
                    .try_lock()
                    .is_ok_and(|link| link.in_transaction)
            })
    }

    /// Sesión reutilizable. Tras un rato inactiva se comprueba; si el servidor la cerró con una
    /// transacción abierta se avisa en vez de seguir en otra como si nada.
    async fn live_session(
        &self,
        key: Option<&str>,
        ctx: &Ctx,
    ) -> AppResult<Option<Arc<MySqlSession>>> {
        let Some((key, session)) = key.and_then(|key| Some((key, self.sessions.get(key)?))) else {
            return Ok(None);
        };
        let mut link = crate::lock_session(&session.link, ctx).await?;
        let alive = link.last_used.elapsed() < IDLE_CHECK
            || matches!(
                tokio::time::timeout(CANCEL_TIMEOUT, link.connection.ping()).await,
                Ok(Ok(()))
            );
        let in_transaction = link.in_transaction;
        drop(link);
        if alive {
            return Ok(Some(session));
        }
        self.sessions.remove(key);
        if in_transaction {
            return Err(crate::transaction_lost());
        }
        Ok(None)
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
        let key = session_key(profile, options.session());
        let (session, reused) = match self.live_session(key.as_deref(), ctx).await? {
            Some(session) => (session, true),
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
                    let session = Arc::new(MySqlSession {
                        pool,
                        link: tokio::sync::Mutex::new(MySqlLink {
                            connection,
                            in_transaction: false,
                            switched_database: false,
                            last_used: Instant::now(),
                        }),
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
        timeline.skipped(QueryPhase::Prepare, "sin preparación (text protocol)")?;

        let mut link = crate::lock_session(&session.link, ctx).await?;
        if let Err(error) = prepare_session(&mut link, profile, options).await {
            if let (Some(key), true) = (&key, is_connection_failure(&error)) {
                self.sessions.remove(key);
            }
            return Err(error);
        }
        let connection_id = link.connection.id();
        let deadline = Arc::new(crate::StatementDeadline::start(&options));
        let watcher = {
            let pool = session.pool.clone();
            crate::CancelWatcher::spawn(ctx.clone(), Arc::clone(&deadline), async move {
                kill_query(&pool, connection_id).await;
            })
        };

        let outcome = run_query(
            &mut link.connection,
            &session.pool,
            statement,
            options,
            ctx,
            &mut timeline,
        )
        .await;

        watcher.finish().await;
        link.last_used = Instant::now();
        match statement.transaction_control() {
            Some(TransactionControl::Opens) if outcome.is_ok() => link.in_transaction = true,
            Some(TransactionControl::Closes) if outcome.is_ok() => link.in_transaction = false,
            _ => {}
        }
        if statement.switches_database() && outcome.is_ok() {
            link.switched_database = true;
        }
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
        drop(link);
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

/// Solo un fallo de red o de protocolo invalida la sesión. Un error de SQL no: descartarla
/// desharía la transacción que el usuario tiene abierta.
fn is_connection_failure(error: &DomainError) -> bool {
    matches!(
        error.code(),
        "mysql.connection-failed" | "mysql.auth-failed"
    )
}

/// Deja la sesión como la espera el script: solo lectura si el perfil está bloqueado y la base
/// del espacio de trabajo si una ejecución anterior la cambió con `USE`.
async fn prepare_session(
    link: &mut MySqlLink,
    profile: &ConnectionProfile,
    options: QueryOptions,
) -> AppResult<()> {
    if profile.read_only().is_locked() {
        link.connection
            .query_drop("SET SESSION TRANSACTION READ ONLY")
            .await
            .map_err(mysql_query_error)?;
    }
    if options.starts_script() && link.switched_database {
        let database = profile
            .location()
            .server_target()
            .and_then(|target| target.database());
        if let Some(database) = database {
            link.connection
                .query_drop(format!("USE `{}`", database.replace('`', "``")))
                .await
                .map_err(mysql_query_error)?;
        }
        link.switched_database = false;
    }
    Ok(())
}

/// `KILL QUERY` no admite marcadores; el id es un entero del propio driver. En MySQL corta la
/// sentencia sin abortar la transacción.
async fn kill_query(pool: &Pool, connection_id: u32) {
    if let Ok(Ok(mut killer)) = tokio::time::timeout(CANCEL_TIMEOUT, pool.get_conn()).await {
        let _ = tokio::time::timeout(
            CANCEL_TIMEOUT,
            killer.query_drop(format!("KILL QUERY {connection_id}")),
        )
        .await;
    }
}

async fn run_query(
    connection: &mut Conn,
    pool: &Pool,
    statement: &SqlStatement,
    options: QueryOptions,
    ctx: &Ctx,
    timeline: &mut crate::PhaseTimeline<'_>,
) -> AppResult<QueryOutcome> {
    let connection_id = connection.id();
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
    let mut truncated = false;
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

    while !cancelled && failure.is_none() && !no_rows {
        if ctx.is_cancelled() {
            cancelled = true;
            break;
        }

        match result.next().await {
            Ok(Some(_)) if rows_count >= max_rows => {
                truncated = true;
                // Sin cortarla, el servidor seguiría enviando el resultado entero. Una escritura
                // con RETURNING se deja terminar: solo se descartan las filas sobrantes.
                if !statement.is_write() {
                    kill_query(pool, connection_id).await;
                }
                while let Ok(Some(_)) = result.next().await {
                    if ctx.is_cancelled() {
                        break;
                    }
                }
                break;
            }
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
        )
        .with_truncated(truncated)),
    }
}

fn push_cells(buffer: &mut Vec<Vec<CellValue>>, row: &mysql_async::Row) {
    let mut values = Vec::with_capacity(row.len());
    for index in 0..row.len() {
        let kind = row.columns_ref()[index].column_type();
        values.push(cell(row.as_ref(index), kind));
    }
    buffer.push(values);
}

/// Tipa un valor del protocolo de texto por el tipo de su columna, nunca por su contenido.
fn text_cell(text: String, kind: ColumnType) -> CellValue {
    match kind {
        ColumnType::MYSQL_TYPE_TINY
        | ColumnType::MYSQL_TYPE_SHORT
        | ColumnType::MYSQL_TYPE_INT24
        | ColumnType::MYSQL_TYPE_LONG
        | ColumnType::MYSQL_TYPE_LONGLONG
        | ColumnType::MYSQL_TYPE_YEAR => match text.parse() {
            Ok(number) => CellValue::Int(number),
            // `BIGINT UNSIGNED` por encima de i64.
            Err(_) => CellValue::Decimal(text),
        },
        ColumnType::MYSQL_TYPE_DECIMAL | ColumnType::MYSQL_TYPE_NEWDECIMAL => {
            CellValue::Decimal(text)
        }
        ColumnType::MYSQL_TYPE_FLOAT | ColumnType::MYSQL_TYPE_DOUBLE => match text.parse() {
            Ok(number) => CellValue::Float(number),
            Err(_) => CellValue::Text(text),
        },
        ColumnType::MYSQL_TYPE_JSON => CellValue::Json(text),
        ColumnType::MYSQL_TYPE_DATE | ColumnType::MYSQL_TYPE_NEWDATE => CellValue::Date(text),
        ColumnType::MYSQL_TYPE_TIME => CellValue::Time(text),
        ColumnType::MYSQL_TYPE_DATETIME | ColumnType::MYSQL_TYPE_TIMESTAMP => {
            CellValue::Timestamp(text)
        }
        _ => CellValue::Text(text),
    }
}

fn cell(value: Option<&Value>, kind: ColumnType) -> CellValue {
    match value {
        None | Some(Value::NULL) => CellValue::Null,
        Some(Value::Int(number)) => CellValue::Int(*number),
        Some(Value::UInt(number)) => match i64::try_from(*number) {
            Ok(number) => CellValue::Int(number),
            Err(_) => CellValue::Decimal(number.to_string()),
        },
        Some(Value::Float(number)) => CellValue::Float(f64::from(*number)),
        Some(Value::Double(number)) => CellValue::Float(*number),
        Some(Value::Bytes(bytes)) if kind == ColumnType::MYSQL_TYPE_BIT && bytes.len() <= 8 => {
            let number = bytes
                .iter()
                .fold(0u64, |total, byte| (total << 8) | u64::from(*byte));
            i64::try_from(number)
                .map_or_else(|_| CellValue::Decimal(number.to_string()), CellValue::Int)
        }
        Some(Value::Bytes(bytes)) => match String::from_utf8(bytes.clone()) {
            Ok(text) => text_cell(text, kind),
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

    let from_server = matches!(error, mysql_async::Error::Server(_));
    let mapped = mysql_error(error);
    if !from_server || mapped.code() != "mysql.connection-failed" {
        return mapped;
    }
    let mut result = DomainError::new("mysql.query-failed", mapped.message());
    for (key, value) in mapped.details() {
        result = result.with_detail(key.clone(), value.clone());
    }
    result
}
