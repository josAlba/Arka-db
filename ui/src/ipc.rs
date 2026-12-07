// SPDX-License-Identifier: GPL-3.0-or-later

//! Puente IPC con Tauri 2 desde Rust/WASM.
//!
//! Usa `window.__TAURI_INTERNALS__.invoke` mediante `js-sys`; no hay JavaScript propio ni
//! `@tauri-apps/api`. Los DTOs son los mismos tipos Rust de `arka-db-contract`.

use arka_db_contract::catalog::{CatalogSnapshotDto, ReadCatalog};
use arka_db_contract::connection::{
    ConnectionDraft, ConnectionSummaryDto, ConnectionTestDto, CreateConnection, ListConnections,
    TestConnection, UpdateAppearance,
};
use arka_db_contract::map::{ServerMapDto, ServerMapQuery};
use arka_db_contract::{DispatchRequest, ErrorDto, Message, MessageKind, MutationId, PingOutput};
use serde::de::DeserializeOwned;
use serde::Serialize as _;
use serde_json::Value;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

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
        Self::new(
            "ipc.not-tauri",
            "El motor solo está disponible dentro de la app Tauri",
        )
    }

    fn from_js(value: JsValue) -> Self {
        if let Some(message) = value.as_string() {
            return Self::new("ipc.tauri", message);
        }

        if let Ok(dto) = serde_wasm_bindgen::from_value::<ErrorDto>(value) {
            return match dto.details.get("cause") {
                Some(cause) => Self::new(dto.code, format!("{}: {cause}", dto.message)),
                None => Self::new(dto.code, dto.message),
            };
        }

        Self::new("ipc.unknown", "El motor devolvió un error inesperado")
    }
}

/// `true` dentro de la webview de Tauri; `false` al abrir `trunk serve` en un navegador.
pub fn is_tauri() -> bool {
    let Some(window) = web_sys::window() else {
        return false;
    };

    match js_sys::Reflect::get(&window, &JsValue::from_str("__TAURI_INTERNALS__")) {
        Ok(internals) => !internals.is_undefined() && !internals.is_null(),
        Err(_) => false,
    }
}

async fn invoke<T: DeserializeOwned>(
    command: &str,
    request: &DispatchRequest,
) -> Result<T, IpcError> {
    let Some(window) = web_sys::window() else {
        return Err(IpcError::new("ipc.no-window", "No hay ventana disponible"));
    };

    let internals = js_sys::Reflect::get(&window, &JsValue::from_str("__TAURI_INTERNALS__"))
        .map_err(|_| IpcError::not_tauri())?;

    if internals.is_undefined() || internals.is_null() {
        return Err(IpcError::not_tauri());
    }

    let invoke_fn = js_sys::Reflect::get(&internals, &JsValue::from_str("invoke"))
        .map_err(|_| IpcError::not_tauri())?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| IpcError::not_tauri())?;

    let args = js_sys::Object::new();
    let request_value = request
        .serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(|error| IpcError::new("ipc.encode", error.to_string()))?;
    js_sys::Reflect::set(&args, &JsValue::from_str("request"), &request_value)
        .map_err(|_| IpcError::new("ipc.encode", "No se pudo preparar la petición"))?;

    let promise = invoke_fn
        .call3(
            &internals,
            &JsValue::from_str(command),
            &args,
            &JsValue::UNDEFINED,
        )
        .map_err(IpcError::from_js)?
        .dyn_into::<js_sys::Promise>()
        .map_err(|_| IpcError::new("ipc.invoke", "El motor no devolvió una promesa"))?;

    let resolved = JsFuture::from(promise).await.map_err(IpcError::from_js)?;

    serde_wasm_bindgen::from_value(resolved)
        .map_err(|error| IpcError::new("ipc.decode", error.to_string()))
}

/// Consulta de vida del motor.
pub async fn ping() -> Result<PingOutput, IpcError> {
    let request = DispatchRequest::new(MessageKind::Query, "system.ping", Value::Null);
    invoke("dispatch", &request).await
}

pub async fn server_map() -> Result<ServerMapDto, IpcError> {
    let request = DispatchRequest::new(MessageKind::Query, ServerMapQuery::TYPE, Value::Null);
    invoke("dispatch", &request).await
}

pub async fn list_connections() -> Result<Vec<ConnectionSummaryDto>, IpcError> {
    let request = DispatchRequest::new(MessageKind::Query, ListConnections::TYPE, Value::Null);
    invoke("dispatch", &request).await
}

pub async fn catalog(connection: String) -> Result<CatalogSnapshotDto, IpcError> {
    let payload = serde_json::to_value(ReadCatalog { connection })
        .map_err(|error| IpcError::new("ipc.encode", error.to_string()))?;
    let request = DispatchRequest::new(MessageKind::Query, ReadCatalog::TYPE, payload);
    invoke("dispatch", &request).await
}

fn command<M: Message + serde::Serialize>(message: &M) -> Result<DispatchRequest, IpcError> {
    let payload = serde_json::to_value(message)
        .map_err(|error| IpcError::new("ipc.encode", error.to_string()))?;
    Ok(DispatchRequest::new(M::KIND, M::TYPE, payload))
}

pub async fn create_connection(draft: ConnectionDraft) -> Result<(), IpcError> {
    let request = command(&CreateConnection(draft))?;
    invoke::<MutationId>("dispatch", &request).await.map(|_| ())
}

pub async fn test_connection(draft: ConnectionDraft) -> Result<ConnectionTestDto, IpcError> {
    invoke("dispatch", &command(&TestConnection(draft))?).await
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

/// Envía un mensaje del contrato (consulta o comando) y devuelve su salida tipada.
pub async fn send<M: Message + serde::Serialize>(message: M) -> Result<M::Output, IpcError> {
    invoke("dispatch", &command(&message)?).await
}
