// SPDX-License-Identifier: GPL-3.0-or-later

//! Modo demo (feature `demo`): responde al IPC dentro del propio WASM cuando no hay Tauri.
//!
//! Sirve para previsualizar y capturar la UI con `trunk serve --features demo` en un
//! navegador. Todos los datos son sintéticos y usan los DTOs reales de `arka-db-contract`; nada
//! sale del navegador. Dentro de Tauri este módulo no interviene: [`active`] es `false`.
//!
//! El estado mutable (favoritos, guardadas, ajustes…) vive en memoria y se pierde al recargar.

mod catalog;
mod query;
mod redis;
mod reports;
mod rows;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use arka_db_contract::advisor::OptimizeDatabase;
use arka_db_contract::assistant::{
    AskAssistant, CompleteOnboarding, ForgetApiKey, GetSettings, ListModels, PreviewContext,
    ResetOnboarding, RewriteSql, SaveAiSettings, SavePreferences, SaveProfile, SettingsDto,
};
use arka_db_contract::backup::{ListBackups, ReadBackupJob, StartDump, StartRestore};
use arka_db_contract::catalog::{ReadCatalog, RefreshCatalog};
use arka_db_contract::connection::{
    ConnectionTestDto, CreateConnection, CreateSqliteConnection, DeleteConnection,
    DuplicateConnection, EngineKindDto, ListConnections, ReadConnection, SetConnectionGroup,
    SetFavorite, TestConnection, UnlockConnection, UpdateAppearance, UpdateConnection,
};
use arka_db_contract::data::{DataApply, DataApplyResultDto, DataPageQuery};
use arka_db_contract::driver::ListDrivers;
use arka_db_contract::health::{ReadHealth, ReadQueryStats};
use arka_db_contract::history::{
    ClearHistory, DeleteSavedQuery, ListAudit, ListHistory, ListSavedQueries, SaveQuery,
    SavedQueryDto,
};
use arka_db_contract::map::ServerMapQuery;
use arka_db_contract::query::{ExecuteQuery, PreviewQuery};
use arka_db_contract::redis::{ReadRedisKey, RedisScan, RunRedisCommand};
use arka_db_contract::schema::{
    ApplyMigration, CompareSchemas, MigrationOutcomeDto, PlanMigration, ReadDdl, ReadSchemaGraph,
};
use arka_db_contract::{
    DispatchRequest, Message, MutationId, PingOutput, StreamEvent, CONTRACT_VERSION,
};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use wasm_bindgen::JsValue;

use super::IpcError;

#[derive(Default)]
struct State {
    favorites: HashMap<String, bool>,
    saved: Option<Vec<SavedQueryDto>>,
    settings: Option<SettingsDto>,
    history_cleared: bool,
    cancelled: HashSet<String>,
    jobs: HashMap<String, (u32, String)>,
    unlocked: HashSet<String>,
    next_id: u64,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|state| f(&mut state.borrow_mut()))
}

fn next_id(prefix: &str) -> String {
    with_state(|state| {
        state.next_id += 1;
        format!("{prefix}-demo-{}", state.next_id)
    })
}

/// `true` cuando la UI corre fuera de Tauri y el demo debe contestar.
pub(super) fn active() -> bool {
    super::internals().is_err()
}

/// Ruido determinista (splitmix64) para repartir valores sin depender de un RNG.
fn noise(seed: u64) -> u64 {
    let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[cfg(target_arch = "wasm32")]
fn now_ms() -> i64 {
    js_sys::Date::now() as i64
}

/// Fuera de WASM (tests de host) el reloj es fijo para que los datos sean reproducibles.
#[cfg(not(target_arch = "wasm32"))]
fn now_ms() -> i64 {
    1_765_000_000_000
}

async fn sleep(ms: f64) {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = wasm_bindgen_futures::JsFuture::from(super::deadline(ms)).await;
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = ms;
}

fn is_favorite(id: &str, default: bool) -> bool {
    with_state(|state| state.favorites.get(id).copied().unwrap_or(default))
}

fn take_cancel(request_id: &str) -> bool {
    with_state(|state| state.cancelled.remove(request_id))
}

fn settings() -> SettingsDto {
    with_state(|state| state.settings.get_or_insert_with(reports::settings).clone())
}

fn update_settings(f: impl FnOnce(&mut SettingsDto)) {
    with_state(|state| f(state.settings.get_or_insert_with(reports::settings)));
}

fn saved() -> Vec<SavedQueryDto> {
    with_state(|state| state.saved.get_or_insert_with(reports::saved_seed).clone())
}

pub(super) fn decode<T: DeserializeOwned>(value: Value) -> Result<T, IpcError> {
    serde_json::from_value(value).map_err(|error| IpcError::new("ipc.decode", error.to_string()))
}

fn parse<M: Message>(request: &DispatchRequest) -> Result<M, IpcError> {
    serde_json::from_value(request.payload.clone())
        .map_err(|error| IpcError::new("ipc.decode", format!("{}: {error}", M::TYPE)))
}

fn out<T: Serialize>(value: T) -> Result<Value, IpcError> {
    serde_json::to_value(value).map_err(|error| IpcError::new("ipc.encode", error.to_string()))
}

fn read_only(connection: &str) -> Result<(), IpcError> {
    let server = catalog::server(connection)?;
    let unlocked = with_state(|state| state.unlocked.contains(connection));
    if server.read_only && !unlocked {
        return Err(IpcError::new(
            "connection.read-only",
            format!(
                "«{}» es de solo lectura: desbloquéala para escribir",
                server.name
            ),
        ));
    }
    Ok(())
}

/// Responde a `dispatch` con datos sintéticos. Un tipo desconocido devuelve un error claro.
pub(super) fn dispatch(request: &DispatchRequest) -> Result<Value, IpcError> {
    let kind = request.message_type.as_str();
    match kind {
        "system.ping" => out(PingOutput {
            app: "Arka DB".to_owned(),
            version: format!("{} (demo)", env!("CARGO_PKG_VERSION")),
            contract: CONTRACT_VERSION.to_owned(),
            instance_id: "demo".to_owned(),
            now_unix_ms: now_ms(),
            implemented_engines: 7,
        }),

        // Conexiones y mapa.
        ServerMapQuery::TYPE => out(catalog::server_map()),
        ListConnections::TYPE => out(catalog::summaries()),
        ListDrivers::TYPE => out(reports::drivers()),
        ReadConnection::TYPE => out(catalog::detail(
            &parse::<ReadConnection>(request)?.connection,
        )?),
        TestConnection::TYPE => {
            let TestConnection { draft, .. } = parse(request)?;
            let version = match draft.engine {
                EngineKindDto::Postgres => "PostgreSQL 16.4",
                EngineKindDto::Mysql => "MySQL 8.0.39",
                EngineKindDto::Mariadb => "MariaDB 10.11.8",
                EngineKindDto::Sqlite => "SQLite 3.46.1",
                EngineKindDto::Redis => "Redis 7.2.5",
                EngineKindDto::Sqlserver => "SQL Server 2022 16.0",
                EngineKindDto::Mongodb => "MongoDB 7.0.12",
                EngineKindDto::Influxdb => "InfluxDB 2.7",
            };
            out(ConnectionTestDto {
                server_version: version.to_owned(),
                latency_ms: 14,
                databases: 3,
            })
        }
        CreateConnection::TYPE | CreateSqliteConnection::TYPE => {
            out(MutationId::new(next_id("conn")))
        }
        DuplicateConnection::TYPE => {
            parse::<DuplicateConnection>(request)?;
            out(MutationId::new(next_id("conn")))
        }
        SetFavorite::TYPE => {
            let message: SetFavorite = parse(request)?;
            with_state(|state| state.favorites.insert(message.connection, message.favorite));
            out(())
        }
        UnlockConnection::TYPE => {
            let message: UnlockConnection = parse(request)?;
            let server = catalog::server(&message.connection)?;
            if message.confirmation.trim() != server.name {
                return Err(IpcError::new(
                    "connection.unlock-mismatch",
                    format!("Escribe «{}» para desbloquear la escritura", server.name),
                ));
            }
            with_state(|state| state.unlocked.insert(message.connection));
            out(())
        }
        UpdateAppearance::TYPE
        | UpdateConnection::TYPE
        | DeleteConnection::TYPE
        | SetConnectionGroup::TYPE => out(()),

        // Catálogo, grafo y esquema.
        ReadCatalog::TYPE => out(catalog::catalog(
            &parse::<ReadCatalog>(request)?.connection,
        )?),
        RefreshCatalog::TYPE => out(catalog::catalog(
            &parse::<RefreshCatalog>(request)?.connection,
        )?),
        ReadSchemaGraph::TYPE => {
            let message: ReadSchemaGraph = parse(request)?;
            out(catalog::schema_graph(
                &message.connection,
                &message.database,
            )?)
        }
        ReadDdl::TYPE => {
            let message: ReadDdl = parse(request)?;
            out(reports::ddl(
                &message.connection,
                &message.database,
                &message.table,
            )?)
        }
        CompareSchemas::TYPE => {
            let message: CompareSchemas = parse(request)?;
            out(reports::diff(message.left, message.right))
        }
        PlanMigration::TYPE => out(reports::plan(parse::<PlanMigration>(request)?.diff)),
        ApplyMigration::TYPE => {
            let message: ApplyMigration = parse(request)?;
            read_only(&message.plan.target.connection)?;
            out(MigrationOutcomeDto {
                applied: true,
                failed_step: None,
                error: None,
            })
        }

        // Datos y consultas.
        DataPageQuery::TYPE => out(rows::data_page(&parse::<DataPageQuery>(request)?)?),
        DataApply::TYPE => {
            let message: DataApply = parse(request)?;
            read_only(&message.connection)?;
            let first = message.changes.first();
            let columns: Vec<String> = first
                .map(|row| {
                    row.changes
                        .iter()
                        .zip(1..)
                        .map(|(c, n)| format!("\"{}\" = ${n}", c.column))
                        .collect()
                })
                .unwrap_or_default();
            out(DataApplyResultDto {
                affected: message.changes.len() as u64,
                sql_preview: format!(
                    "UPDATE \"{}\".\"{}\" SET {} WHERE \"id\" = ${}",
                    message.schema,
                    message.table,
                    columns.join(", "),
                    columns.len() + 1
                ),
            })
        }
        PreviewQuery::TYPE => out(query::preview(&parse::<PreviewQuery>(request)?)?),
        ExecuteQuery::TYPE => Err(IpcError::new(
            "demo.stream-only",
            "En modo demo `query.execute` solo se simula con streaming",
        )),

        // Historial, guardadas y auditoría.
        ListHistory::TYPE => {
            let message: ListHistory = parse(request)?;
            let cleared = with_state(|state| state.history_cleared);
            out(reports::history(
                message.connection.as_deref(),
                message.limit,
                message.offset,
                cleared,
            ))
        }
        ClearHistory::TYPE => {
            with_state(|state| state.history_cleared = true);
            out(())
        }
        ListSavedQueries::TYPE => {
            let message: ListSavedQueries = parse(request)?;
            let list: Vec<SavedQueryDto> = saved()
                .into_iter()
                .filter(|q| {
                    message.connection.is_none()
                        || q.connection.is_none()
                        || q.connection == message.connection
                })
                .collect();
            out(list)
        }
        SaveQuery::TYPE => {
            let message: SaveQuery = parse(request)?;
            let id = next_id("saved");
            let now = now_ms();
            saved();
            with_state(|state| {
                if let Some(list) = state.saved.as_mut() {
                    list.insert(
                        0,
                        SavedQueryDto {
                            id: id.clone(),
                            name: message.name,
                            folder: message.folder,
                            connection: message.connection,
                            sql: message.sql,
                            tags: message.tags,
                            created_at_unix_ms: now,
                            updated_at_unix_ms: now,
                        },
                    );
                }
            });
            out(MutationId::new(id))
        }
        DeleteSavedQuery::TYPE => {
            let message: DeleteSavedQuery = parse(request)?;
            saved();
            with_state(|state| {
                if let Some(list) = state.saved.as_mut() {
                    list.retain(|q| q.id != message.id);
                }
            });
            out(())
        }
        ListAudit::TYPE => {
            let message: ListAudit = parse(request)?;
            out(reports::audit(
                message.connection.as_deref(),
                message.limit,
                message.offset,
            ))
        }

        // Salud y asesor.
        ReadHealth::TYPE => out(reports::health(&parse::<ReadHealth>(request)?.connection)?),
        ReadQueryStats::TYPE => out(reports::query_stats(&parse::<ReadQueryStats>(request)?)?),
        OptimizeDatabase::TYPE => out(reports::optimize(&parse::<OptimizeDatabase>(request)?)?),

        // Copias.
        ListBackups::TYPE => out(reports::backups(
            &parse::<ListBackups>(request)?.connection,
        )?),
        StartDump::TYPE => {
            let StartDump(dump) = parse(request)?;
            catalog::online(&dump.connection)?;
            let id = next_id("dump");
            with_state(|state| state.jobs.insert(id.clone(), (0, dump.connection)));
            out(MutationId::new(id))
        }
        StartRestore::TYPE => {
            let StartRestore(restore) = parse(request)?;
            read_only(&restore.connection)?;
            let id = next_id("restore");
            with_state(|state| state.jobs.insert(id.clone(), (0, restore.connection)));
            out(MutationId::new(id))
        }
        ReadBackupJob::TYPE => {
            let message: ReadBackupJob = parse(request)?;
            let job = with_state(|state| {
                state.jobs.get_mut(&message.id).map(|(reads, connection)| {
                    let current = *reads;
                    *reads += 1;
                    (current, connection.clone())
                })
            });
            let (reads, connection) = job.ok_or_else(|| {
                IpcError::new(
                    "backup.job-not-found",
                    format!("No existe el trabajo «{}»", message.id),
                )
            })?;
            out(reports::backup_job(&message.id, reads, &connection))
        }

        // Redis.
        RedisScan::TYPE => out(redis::scan(&parse::<RedisScan>(request)?)?),
        ReadRedisKey::TYPE => {
            let message: ReadRedisKey = parse(request)?;
            out(redis::key(&message.connection, &message.key)?)
        }
        RunRedisCommand::TYPE => {
            let message: RunRedisCommand = parse(request)?;
            out(redis::command(
                &message.connection,
                &message.command,
                message.confirm_destructive,
            )?)
        }

        // Ajustes, onboarding y asistente.
        GetSettings::TYPE => out(settings()),
        SavePreferences::TYPE => {
            let message: SavePreferences = parse(request)?;
            update_settings(|settings| {
                settings.theme = message.theme;
                settings.reduce_motion = message.reduce_motion;
                settings.density = message.density;
                settings.language = message.language;
                settings.editor_font_size = message.editor_font_size;
                settings.row_limit = message.row_limit;
                settings.statement_timeout_ms = message.statement_timeout_ms;
            });
            out(())
        }
        SaveProfile::TYPE => {
            let message: SaveProfile = parse(request)?;
            update_settings(|settings| {
                settings.display_name = message.display_name;
                settings.email = message.email;
            });
            out(())
        }
        SaveAiSettings::TYPE => {
            let message: SaveAiSettings = parse(request)?;
            update_settings(|settings| {
                settings.ai_model = message.model;
                settings.context_length = message.context_length;
                settings.has_api_key |= message.api_key.is_some();
            });
            out(())
        }
        ForgetApiKey::TYPE => {
            update_settings(|settings| settings.has_api_key = false);
            out(())
        }
        CompleteOnboarding::TYPE => {
            update_settings(|settings| settings.onboarded = true);
            out(())
        }
        ResetOnboarding::TYPE => {
            update_settings(|settings| settings.onboarded = false);
            out(())
        }
        ListModels::TYPE => out(reports::models()),
        PreviewContext::TYPE => {
            let message: PreviewContext = parse(request)?;
            let target = message.target.as_ref();
            out(reports::context(
                target.map(|t| t.connection.as_str()),
                target.map(|t| t.database.as_str()),
            ))
        }
        AskAssistant::TYPE => out(reports::answer()),
        RewriteSql::TYPE => out(reports::rewrite(&parse::<RewriteSql>(request)?)),

        other => Err(IpcError::new(
            "demo.unsupported",
            format!("El modo demo no simula el mensaje «{other}»"),
        )),
    }
}

fn arg(args: &js_sys::Object, key: &str) -> Option<String> {
    js_sys::Reflect::get(args, &JsValue::from_str(key))
        .ok()
        .and_then(|value| value.as_string())
}

/// Comandos Tauri que no pasan por `dispatch` (ventanas, cancelación).
pub(super) fn invoke_command(command: &str, args: &js_sys::Object) -> Result<Value, IpcError> {
    match command {
        "dispatch" => {
            let request = js_sys::Reflect::get(args, &JsValue::from_str("request"))
                .ok()
                .and_then(|value| serde_wasm_bindgen::from_value::<DispatchRequest>(value).ok())
                .ok_or_else(|| IpcError::new("ipc.decode", "Petición de dispatch ilegible"))?;
            dispatch(&request)
        }
        "open_query_window" => {
            // La ventana independiente es la misma UI con `?detached=query`: se abre en otra
            // pestaña y también corre en modo demo.
            let encode = |value: Option<String>| {
                String::from(js_sys::encode_uri_component(&value.unwrap_or_default()))
            };
            let mut url = format!(
                "?detached=query&connection={}&database={}",
                encode(arg(args, "connection")),
                encode(arg(args, "database"))
            );
            if let Some(sql) = arg(args, "sql") {
                url.push_str(&format!("&sql={}", encode(Some(sql))));
            }
            if let Some(window) = web_sys::window() {
                let _ = window.open_with_url_and_target(&url, "_blank");
            }
            Ok(Value::Null)
        }
        "close_query_window" => {
            if let Some(window) = web_sys::window() {
                let _ = window.close();
            }
            Ok(Value::Null)
        }
        "cancel" => {
            let Some(request_id) = arg(args, "requestId") else {
                return Ok(Value::Bool(false));
            };
            with_state(|state| state.cancelled.insert(request_id));
            Ok(Value::Bool(true))
        }
        other => Err(IpcError::new(
            "demo.unsupported",
            format!("El modo demo no simula el comando «{other}»"),
        )),
    }
}

/// `dispatch_stream` simulado: emite los eventos del motor con pausas entre lotes.
pub(super) async fn execute_stream<F>(
    request_id: String,
    message: ExecuteQuery,
    on_event: F,
) -> Result<(), IpcError>
where
    F: FnMut(StreamEvent) + 'static,
{
    with_state(|state| state.cancelled.remove(&request_id));
    query::execute(request_id, message, on_event).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use arka_db_contract::MessageKind;

    fn call<M: Message + Serialize>(message: M) -> Result<M::Output, IpcError> {
        let request =
            DispatchRequest::new(M::KIND, M::TYPE, serde_json::to_value(&message).unwrap());
        dispatch(&request).and_then(decode)
    }

    #[test]
    fn demo_map_lists_eight_servers_with_one_offline_and_matching_connections() {
        let map = call(ServerMapQuery).expect("mapa");
        let connections = call(ListConnections).expect("conexiones");
        assert!(map.servers.len() >= 8);
        assert_eq!(map.servers.len(), connections.len());
        assert!(map.servers.iter().any(|s| s.last_error.is_some()));
        for server in &map.servers {
            assert!(connections.iter().any(|c| c.id == server.id));
        }
    }

    #[test]
    fn demo_shop_graph_has_forty_tables_and_every_cardinality() {
        use arka_db_contract::schema::CardinalityDto;
        let graph = call(ReadSchemaGraph {
            connection: "pg-shop-local".to_owned(),
            database: "shop".to_owned(),
        })
        .expect("grafo");
        assert!(graph.nodes.len() >= 40);
        for cardinality in [
            CardinalityDto::OneToOne,
            CardinalityDto::OneToMany,
            CardinalityDto::ManyToMany,
        ] {
            assert!(
                graph.edges.iter().any(|e| e.cardinality == cardinality),
                "{cardinality:?}"
            );
        }
        assert!(graph
            .edges
            .iter()
            .all(|e| e.from < graph.nodes.len() && e.to < graph.nodes.len()));
    }

    #[test]
    fn demo_every_catalog_database_has_a_graph_and_a_data_page() {
        for summary in call(ListConnections).expect("conexiones") {
            let Ok(catalog) = call(ReadCatalog {
                connection: summary.id.clone(),
            }) else {
                continue;
            };
            for database in catalog.databases {
                call(ReadSchemaGraph {
                    connection: summary.id.clone(),
                    database: database.name.clone(),
                })
                .expect("grafo");
                for table in database
                    .schemas
                    .iter()
                    .flat_map(|s| s.tables.iter())
                    .take(3)
                {
                    let page = call(DataPageQuery {
                        connection: summary.id.clone(),
                        database: database.name.clone(),
                        schema: database.schemas[0].name.clone(),
                        table: table.name.clone(),
                        limit: 100,
                        offset: 0,
                        order_by: None,
                        descending: false,
                    })
                    .expect("página");
                    assert!(page.rows.iter().all(|row| row.len() == page.columns.len()));
                }
            }
        }
    }

    #[test]
    fn demo_offline_server_and_unknown_messages_fail_with_clear_errors() {
        let error = call(ReadCatalog {
            connection: "mariadb-erp-legacy".to_owned(),
        })
        .unwrap_err();
        assert_eq!(error.code(), "connection.unreachable");
        let request = DispatchRequest::new(MessageKind::Query, "nope.nothing", Value::Null);
        assert_eq!(dispatch(&request).unwrap_err().code(), "demo.unsupported");
    }

    #[test]
    fn demo_reports_decode_into_their_dtos() {
        let shop = || "pg-shop-local".to_owned();
        call(GetSettings).expect("ajustes");
        call(ListDrivers).expect("drivers");
        call(ReadHealth { connection: shop() }).expect("salud");
        call(ReadHealth {
            connection: "redis-sesiones-prod".to_owned(),
        })
        .expect("salud redis");
        call(ReadQueryStats {
            connection: shop(),
            window_minutes: 60,
            order: Default::default(),
            limit: 50,
            offset: 0,
        })
        .expect("stats");
        call(OptimizeDatabase {
            connection: shop(),
            database: "shop".to_owned(),
            window_minutes: 60,
            use_ai: true,
        })
        .expect("asesor");
        call(ListHistory {
            connection: None,
            limit: 50,
            offset: 0,
        })
        .expect("historial");
        call(ListSavedQueries { connection: None }).expect("guardadas");
        call(ListAudit {
            connection: None,
            limit: 50,
            offset: 0,
        })
        .expect("auditoría");
        call(ListBackups { connection: shop() }).expect("copias");
        call(ReadConnection { connection: shop() }).expect("detalle");
        call(ReadDdl {
            connection: shop(),
            database: "shop".to_owned(),
            schema: "public".to_owned(),
            table: "orders".to_owned(),
        })
        .expect("ddl");
        let page = call(RedisScan {
            connection: "redis-sesiones-prod".to_owned(),
            cursor: 0,
            pattern: None,
            count: 100,
        })
        .expect("scan");
        assert!(!page.keys.is_empty() && page.cursor != 0);
        for key in page.keys.iter().take(20) {
            call(ReadRedisKey {
                connection: "redis-sesiones-prod".to_owned(),
                key: key.key.clone(),
            })
            .expect("clave");
        }
    }

    #[test]
    fn demo_select_streams_two_hundred_rows_and_unknown_tables_fail() {
        use arka_db_contract::query::{QuerySummaryDto, QUERY_FINISHED, QUERY_ROWS};
        use std::rc::Rc;

        let run_with = |sql: &str, max_rows: Option<u32>| {
            let events = Rc::new(RefCell::new(Vec::new()));
            let sink = Rc::clone(&events);
            let message = ExecuteQuery {
                connection: "pg-shop-local".to_owned(),
                database: Some("shop".to_owned()),
                sql: sql.to_owned(),
                max_rows,
                statement_timeout_ms: None,
                continue_on_error: false,
                confirmation: None,
            };
            let future = execute_stream("q-1".to_owned(), message, move |event| {
                sink.borrow_mut().push(event)
            });
            futures_lite_block_on(future).expect("stream");
            Rc::try_unwrap(events).unwrap().into_inner()
        };

        let run = |sql: &str| run_with(sql, None);

        // F-07.1: el límite de filas corta y se avisa.
        let events = run_with("SELECT * FROM orders", Some(30));
        let summary: QuerySummaryDto =
            serde_json::from_value(events.last().expect("fin").payload.clone()).unwrap();
        assert_eq!((summary.rows, summary.truncated), (30, true));
        assert!(summary.statements[0].truncated);

        let events = run("SELECT * FROM orders ORDER BY placed_at DESC");
        assert!(events.iter().filter(|e| e.kind == QUERY_ROWS).count() >= 4);
        let finished = events
            .iter()
            .find(|e| e.kind == QUERY_FINISHED)
            .expect("fin");
        let summary: QuerySummaryDto = serde_json::from_value(finished.payload.clone()).unwrap();
        assert_eq!(summary.rows, 200);

        let events = run("SELECT * FROM order_lines");
        let finished = events
            .iter()
            .find(|e| e.kind == QUERY_FINISHED)
            .expect("fin");
        let summary: QuerySummaryDto = serde_json::from_value(finished.payload.clone()).unwrap();
        // La demo falla como el motor: mensaje genérico y el motivo en `details.cause`.
        let error = summary.statements[0].error.as_ref().expect("error");
        assert!(!error.message.contains("order_lines"));
        assert!(crate::ipc::error_text(error).contains("order_lines"));
    }

    /// Ejecutor mínimo: en host `sleep` no espera, así que el futuro termina en un `poll`.
    fn futures_lite_block_on<F: std::future::Future>(future: F) -> F::Output {
        use std::task::{Context, Poll, Waker};
        let mut context = Context::from_waker(Waker::noop());
        let mut future = std::pin::pin!(future);
        loop {
            if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
                return output;
            }
        }
    }
}
