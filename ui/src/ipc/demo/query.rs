// SPDX-License-Identifier: GPL-3.0-or-later

//! `query.preview` y `query.execute` simulados: fases, sentencias y filas en lotes con timers.
//!
//! El análisis del SQL es deliberadamente mínimo (primer `FROM`, lista de columnas y `LIMIT`):
//! basta para que el editor, el timeline y la rejilla se comporten como en la app.

use arka_db_contract::connection::{EngineKindDto, EnvironmentDto};
use arka_db_contract::query::{
    CellValueDto, ColumnMetaDto, ExecuteQuery, PreviewQuery, QueryPhaseDto, QueryPhaseDtoKind,
    QueryPhaseStatusDto, QueryPreviewDto, QueryStartedDto, QueryStatementDto,
    QueryStatementStateDto, QuerySummaryDto, RowBatchDto, StatementKindDto, StatementPreviewDto,
    QUERY_FAILED, QUERY_FINISHED, QUERY_PHASE, QUERY_ROWS, QUERY_STARTED, QUERY_STATEMENT,
};
use arka_db_contract::{ErrorDto, StreamEvent};

use super::catalog::{self, Db, Server};
use super::{noise, now_ms, rows, IpcError};

/// Filas que devuelve un `SELECT` sin `LIMIT`.
const DEFAULT_ROWS: u64 = 200;
/// Tamaño de lote y pausa entre lotes: se ve el streaming sin hacer esperar.
const BATCH: u64 = 50;
const BATCH_PAUSE_MS: f64 = 90.0;

struct Statement {
    start: usize,
    end: usize,
    text: String,
    kind: StatementKindDto,
    write: bool,
    destructive: bool,
}

/// Divide el script por `;` fuera de comillas y clasifica cada sentencia.
fn split(sql: &str) -> Vec<Statement> {
    let mut statements = Vec::new();
    let mut start = 0;
    let mut quote: Option<char> = None;
    let mut push = |from: usize, to: usize| {
        let text = sql[from..to].trim();
        if text.is_empty() {
            return;
        }
        let offset = from + sql[from..to].find(text).unwrap_or(0);
        let lower = text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        let first = lower.split_whitespace().next().unwrap_or("");
        let kind = match first {
            "select" | "with" | "show" | "values" | "table" => StatementKindDto::Select,
            "insert" => StatementKindDto::Insert,
            "update" => StatementKindDto::Update,
            "delete" => StatementKindDto::Delete,
            "create" | "alter" | "drop" | "truncate" | "comment" | "rename" => {
                StatementKindDto::Ddl
            }
            _ => StatementKindDto::Other,
        };
        let destructive = matches!(first, "drop" | "truncate")
            || matches!(kind, StatementKindDto::Delete | StatementKindDto::Update)
                && !lower.contains(" where ")
            || first == "alter" && lower.contains(" drop ");
        statements.push(Statement {
            start: offset,
            end: offset + text.len(),
            text: text.to_owned(),
            kind,
            write: !matches!(kind, StatementKindDto::Select | StatementKindDto::Other),
            destructive,
        });
    };
    for (index, c) in sql.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '\'' | '"' | '`') => quote = Some(c),
            (None, ';') => {
                push(start, index);
                start = index + 1;
            }
            _ => {}
        }
    }
    push(start, sql.len());
    statements
}

pub fn preview(message: &PreviewQuery) -> Result<QueryPreviewDto, IpcError> {
    let server = catalog::online(&message.connection)?;
    let statements = split(&message.sql);
    let destructive = statements.iter().any(|s| s.destructive);
    let production = server.environment == EnvironmentDto::Prod;
    let requires_confirmation = destructive;
    Ok(QueryPreviewDto {
        statements: statements
            .iter()
            .zip(0..)
            .map(|(s, index)| StatementPreviewDto {
                index,
                start: s.start,
                end: s.end,
                kind: s.kind,
                write: s.write,
                destructive: s.destructive,
            })
            .collect(),
        destructive,
        requires_confirmation,
        requires_typed_confirmation: requires_confirmation && production,
        token: requires_confirmation.then(|| format!("demo-{:x}", noise(now_ms() as u64))),
        expires_in_ms: 120_000,
    })
}

/// Resultado de resolver un `SELECT` contra el catálogo sintético.
enum Resolved {
    Rows {
        columns: Vec<ColumnMetaDto>,
        rows: Vec<Vec<CellValueDto>>,
        truncated: bool,
    },
    Failed(ErrorDto),
}

fn word_after<'a>(lower: &str, text: &'a str, keyword: &str) -> Option<&'a str> {
    let at = lower.find(keyword)? + keyword.len();
    text[at..]
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == ')')
        .find(|word| !word.is_empty())
}

/// Fallo con la forma del motor real: mensaje genérico y el motivo en `details.cause`.
fn engine_error(server: &Server, table: &str) -> ErrorDto {
    let (code, message, cause) = match server.engine {
        EngineKindDto::Mysql | EngineKindDto::Mariadb => (
            "mysql.unknown_table",
            "No existe la tabla o vista solicitada",
            format!("ERROR 42S02 (1146): Table '{table}' doesn't exist"),
        ),
        EngineKindDto::Sqlite => (
            "sqlite.query-failed",
            "No se pudo ejecutar la consulta SQLite",
            format!("no such table: {table}"),
        ),
        _ => (
            "pg.query-failed",
            "PostgreSQL rechazó la consulta",
            format!("ERROR: relation \"{table}\" does not exist (SQLSTATE 42P01)"),
        ),
    };
    let mut error = ErrorDto::new(code, message);
    error.details.insert("cause".to_owned(), cause);
    error
}

fn resolve(
    server: &Server,
    db: Option<&Db>,
    statement: &Statement,
    max_rows: Option<u32>,
) -> Resolved {
    let normalized = statement
        .text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let text = normalized.as_str();
    let lower = text.to_ascii_lowercase();
    let limit = word_after(&lower, text, " limit ")
        .or_else(|| word_after(&lower, text, " top "))
        .and_then(|n| n.parse::<u64>().ok());

    let Some(raw_table) = word_after(&lower, text, " from ") else {
        // `SELECT 1`, `SELECT now()`…: una fila con una columna por expresión.
        let list = text.get(6..).unwrap_or("").trim();
        let (columns, values) = list
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .map(|item| {
                let lower = item.to_ascii_lowercase();
                let (expr, alias) = lower.split_once(" as ").map_or((item, None), |(e, a)| {
                    (&item[..e.len()], Some(a.trim().to_owned()))
                });
                let (ty, value) = if let Ok(n) = expr.parse::<i64>() {
                    ("integer", CellValueDto::Int(n))
                } else if expr.starts_with('\'') {
                    (
                        "text",
                        CellValueDto::Text(expr.trim_matches('\'').to_owned()),
                    )
                } else if lower.contains("now()") || lower.contains("current_timestamp") {
                    (
                        "timestamptz",
                        CellValueDto::Timestamp(rows::timestamp(now_ms())),
                    )
                } else if lower.contains("version()") {
                    ("text", CellValueDto::Text(server.version.to_owned()))
                } else {
                    ("text", CellValueDto::Text(expr.to_owned()))
                };
                let name = alias.unwrap_or_else(|| {
                    expr.split('(')
                        .next()
                        .filter(|n| {
                            n.chars().all(|c| c.is_alphanumeric() || c == '_')
                                && !n.is_empty()
                                && expr.contains('(')
                        })
                        .map_or_else(|| "?column?".to_owned(), str::to_owned)
                });
                (
                    ColumnMetaDto {
                        name,
                        data_type: ty.to_owned(),
                        nullable: true,
                    },
                    value,
                )
            })
            .unzip::<_, _, Vec<_>, Vec<_>>();
        return Resolved::Rows {
            columns,
            rows: vec![values],
            truncated: false,
        };
    };

    let table_name = raw_table.rsplit('.').next().unwrap_or(raw_table);
    let found = db.and_then(|db| db.table(table_name).map(|t| (db, t)));
    let Some((db, (table, total))) = found else {
        let clean = table_name.trim_matches(|c| c == '"' || c == '`' || c == '[' || c == ']');
        return Resolved::Failed(engine_error(server, clean));
    };

    let list_end = lower.find(" from ").unwrap_or(0);
    let list = text.get(6..list_end).unwrap_or("").trim();
    if list.to_ascii_lowercase().starts_with("count(") {
        return Resolved::Rows {
            columns: vec![ColumnMetaDto {
                name: "count".to_owned(),
                data_type: "bigint".to_owned(),
                nullable: false,
            }],
            rows: vec![vec![CellValueDto::Int(*total as i64)]],
            truncated: false,
        };
    }
    let mut picked: Vec<usize> = list
        .split(',')
        .filter_map(|item| {
            let name = item
                .split_whitespace()
                .next()?
                .rsplit('.')
                .next()?
                .trim_matches('"');
            table
                .columns
                .iter()
                .position(|c| c.name.eq_ignore_ascii_case(name))
        })
        .collect();
    if picked.is_empty() || list.contains('*') {
        picked = (0..table.columns.len()).collect();
    }
    let wanted = limit.unwrap_or(DEFAULT_ROWS).min(*total);
    let count = wanted.min(u64::from(max_rows.unwrap_or(u32::MAX)));
    let descending = lower.contains(" desc");
    let ids = (0..count).map(|n| if descending { total - n } else { n + 1 });
    Resolved::Rows {
        columns: picked
            .iter()
            .map(|&i| {
                let column = &table.columns[i];
                ColumnMetaDto {
                    name: column.name.clone(),
                    data_type: column.data_type.clone(),
                    nullable: column.nullable,
                }
            })
            .collect(),
        rows: rows::rows(db, table, &picked, ids, *total),
        truncated: count < wanted,
    }
}

fn event<T: serde::Serialize>(kind: &str, payload: &T) -> StreamEvent {
    StreamEvent::new(kind, serde_json::to_value(payload).unwrap_or_default())
}

struct Phases(Vec<QueryPhaseDto>);

impl Phases {
    fn set(
        &mut self,
        phase: QueryPhaseDtoKind,
        status: QueryPhaseStatusDto,
        duration_ms: Option<u64>,
        detail: Option<String>,
    ) -> StreamEvent {
        let dto = QueryPhaseDto {
            phase,
            status,
            duration_ms,
            detail,
        };
        match self.0.iter_mut().find(|p| p.phase == phase) {
            Some(existing) => *existing = dto.clone(),
            None => self.0.push(dto.clone()),
        }
        event(QUERY_PHASE, &dto)
    }
}

/// Ejecuta el script emitiendo los mismos eventos que el motor, con pausas reales entre lotes.
pub async fn execute<F>(
    request_id: String,
    message: ExecuteQuery,
    mut emit: F,
) -> Result<(), IpcError>
where
    F: FnMut(StreamEvent),
{
    use QueryPhaseDtoKind as P;
    use QueryPhaseStatusDto as S;

    let server = catalog::online(&message.connection)?;
    let db_index = message
        .database
        .as_deref()
        .and_then(|name| {
            server
                .databases
                .iter()
                .position(|db| db.name == name || db.schema == name)
        })
        .or_else(|| (!server.databases.is_empty()).then_some(0));
    let statements = split(&message.sql);
    let started = now_ms();
    let mut phases = Phases(Vec::new());

    if server.read_only && statements.iter().any(|s| s.write) {
        emit(event(
            QUERY_FAILED,
            &ErrorDto::new(
                "connection.read-only",
                format!(
                    "«{}» es de producción y está en solo lectura: desbloquéala para escribir",
                    server.name
                ),
            ),
        ));
        return Ok(());
    }
    if statements.iter().any(|s| s.destructive) && message.confirmation.is_none() {
        emit(event(
            QUERY_FAILED,
            &ErrorDto::new(
                "query.confirmation-required",
                "La sentencia es destructiva y necesita confirmación",
            ),
        ));
        return Ok(());
    }

    emit(phases.set(P::Connect, S::Running, None, None));
    super::sleep(60.0).await;
    let latency = u64::from(server.latency_ms.unwrap_or(1));
    emit(phases.set(
        P::Connect,
        S::Done,
        Some(latency + 1),
        Some(format!("pool · {}", server.name)),
    ));
    emit(phases.set(P::Prepare, S::Done, Some(1), None));

    let mut states: Vec<QueryStatementDto> = statements
        .iter()
        .zip(0..)
        .map(|(s, index)| QueryStatementDto {
            truncated: false,
            index,
            start: s.start,
            end: s.end,
            state: QueryStatementStateDto::Pending,
            duration_ms: None,
            rows: None,
            affected_rows: None,
            error: None,
        })
        .collect();
    let (mut columns, mut total_rows, mut affected, mut cancelled) =
        (Vec::new(), 0_u64, None, false);
    let mut kind = statements
        .first()
        .map_or(StatementKindDto::Other, |s| s.kind);

    for (index, statement) in statements.iter().enumerate() {
        if super::take_cancel(&request_id) {
            cancelled = true;
            states[index].state = QueryStatementStateDto::Cancelled;
            emit(event(QUERY_STATEMENT, &states[index]));
            break;
        }
        states[index].state = QueryStatementStateDto::Running;
        emit(event(QUERY_STATEMENT, &states[index]));
        emit(phases.set(P::Send, S::Done, Some(0), None));
        emit(phases.set(P::Execute, S::Running, None, None));
        let execute_ms = 18 + noise(index as u64 + started as u64) % 140;
        super::sleep(execute_ms as f64).await;
        kind = statement.kind;

        if statement.kind != StatementKindDto::Select {
            let rows = match statement.kind {
                StatementKindDto::Ddl => 0,
                _ => 1 + noise(started as u64) % 40,
            };
            emit(phases.set(P::Execute, S::Done, Some(execute_ms), None));
            states[index].state = QueryStatementStateDto::Ok;
            states[index].duration_ms = Some(execute_ms);
            states[index].affected_rows = Some(rows);
            affected = Some(affected.unwrap_or(0) + rows);
            emit(event(QUERY_STATEMENT, &states[index]));
            continue;
        }

        let db = db_index.map(|i| &server.databases[i]);
        match resolve(&server, db, statement, message.max_rows) {
            Resolved::Failed(error) => {
                emit(phases.set(
                    P::Execute,
                    S::Failed,
                    Some(execute_ms),
                    Some(crate::ipc::error_text(&error)),
                ));
                states[index].state = QueryStatementStateDto::Error;
                states[index].duration_ms = Some(execute_ms);
                states[index].error = Some(error);
                emit(event(QUERY_STATEMENT, &states[index]));
                if !message.continue_on_error {
                    break;
                }
            }
            Resolved::Rows {
                columns: meta,
                rows: data,
                truncated,
            } => {
                emit(phases.set(P::Execute, S::Done, Some(execute_ms), None));
                emit(event(
                    QUERY_STARTED,
                    &QueryStartedDto {
                        columns: meta.clone(),
                        kind: StatementKindDto::Select,
                    },
                ));
                emit(phases.set(P::FirstRow, S::Done, Some(2 + latency / 2), None));
                emit(phases.set(P::Stream, S::Running, None, None));
                let stream_started = now_ms();
                let mut sent = 0_u64;
                for (batch, chunk) in data.chunks(BATCH as usize).enumerate() {
                    if super::take_cancel(&request_id) {
                        cancelled = true;
                        break;
                    }
                    emit(event(
                        QUERY_ROWS,
                        &RowBatchDto {
                            index: batch as u32,
                            rows: chunk.to_vec(),
                        },
                    ));
                    sent += chunk.len() as u64;
                    super::sleep(BATCH_PAUSE_MS).await;
                }
                let stream_ms = (now_ms() - stream_started).max(1) as u64;
                emit(phases.set(
                    P::Stream,
                    if cancelled { S::Skipped } else { S::Done },
                    Some(stream_ms),
                    Some(format!("{sent} filas · {} lotes", sent.div_ceil(BATCH))),
                ));
                states[index].state = if cancelled {
                    QueryStatementStateDto::Cancelled
                } else {
                    QueryStatementStateDto::Ok
                };
                states[index].duration_ms = Some(execute_ms + stream_ms);
                states[index].rows = Some(sent);
                states[index].truncated = truncated && !cancelled;
                emit(event(QUERY_STATEMENT, &states[index]));
                columns = meta;
                total_rows += sent;
                if cancelled {
                    break;
                }
            }
        }
    }

    emit(phases.set(P::Finish, S::Done, Some(1), None));
    let summary = QuerySummaryDto {
        truncated: states.iter().any(|statement| statement.truncated),
        columns,
        rows: total_rows,
        affected_rows: affected,
        duration_ms: (now_ms() - started).max(1) as u64,
        cancelled,
        kind,
        phases: phases.0,
        statements: states,
    };
    emit(event(QUERY_FINISHED, &summary));
    Ok(())
}
