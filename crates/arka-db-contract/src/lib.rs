// SPDX-License-Identifier: GPL-3.0-or-later

//! Contrato IPC entre el motor Rust y la UI.
//!
//! Este crate es la única superficie que la UI conoce: mensajes CQRS (`Message`) y DTOs planos.
//! No contiene reglas de negocio ni depende de infraestructura.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub mod advisor;
pub mod assistant;
pub mod backup;
pub mod catalog;
pub mod connection;
pub mod data;
pub mod driver;
pub mod health;
pub mod history;
pub mod map;
pub mod query;
pub mod redis;
pub mod schema;

/// Versión del contrato IPC. Cambia cuando un mensaje o DTO rompe compatibilidad.
pub const CONTRACT_VERSION: &str = "0.1.0";

/// Clase CQRS de un mensaje.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageKind {
    /// Consulta: no muta, devuelve un DTO plano.
    Query,
    /// Comando: muta, devuelve `()` o un identificador.
    Command,
}

impl MessageKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Query => "query",
            Self::Command => "command",
        }
    }
}

/// Salidas admitidas para un comando: nada, el id de lo creado o un recibo de comando de la lista
/// cerrada de ADR-0018 (`DataApplyResultDto`, `MigrationOutcomeDto`, `RedisReplyDto`): el efecto de
/// esa misma mutación, que no se puede obtener con una query. `tests/cqrs.rs` bloquea nuevos recibos.
pub trait CommandOutput: Serialize + DeserializeOwned {}

impl CommandOutput for () {}
impl CommandOutput for MutationId {}

/// Identificador devuelto por un comando que crea o modifica un agregado.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MutationId(String);

impl MutationId {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for MutationId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Mensaje CQRS tipado: se registra en el bus por `TYPE` y se valida por `KIND`.
pub trait Message: Serialize + DeserializeOwned + Send + 'static {
    /// Identificador estable, p. ej. `system.ping`.
    const TYPE: &'static str;
    /// Clase CQRS del mensaje.
    const KIND: MessageKind;
    /// DTO que devuelve el handler.
    type Output: Serialize + DeserializeOwned;
}

/// Marca un [`Message`] como comando: su salida solo puede ser `()`, [`MutationId`] o un tipo que
/// implemente [`CommandOutput`] como recibo autorizado por ADR-0018.
pub trait CommandMessage: Message<Output: CommandOutput> {}

/// Marca un [`Message`] como consulta: no muta y devuelve un DTO plano.
pub trait QueryMessage: Message {}

/// Petición IPC genérica. La UI envía `kind`, `messageType` y `payload`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DispatchRequest {
    pub kind: MessageKind,
    pub message_type: String,
    #[serde(default)]
    pub payload: Value,
}

impl DispatchRequest {
    pub fn new(kind: MessageKind, message_type: impl Into<String>, payload: Value) -> Self {
        Self {
            kind,
            message_type: message_type.into(),
            payload,
        }
    }
}

/// Error serializable que cruza el IPC. El `code` es estable; el `message` es para personas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorDto {
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub details: BTreeMap<String, String>,
}

impl ErrorDto {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            details: BTreeMap::new(),
        }
    }
}

/// Evento emitido por streaming desde un handler hacia la UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamEvent {
    pub kind: String,
    pub payload: Value,
}

impl StreamEvent {
    pub fn new(kind: impl Into<String>, payload: Value) -> Self {
        Self {
            kind: kind.into(),
            payload,
        }
    }
}

/// Respuesta de `system.ping`: prueba de vida del motor y del contrato.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PingOutput {
    pub app: String,
    pub version: String,
    pub contract: String,
    pub instance_id: String,
    pub now_unix_ms: i64,
    pub implemented_engines: usize,
}
