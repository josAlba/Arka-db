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
/// Evento: cambió el estado de una fase de la línea de tiempo.
pub const QUERY_PHASE: &str = "query.phase";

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

/// Fase de la línea de tiempo de una consulta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueryPhaseDtoKind {
    Connect,
    Prepare,
    Send,
    Execute,
    FirstRow,
    Stream,
    Finish,
}

/// Estado de una fase de la línea de tiempo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueryPhaseStatusDto {
    Pending,
    Running,
    Done,
    Skipped,
    Failed,
}

/// Estado y duración de una fase de la línea de tiempo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryPhaseDto {
    pub phase: QueryPhaseDtoKind,
    pub status: QueryPhaseStatusDto,
    pub duration_ms: Option<u64>,
    pub detail: Option<String>,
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
    /// Fases completadas. El total vive en `duration_ms`, no en la suma de fases.
    #[serde(default)]
    pub phases: Vec<QueryPhaseDto>,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn summary_value(phases: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "columns": [],
            "rows": 0,
            "affectedRows": null,
            "durationMs": 12,
            "cancelled": false,
            "kind": "select",
            "phases": phases,
        })
    }

    #[test]
    fn f_07_7_phase_dtos_use_lowercase_kinds_and_camel_case_fields() {
        let phase = QueryPhaseDto {
            phase: QueryPhaseDtoKind::FirstRow,
            status: QueryPhaseStatusDto::Skipped,
            duration_ms: None,
            detail: Some("sin filas".to_owned()),
        };
        let value = serde_json::to_value(&phase).expect("serializa");

        assert_eq!(value["phase"], serde_json::json!("firstrow"));
        assert_eq!(value["status"], serde_json::json!("skipped"));
        assert!(value["durationMs"].is_null());
        assert_eq!(value["detail"], serde_json::json!("sin filas"));
    }

    #[test]
    fn f_07_7_summary_phases_default_to_empty_and_round_trip() {
        let legacy: QuerySummaryDto = serde_json::from_value(summary_value(serde_json::json!([])))
            .expect("resumen sin fases");
        assert!(legacy.phases.is_empty());

        let phase = serde_json::json!({
            "phase": "connect",
            "status": "done",
            "durationMs": 7,
            "detail": "SQLite 3.45",
        });
        let summary: QuerySummaryDto =
            serde_json::from_value(summary_value(serde_json::json!([phase]))).expect("resumen");
        assert_eq!(summary.phases.len(), 1);
        assert_eq!(summary.phases[0].phase, QueryPhaseDtoKind::Connect);
        assert_eq!(summary.phases[0].status, QueryPhaseStatusDto::Done);
        assert_eq!(summary.duration_ms, 12, "el total no es la suma de fases");
    }
}
