// SPDX-License-Identifier: GPL-3.0-or-later

//! Puente IPC con Tauri 2 desde Rust/WASM.
//!
//! Usa `window.__TAURI_INTERNALS__.invoke` mediante `js-sys`; no hay JavaScript propio ni
//! `@tauri-apps/api`. Los DTOs son los mismos tipos Rust de `arka-db-contract`.

use arka_db_contract::advisor::{OptimizationReportDto, OptimizeDatabase};
use arka_db_contract::assistant::{ContextTargetDto, RewriteSql, SqlRewriteSuggestionDto};
use arka_db_contract::backup::{
    BackupArtifactDto, BackupJobDto, DumpRequestDto, ListBackups, ReadBackupJob, RestoreRequestDto,
    StartDump, StartRestore,
};
use arka_db_contract::catalog::{CatalogSnapshotDto, ReadCatalog, RefreshCatalog};
use arka_db_contract::connection::{
    ConnectionDetailDto, ConnectionDraft, ConnectionSummaryDto, ConnectionTestDto,
    CreateConnection, DeleteConnection, DuplicateConnection, ListConnections, ReadConnection,
    SetConnectionGroup, SetFavorite, TestConnection, UnlockConnection, UpdateAppearance,
    UpdateConnection,
};
use arka_db_contract::data::{DataApply, DataApplyResultDto, DataPageDto, DataPageQuery};
use arka_db_contract::driver::{DriverDescriptorDto, ListDrivers};
use arka_db_contract::health::{
    HealthSnapshotDto, QueryStatOrderDto, QueryStatPageDto, ReadHealth, ReadQueryStats,
};
use arka_db_contract::history::{
    AuditPageDto, ClearHistory, DeleteSavedQuery, HistoryPageDto, ListAudit, ListHistory,
    ListSavedQueries, SaveQuery, SavedQueryDto,
};
use arka_db_contract::map::{ServerMapDto, ServerMapQuery};
use arka_db_contract::query::{ExecuteQuery, PreviewQuery, QueryConfirmationDto, QueryPreviewDto};
use arka_db_contract::redis::{
    ReadRedisKey, RedisKeyPageDto, RedisKeyValueDto, RedisReplyDto, RedisScan, RunRedisCommand,
};
use arka_db_contract::schema::{
    ApplyMigration, CompareSchemas, DdlDto, MigrationOutcomeDto, MigrationPlanDto, PlanMigration,
    ReadDdl, ReadSchemaGraph, SchemaDiffDto, SchemaGraphDto, SchemaTargetDto,
};
use arka_db_contract::{
    DispatchRequest, ErrorDto, Message, MessageKind, MutationId, PingOutput, StreamEvent,
};
use serde::de::DeserializeOwned;
use serde::Serialize as _;
use serde_json::Value;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use crate::i18n::t;

mod error_text;
pub use error_text::error_text;

/// Evento sintético: llegó un mensaje del canal que no se pudo leer. Nunca se descarta en
/// silencio, porque dejaría un resultado incompleto con aspecto de correcto.
pub const STREAM_DECODE_FAILED: &str = "ipc.stream-decode-failed";

/// Respuestas sintéticas para previsualizar la UI en un navegador sin Tauri.
#[cfg(feature = "demo")]
mod demo;

/// Error IPC normalizado. `code` es estable; `message` es para personas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IpcError {
    code: String,
    message: String,
}

impl IpcError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    fn not_tauri() -> Self {
        Self::new("ipc.not-tauri", t("ipc.tauri_only"))
    }

    fn from_js(value: JsValue) -> Self {
        if let Some(message) = value.as_string() {
            return Self::new("ipc.tauri", message);
        }

        if let Ok(dto) = serde_wasm_bindgen::from_value::<ErrorDto>(value) {
            return Self::from(dto);
        }

        Self::new("ipc.unknown", t("ipc.unknown"))
    }
}

impl From<ErrorDto> for IpcError {
    fn from(error: ErrorDto) -> Self {
        let text = error_text(&error);
        Self::new(error.code, text)
    }
}

/// `true` dentro de la webview de Tauri; `false` al abrir `trunk serve` en un navegador.
///
/// Con la feature `demo`, el navegador también cuenta como listo: el IPC lo contesta el demo.
pub fn is_tauri() -> bool {
    #[cfg(feature = "demo")]
    if demo::active() {
        return true;
    }
    internals().is_ok()
}

/// `window.__TAURI_INTERNALS__`, el punto de entrada de Tauri 2 desde Rust/WASM.
fn internals() -> Result<JsValue, IpcError> {
    let Some(window) = web_sys::window() else {
        return Err(IpcError::new("ipc.no-window", t("ipc.no_window")));
    };

    let internals = js_sys::Reflect::get(&window, &JsValue::from_str("__TAURI_INTERNALS__"))
        .map_err(|_| IpcError::not_tauri())?;

    if internals.is_undefined() || internals.is_null() {
        return Err(IpcError::not_tauri());
    }

    Ok(internals)
}

/// Invoca un comando de Tauri con los argumentos ya preparados.
async fn invoke_args<T: DeserializeOwned>(
    command: &str,
    args: &js_sys::Object,
) -> Result<T, IpcError> {
    #[cfg(feature = "demo")]
    if demo::active() {
        return demo::invoke_command(command, args).and_then(demo::decode);
    }

    let internals = internals()?;

    let invoke_fn = js_sys::Reflect::get(&internals, &JsValue::from_str("invoke"))
        .map_err(|_| IpcError::not_tauri())?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| IpcError::not_tauri())?;

    let promise = invoke_fn
        .call3(
            &internals,
            &JsValue::from_str(command),
            args.as_ref(),
            &JsValue::UNDEFINED,
        )
        .map_err(IpcError::from_js)?
        .dyn_into::<js_sys::Promise>()
        .map_err(|_| IpcError::new("ipc.invoke", t("ipc.invoke")))?;

    let resolved = JsFuture::from(promise).await.map_err(IpcError::from_js)?;

    serde_wasm_bindgen::from_value(resolved)
        .map_err(|error| IpcError::new("ipc.decode", error.to_string()))
}

async fn invoke<T: DeserializeOwned>(
    command: &str,
    request: &DispatchRequest,
) -> Result<T, IpcError> {
    #[cfg(feature = "demo")]
    if demo::active() {
        return demo::dispatch(request).and_then(demo::decode);
    }

    let args = js_sys::Object::new();
    let request_value = request
        .serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(|error| IpcError::new("ipc.encode", error.to_string()))?;
    js_sys::Reflect::set(&args, &JsValue::from_str("request"), &request_value)
        .map_err(|_| IpcError::new("ipc.encode", t("ipc.encode")))?;

    invoke_args(command, &args).await
}

/// Consulta de vida del motor.
pub async fn ping() -> Result<PingOutput, IpcError> {
    let request = DispatchRequest::new(MessageKind::Query, "system.ping", Value::Null);
    invoke("dispatch", &request).await
}

/// Abre o enfoca la ventana independiente de consulta (F-06).
///
/// Solo viajan el id de conexión, la base y el SQL visible: nunca credenciales. La app guarda el
/// SQL fuera de la URL y la ventana lo retira con [`take_query_window_sql`]. En un
/// navegador sin Tauri se devuelve un error claro en vez de fallar en silencio.
pub async fn open_query_window(
    connection: String,
    database: String,
    sql: Option<String>,
) -> Result<(), IpcError> {
    if !is_tauri() {
        return Err(IpcError::new("ipc.not-tauri", t("ipc.window_tauri_only")));
    }

    let args = js_sys::Object::new();
    for (key, value) in [
        ("connection", JsValue::from_str(&connection)),
        ("database", JsValue::from_str(&database)),
        (
            "sql",
            sql.as_deref().map_or(JsValue::NULL, JsValue::from_str),
        ),
    ] {
        js_sys::Reflect::set(&args, &JsValue::from_str(key), &value)
            .map_err(|_| IpcError::new("ipc.encode", t("ipc.encode")))?;
    }

    invoke_args::<Value>("open_query_window", &args)
        .await
        .map(|_| ())
}

/// Retira, una sola vez, el SQL que la app dejó para esta ventana de consulta (F-06, #49).
///
/// El SQL nunca viaja en la URL; fuera de Tauri no hay nada que retirar.
pub async fn take_query_window_sql() -> Result<Option<String>, IpcError> {
    if !is_tauri() {
        return Ok(None);
    }
    invoke_args("take_query_window_sql", &js_sys::Object::new()).await
}

/// Cierra la ventana que invoca el comando (modo consulta). En navegador cierra la pestaña.
pub async fn close_window() -> Result<(), IpcError> {
    if !is_tauri() {
        if let Some(window) = web_sys::window() {
            let _ = window.close();
        }
        return Ok(());
    }

    invoke_args::<Value>("close_query_window", &js_sys::Object::new())
        .await
        .map(|_| ())
}

pub async fn server_map() -> Result<ServerMapDto, IpcError> {
    let request = DispatchRequest::new(MessageKind::Query, ServerMapQuery::TYPE, Value::Null);
    invoke("dispatch", &request).await
}

pub async fn list_connections() -> Result<Vec<ConnectionSummaryDto>, IpcError> {
    let request = DispatchRequest::new(MessageKind::Query, ListConnections::TYPE, Value::Null);
    invoke("dispatch", &request).await
}

/// Catálogo estático de motores (F-19.1), con estado, transporte y capacidades.
pub async fn list_drivers() -> Result<Vec<DriverDescriptorDto>, IpcError> {
    send(ListDrivers).await
}

pub async fn catalog(connection: String) -> Result<CatalogSnapshotDto, IpcError> {
    let payload = serde_json::to_value(ReadCatalog { connection })
        .map_err(|error| IpcError::new("ipc.encode", error.to_string()))?;
    let request = DispatchRequest::new(MessageKind::Query, ReadCatalog::TYPE, payload);
    invoke("dispatch", &request).await
}

/// Fuerza una nueva instantánea de catálogo y devuelve los metadatos frescos.
pub async fn refresh_catalog(connection: String) -> Result<CatalogSnapshotDto, IpcError> {
    let payload = serde_json::to_value(RefreshCatalog { connection })
        .map_err(|error| IpcError::new("ipc.encode", error.to_string()))?;
    let request = DispatchRequest::new(MessageKind::Query, RefreshCatalog::TYPE, payload);
    invoke("dispatch", &request).await
}

/// Grafo ER de una base con nodos, aristas, cardinalidad y layout ya calculados por el núcleo.
pub async fn schema_graph(
    connection: String,
    database: String,
) -> Result<SchemaGraphDto, IpcError> {
    send(ReadSchemaGraph {
        connection,
        database,
    })
    .await
}

/// DDL de una tabla generado por el dialecto del motor (F-09.1).
///
/// Las vistas y los motores sin generador devuelven `schema.ddl-unsupported` o
/// `schema.dialect-unsupported`; la UI solo explica el error, nunca inventa el SQL.
pub async fn read_ddl(
    connection: String,
    database: String,
    schema: String,
    table: String,
) -> Result<DdlDto, IpcError> {
    send(ReadDdl {
        connection,
        database,
        schema,
        table,
    })
    .await
}

/// Compara dos esquemas y devuelve el diff por objeto con su riesgo (F-09.2).
pub async fn compare_schemas(
    left: SchemaTargetDto,
    right: SchemaTargetDto,
) -> Result<SchemaDiffDto, IpcError> {
    send(CompareSchemas { left, right }).await
}

/// Genera el plan ordenado de un diff; no ejecuta nada (F-09.3).
pub async fn plan_migration(diff: SchemaDiffDto) -> Result<MigrationPlanDto, IpcError> {
    send(PlanMigration { diff }).await
}

/// Aplica un plan de migración ya confirmado (F-09.4).
///
/// `confirmation` lleva el token firmado de `query.preview`, ligado a la conexión destino y al
/// script exacto. `confirm_typed` solo viaja en producción destructiva con el nombre del
/// esquema (o de la base si el esquema está vacío).
pub async fn apply_migration(
    plan: MigrationPlanDto,
    confirmation: Option<QueryConfirmationDto>,
    confirm_typed: Option<String>,
) -> Result<MigrationOutcomeDto, IpcError> {
    send(ApplyMigration {
        plan,
        confirmation,
        confirm_typed,
    })
    .await
}

/// Página de filas de una tabla o vista (F-08.1), ya tipada y acotada por el dominio.
pub async fn data_page(query: DataPageQuery) -> Result<DataPageDto, IpcError> {
    send(query).await
}

/// Aplica cambios de filas por clave primaria (F-08.2/F-08.3).
///
/// El backend decide si la conexión es escribible, exige la confirmación tipada en producción
/// y devuelve el SQL ejecutado con placeholders. La UI nunca construye ese SQL.
pub async fn data_apply(apply: DataApply) -> Result<DataApplyResultDto, IpcError> {
    send(apply).await
}

/// Página del keyspace Redis recorrida con `SCAN` por cursor (nunca `KEYS *`).
///
/// `cursor = 0` arranca el recorrido; el cursor devuelto por la página anterior se pasa tal
/// cual. `pattern` es un patrón glob (`*` por defecto) y `count` la pista de tamaño de página.
pub async fn redis_scan(
    connection: String,
    cursor: u64,
    pattern: Option<String>,
    count: u32,
) -> Result<RedisKeyPageDto, IpcError> {
    send(RedisScan {
        connection,
        cursor,
        pattern,
        count,
    })
    .await
}

/// Inspección de una clave concreta: tipo, TTL y valor ya interpretado por el núcleo.
pub async fn redis_key(connection: String, key: String) -> Result<RedisKeyValueDto, IpcError> {
    send(ReadRedisKey { connection, key }).await
}

/// Ejecuta un comando de la consola Redis.
///
/// `confirm_destructive` solo viaja a `true` cuando la persona lo ha confirmado en la UI y, en
/// producción, `confirm_typed` lleva el nombre de la conexión tecleado (#61); el motor vuelve a comprobar el modo solo lectura y la guardia de comandos destructivos.
pub async fn redis_command(
    connection: String,
    command: String,
    confirm_destructive: bool,
    confirm_typed: Option<String>,
) -> Result<RedisReplyDto, IpcError> {
    send(RunRedisCommand {
        connection,
        command,
        confirm_destructive,
        confirm_typed,
    })
    .await
}

/// Snapshot de salud de una conexión (F-15.1): estado, latencia, métricas y huecos.
pub async fn health(connection: String) -> Result<HealthSnapshotDto, IpcError> {
    send(ReadHealth { connection }).await
}

/// Página del historial local de consultas (F-11.1), con el SQL ya redactado.
///
/// `connection = None` mezcla todas las conexiones; la UI nunca pide un SQL sin redactar.
pub async fn list_history(
    connection: Option<String>,
    limit: u32,
    offset: u32,
) -> Result<HistoryPageDto, IpcError> {
    send(ListHistory {
        connection,
        limit,
        offset,
    })
    .await
}

/// Borra el historial completo o el de una conexión (F-11.1). No se puede deshacer.
pub async fn clear_history(connection: Option<String>) -> Result<(), IpcError> {
    send(ClearHistory { connection }).await
}

/// Consultas guardadas, opcionalmente filtradas por conexión (F-11.2).
pub async fn list_saved_queries(
    connection: Option<String>,
) -> Result<Vec<SavedQueryDto>, IpcError> {
    send(ListSavedQueries { connection }).await
}

/// Guarda una consulta nueva (F-11.2); solo persiste, nunca ejecuta SQL.
pub async fn save_query(
    name: String,
    folder: Option<String>,
    connection: Option<String>,
    sql: String,
    tags: Vec<String>,
) -> Result<MutationId, IpcError> {
    send(SaveQuery {
        name,
        folder,
        connection,
        sql,
        tags,
    })
    .await
}

/// Elimina una consulta guardada (F-11.2). No se puede deshacer.
pub async fn delete_saved_query(id: String) -> Result<(), IpcError> {
    send(DeleteSavedQuery { id }).await
}

/// Página de auditoría (F-11.3) con acciones, riesgo, resultado y SQL redactado.
pub async fn list_audit(
    connection: Option<String>,
    limit: u32,
    offset: u32,
) -> Result<AuditPageDto, IpcError> {
    send(ListAudit {
        connection,
        limit,
        offset,
    })
    .await
}

/// Inicia un dump en segundo plano (F-18). Devuelve el id del trabajo a seguir.
pub async fn start_dump(request: DumpRequestDto) -> Result<MutationId, IpcError> {
    send(StartDump(request)).await
}

/// Inicia una restauración en segundo plano (F-18). Devuelve el id del trabajo.
pub async fn start_restore(request: RestoreRequestDto) -> Result<MutationId, IpcError> {
    send(StartRestore(request)).await
}

/// Estado actual de un trabajo de copia o restauración.
pub async fn read_backup_job(id: String) -> Result<BackupJobDto, IpcError> {
    send(ReadBackupJob { id }).await
}

/// Artefactos de copia guardados para una conexión.
pub async fn list_backups(connection: String) -> Result<Vec<BackupArtifactDto>, IpcError> {
    send(ListBackups { connection }).await
}

/// Informe del asesor para una base y una ventana (F-21.2).
///
/// El backend aplica reglas locales; `use_ai` solo añade el hueco `ai` mientras la IA no
/// esté implementada. La UI nunca ejecuta el SQL propuesto.
pub async fn optimize(
    connection: String,
    database: String,
    window_minutes: u32,
    use_ai: bool,
) -> Result<OptimizationReportDto, IpcError> {
    send(OptimizeDatabase {
        connection,
        database,
        window_minutes,
        use_ai,
    })
    .await
}

/// Página de consultas del motor (F-15.2), ordenada y acotada por la ventana pedida.
pub async fn query_stats(
    connection: String,
    window_minutes: u32,
    order: QueryStatOrderDto,
    limit: u32,
    offset: u32,
) -> Result<QueryStatPageDto, IpcError> {
    send(ReadQueryStats {
        connection,
        window_minutes,
        order,
        limit,
        offset,
    })
    .await
}

/// Pide a la IA una reescritura del SQL actual (F-20). Solo devuelve una propuesta: la UI nunca
/// la ejecuta ni la aplica sin una acción explícita de la persona.
pub async fn rewrite_sql(
    connection: String,
    database: String,
    table: Option<String>,
    current_sql: String,
    selection: Option<String>,
    instruction: String,
    dialect: String,
) -> Result<SqlRewriteSuggestionDto, IpcError> {
    send(RewriteSql {
        target: ContextTargetDto {
            connection,
            database,
            table,
        },
        current_sql,
        selection,
        instruction,
        dialect,
    })
    .await
}

fn command<M: Message + serde::Serialize>(message: &M) -> Result<DispatchRequest, IpcError> {
    let payload = serde_json::to_value(message)
        .map_err(|error| IpcError::new("ipc.encode", error.to_string()))?;
    Ok(DispatchRequest::new(M::KIND, M::TYPE, payload))
}

pub async fn create_connection(draft: ConnectionDraft) -> Result<String, IpcError> {
    let request = command(&CreateConnection(draft))?;
    invoke::<MutationId>("dispatch", &request)
        .await
        .map(|id| id.as_str().to_owned())
}

/// Prueba un borrador. Al editar se envía la conexión guardada para que el motor complete con el
/// llavero los secretos que el formulario no vuelve a pedir.
pub async fn test_connection(
    draft: ConnectionDraft,
    connection: Option<String>,
) -> Result<ConnectionTestDto, IpcError> {
    invoke("dispatch", &command(&TestConnection { draft, connection })?).await
}

pub async fn update_appearance(
    connection: String,
    color: Option<String>,
    icon: Option<String>,
) -> Result<(), IpcError> {
    let message = UpdateAppearance {
        connection,
        color,
        icon,
    };
    invoke("dispatch", &command(&message)?).await
}

/// Detalle seguro de una conexión guardada; nunca incluye secretos.
pub async fn read_connection(connection: String) -> Result<ConnectionDetailDto, IpcError> {
    send(ReadConnection { connection }).await
}

pub async fn update_connection(connection: String, draft: ConnectionDraft) -> Result<(), IpcError> {
    send(UpdateConnection { connection, draft }).await
}

/// Borra una conexión y sus secretos. No se puede deshacer.
pub async fn delete_connection(connection: String) -> Result<(), IpcError> {
    send(DeleteConnection { connection }).await
}

/// Duplica una conexión; devuelve el id de la copia.
pub async fn duplicate_connection(
    connection: String,
    name: String,
) -> Result<MutationId, IpcError> {
    send(DuplicateConnection { connection, name }).await
}

pub async fn set_favorite(connection: String, favorite: bool) -> Result<(), IpcError> {
    send(SetFavorite {
        connection,
        favorite,
    })
    .await
}

pub async fn set_connection_group(
    connection: String,
    group: Option<String>,
) -> Result<(), IpcError> {
    send(SetConnectionGroup { connection, group }).await
}

/// Desbloquea la escritura de una conexión solo para esta sesión.
pub async fn unlock_connection(connection: String, confirmation: String) -> Result<(), IpcError> {
    send(UnlockConnection {
        connection,
        confirmation,
    })
    .await
}

/// Envía un mensaje del contrato (consulta o comando) y devuelve su salida tipada.
pub async fn send<M: Message + serde::Serialize>(message: M) -> Result<M::Output, IpcError> {
    invoke("dispatch", &command(&message)?).await
}

/// Mantiene vivo el callback del canal mientras el comando escucha y lo da de baja al soltarlo.
struct ChannelGuard {
    id: u32,
    _closure: Closure<dyn FnMut(JsValue)>,
}

/// Canal listo para pasarlo a Tauri y esperar a que se consuman todos sus mensajes.
struct ChannelHandle {
    id: String,
    done: js_sys::Promise,
    _guard: ChannelGuard,
}

/// Ordena los mensajes por `index`: los lotes grandes viajan por `fetch` y pueden llegar
/// después del resumen. El `end` de Tauri marca el último índice que hay que consumir.
#[derive(Default)]
struct Feed {
    next: u32,
    last: Option<u32>,
    buffered: std::collections::BTreeMap<u32, StreamEvent>,
    finished: bool,
}

impl Feed {
    fn push(&mut self, index: u32, event: StreamEvent) {
        if index < self.next {
            return;
        }
        self.buffered.insert(index, event);
    }

    fn finish(&mut self, last: u32) {
        self.last = Some(last);
    }

    /// Eventos contiguos listos para entregar, en orden.
    fn drain(&mut self) -> Vec<StreamEvent> {
        let mut ready = Vec::new();
        while let Some(event) = self.buffered.remove(&self.next) {
            ready.push(event);
            self.next = self.next.saturating_add(1);
        }
        self.finished = self.last.is_some_and(|last| self.next >= last);
        ready
    }
}

impl Drop for ChannelGuard {
    fn drop(&mut self) {
        let Ok(internals) = internals() else {
            return;
        };
        let Ok(unregister) =
            js_sys::Reflect::get(&internals, &JsValue::from_str("unregisterCallback"))
        else {
            return;
        };
        let Ok(function) = unregister.dyn_into::<js_sys::Function>() else {
            return;
        };
        let _ = function.call1(&internals, &JsValue::from_f64(f64::from(self.id)));
    }
}

/// Promesa que se resuelve pasado `ms`; red de seguridad si el canal no manda `end`.
fn deadline(ms: f64) -> js_sys::Promise {
    js_sys::Promise::new(&mut move |resolve, _reject| {
        let global = js_sys::global();
        let set_timeout = js_sys::Reflect::get(&global, &JsValue::from_str("setTimeout"))
            .ok()
            .and_then(|function| function.dyn_into::<js_sys::Function>().ok());
        match set_timeout {
            Some(set_timeout) => {
                let _ = set_timeout.call2(&global, resolve.as_ref(), &JsValue::from_f64(ms));
            }
            None => {
                let _ = resolve.call0(&JsValue::UNDEFINED);
            }
        }
    })
}

/// Espera a que el canal termine de consumir sus mensajes, sin bloquear para siempre.
///
/// 30 s cubre el `fetch` de lotes grandes (10 000 filas) sin dejar la UI colgada si el
/// `end` se pierde; la promesa no bloquea el hilo.
async fn wait_for_channel(done: &js_sys::Promise) {
    let limit = deadline(30_000.0);
    let pending = js_sys::Array::of2(done.as_ref(), limit.as_ref());
    let _ = JsFuture::from(js_sys::Promise::race(pending.as_ref())).await;
}

/// Crea un `Channel` de Tauri sin JavaScript y devuelve su identificador serializable.
fn channel<F>(mut on_event: F) -> Result<ChannelHandle, IpcError>
where
    F: FnMut(StreamEvent) + 'static,
{
    use std::cell::RefCell;
    use std::rc::Rc;

    let internals = internals()?;

    let transform = js_sys::Reflect::get(&internals, &JsValue::from_str("transformCallback"))
        .map_err(|_| IpcError::not_tauri())?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| IpcError::not_tauri())?;

    let feed = Rc::new(RefCell::new(Feed::default()));
    let resolve: Rc<RefCell<Option<js_sys::Function>>> = Rc::new(RefCell::new(None));
    let done = {
        let resolve = Rc::clone(&resolve);
        js_sys::Promise::new(&mut move |resolve_fn, _reject| {
            *resolve.borrow_mut() = Some(resolve_fn);
        })
    };

    let callback_feed = Rc::clone(&feed);
    let callback_resolve = Rc::clone(&resolve);
    let closure = Closure::<dyn FnMut(JsValue)>::new(move |value: JsValue| {
        let index = js_sys::Reflect::get(&value, &JsValue::from_str("index"))
            .ok()
            .and_then(|index| index.as_f64())
            .map(|index| index as u32);
        let end = js_sys::Reflect::get(&value, &JsValue::from_str("end"))
            .ok()
            .and_then(|end| end.as_bool())
            .unwrap_or(false);

        let (events, finished) = {
            let mut feed = callback_feed.borrow_mut();
            let mut immediate = None;
            if end {
                if let Some(index) = index {
                    feed.finish(index);
                }
            } else if let Ok(message) = js_sys::Reflect::get(&value, &JsValue::from_str("message"))
            {
                let event = serde_wasm_bindgen::from_value::<StreamEvent>(message).unwrap_or_else(
                    |error| {
                        StreamEvent::new(STREAM_DECODE_FAILED, Value::String(error.to_string()))
                    },
                );
                match index {
                    Some(index) => feed.push(index, event),
                    None => immediate = Some(event),
                }
            }
            let mut events = feed.drain();
            if let Some(event) = immediate {
                events.push(event);
            }
            (events, feed.finished)
        };

        for event in events {
            on_event(event);
        }
        if finished {
            if let Some(resolve) = callback_resolve.borrow_mut().take() {
                let _ = resolve.call0(&JsValue::UNDEFINED);
            }
        }
    });

    let id = transform
        .call1(&internals, closure.as_ref())
        .map_err(IpcError::from_js)?
        .as_f64()
        .ok_or_else(|| IpcError::new("ipc.channel", t("ipc.channel")))?;
    let id = id as u32;

    Ok(ChannelHandle {
        id: format!("__CHANNEL__:{id}"),
        done,
        _guard: ChannelGuard {
            id,
            _closure: closure,
        },
    })
}

/// Divide un script y describe su riesgo antes de ejecutarlo (F-07.8).
///
/// La UI nunca decide si un SQL es destructivo: pide esta vista previa al dominio y usa el
/// token devuelto para confirmar. `requires_typed_confirmation` exige el nombre de la conexión.
pub async fn preview_query(
    connection: String,
    database: Option<String>,
    sql: String,
) -> Result<QueryPreviewDto, IpcError> {
    invoke(
        "dispatch",
        &command(&PreviewQuery {
            connection,
            database,
            sql,
        })?,
    )
    .await
}

/// Ejecuta `query.execute` con streaming: cada evento del motor llega a `on_event`.
#[allow(clippy::too_many_arguments)]
pub async fn execute_query_stream<F>(
    request_id: String,
    connection: String,
    database: Option<String>,
    sql: String,
    max_rows: Option<u32>,
    statement_timeout_ms: Option<u32>,
    continue_on_error: bool,
    confirmation: Option<QueryConfirmationDto>,
    on_event: F,
) -> Result<(), IpcError>
where
    F: FnMut(StreamEvent) + 'static,
{
    #[cfg(feature = "demo")]
    if demo::active() {
        let message = ExecuteQuery {
            connection,
            database,
            sql,
            max_rows,
            statement_timeout_ms,
            continue_on_error,
            confirmation,
        };
        return demo::execute_stream(request_id, message, on_event).await;
    }

    let handle = channel(on_event)?;
    let request = command(&ExecuteQuery {
        connection,
        database,
        sql,
        max_rows,
        statement_timeout_ms,
        continue_on_error,
        confirmation,
    })?;

    let args = js_sys::Object::new();
    js_sys::Reflect::set(
        &args,
        &JsValue::from_str("requestId"),
        &JsValue::from_str(&request_id),
    )
    .map_err(|_| IpcError::new("ipc.encode", t("ipc.encode")))?;
    let request_value = request
        .serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(|error| IpcError::new("ipc.encode", error.to_string()))?;
    js_sys::Reflect::set(&args, &JsValue::from_str("request"), &request_value)
        .map_err(|_| IpcError::new("ipc.encode", t("ipc.encode")))?;
    js_sys::Reflect::set(
        &args,
        &JsValue::from_str("onEvent"),
        &JsValue::from_str(&handle.id),
    )
    .map_err(|_| IpcError::new("ipc.encode", t("ipc.encode")))?;

    let result = invoke_args::<Value>("dispatch_stream", &args).await;

    // Los lotes grandes viajan por `fetch`: espera al `end` para no perder mensajes en vuelo.
    // Si el comando ni siquiera arrancó, no hay canal que esperar y el error ya es definitivo.
    if result.is_ok() {
        wait_for_channel(&handle.done).await;
    }
    drop(handle);

    result.map(|_| ())
}

/// Cancela una ejecución en curso. Devuelve `false` si ya había terminado.
pub async fn cancel_query(request_id: String) -> Result<bool, IpcError> {
    let args = js_sys::Object::new();
    js_sys::Reflect::set(
        &args,
        &JsValue::from_str("requestId"),
        &JsValue::from_str(&request_id),
    )
    .map_err(|_| IpcError::new("ipc.encode", t("ipc.encode")))?;

    invoke_args("cancel", &args).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch(index: u64) -> StreamEvent {
        StreamEvent::new(
            "query.rows",
            serde_json::json!({ "index": index, "rows": [] }),
        )
    }

    fn indexes(events: &[StreamEvent]) -> Vec<u64> {
        events
            .iter()
            .filter_map(|event| event.payload["index"].as_u64())
            .collect()
    }

    #[test]
    fn f_07_1_rows_arrive_in_order_even_when_a_large_batch_is_fetched_late() {
        let mut feed = Feed::default();

        // El lote 1 llega antes que el 0; se retiene hasta poder entregarlos en orden.
        feed.push(1, batch(1));
        assert!(feed.drain().is_empty());

        // El `end` puede adelantar al lote pendiente sin cerrar el canal.
        feed.finish(3);
        assert!(feed.drain().is_empty());
        assert!(!feed.finished);

        feed.push(0, batch(0));
        assert_eq!(indexes(&feed.drain()), [0, 1]);

        feed.push(2, batch(2));
        let last = feed.drain();
        assert_eq!(indexes(&last), [2]);
        assert!(feed.finished);
    }
}
