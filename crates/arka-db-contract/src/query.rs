// SPDX-License-Identifier: GPL-3.0-or-later

//! DTOs, mensajes y eventos del contexto `query`.
//!
//! El contrato describe la superficie IPC: el comando `query.execute` y los eventos de
//! streaming que el motor emite mientras la consulta avanza. No contiene reglas de negocio.

use serde::{Deserialize, Serialize};

use crate::{CommandMessage, Message, MessageKind, MutationId};

/// Evento: la consulta arrancó y ya se conocen sus columnas.
pub const QUERY_STARTED: &str = "query.started";
/// Evento: llegó un lote de filas.
pub const QUERY_ROWS: &str = "query.rows";
/// Evento: la consulta terminó con un resumen.
pub const QUERY_FINISHED: &str = "query.finished";
/// Evento: la consulta falló.
pub const QUERY_FAILED: &str = "query.failed";

/// Clase de la sentencia, tal como la ve la UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatementKindDto {
    Select,
    Insert,
    Update,
    Delete,
    Ddl,
    Other,
}

/// Valor de una celda. Viaja sin perder precisión: decimales y fechas son texto.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "lowercase")]
pub enum CellValueDto {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Decimal(String),
    Text(String),
    Bytes(String),
    Json(String),
    Date(String),
    Time(String),
    Timestamp(String),
}

/// Metadato de una columna del resultado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnMetaDto {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
}

/// Lote de filas que llega por streaming.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RowBatchDto {
    pub index: u32,
    pub rows: Vec<Vec<CellValueDto>>,
}

/// Resumen final de una consulta.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuerySummaryDto {
    pub columns: Vec<ColumnMetaDto>,
    pub rows: u64,
    pub affected_rows: Option<u64>,
    pub duration_ms: u64,
    pub cancelled: bool,
    pub kind: StatementKindDto,
}

/// Cabecera de la consulta cuando empieza: columnas y clase de sentencia.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryStartedDto {
    pub columns: Vec<ColumnMetaDto>,
    pub kind: StatementKindDto,
}

/// Ejecuta una sentencia contra una conexión guardada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecuteQuery {
    pub connection: String,
    pub sql: String,
    #[serde(default)]
    pub max_rows: Option<u32>,
    #[serde(default)]
    pub confirm_destructive: bool,
}

impl Message for ExecuteQuery {
    const TYPE: &'static str = "query.execute";
    const KIND: MessageKind = MessageKind::Command;
    type Output = MutationId;
}

impl CommandMessage for ExecuteQuery {}
