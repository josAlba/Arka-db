// SPDX-License-Identifier: GPL-3.0-or-later

//! DTOs, mensajes y eventos del contexto `query`.
//!
//! El contrato describe la superficie IPC: el comando `query.execute` y los eventos de
//! streaming que el motor emite mientras la consulta avanza. No contiene reglas de negocio.

use serde::{Deserialize, Serialize};

use crate::{CommandMessage, ErrorDto, Message, MessageKind, MutationId, QueryMessage};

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
/// Evento: cambió el estado de una sentencia del script (F-07.8).
pub const QUERY_STATEMENT: &str = "query.statement";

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
    /// Fuera de ±(2^53 − 1) viaja como texto: JavaScript no puede representarlo (F-07.4).
    Int(#[serde(with = "safe_int")] i64),
    /// `NaN` e infinitos viajan como texto: JSON no los admite como número.
    Float(#[serde(with = "safe_float")] f64),
    Decimal(String),
    Text(String),
    Bytes(String),
    Json(String),
    Date(String),
    Time(String),
    Timestamp(String),
}

/// Enteros que sobreviven a JSON/JavaScript sin perder precisión.
mod safe_int {
    use serde::{Deserialize, Deserializer, Serializer};

    const MAX_SAFE: i64 = 9_007_199_254_740_991;

    pub fn serialize<S: Serializer>(value: &i64, serializer: S) -> Result<S::Ok, S::Error> {
        if (-MAX_SAFE..=MAX_SAFE).contains(value) {
            serializer.serialize_i64(*value)
        } else {
            serializer.serialize_str(&value.to_string())
        }
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Wire {
        Number(i64),
        Text(String),
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
        match Wire::deserialize(deserializer)? {
            Wire::Number(value) => Ok(value),
            Wire::Text(text) => text.parse().map_err(serde::de::Error::custom),
        }
    }
}

/// Flotantes con sus valores especiales (`NaN`, `inf`, `-inf`).
mod safe_float {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
        if value.is_finite() {
            serializer.serialize_f64(*value)
        } else {
            serializer.serialize_str(&value.to_string())
        }
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Wire {
        Number(f64),
        Text(String),
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
        match Wire::deserialize(deserializer)? {
            Wire::Number(value) => Ok(value),
            Wire::Text(text) => text.parse().map_err(serde::de::Error::custom),
        }
    }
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

/// Estado de una sentencia del script (F-07.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueryStatementStateDto {
    Pending,
    Running,
    Ok,
    Error,
    Skipped,
    Cancelled,
}

/// Estado y resultado de una sentencia concreta de un script (F-07.8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryStatementDto {
    /// Índice de la sentencia dentro del script, empezando en cero.
    pub index: u32,
    /// Byte inicial del rango sobre el SQL enviado (UTF-8).
    pub start: usize,
    /// Byte final (exclusivo) del rango sobre el SQL enviado (UTF-8).
    pub end: usize,
    pub state: QueryStatementStateDto,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub rows: Option<u64>,
    #[serde(default)]
    pub affected_rows: Option<u64>,
    #[serde(default)]
    pub error: Option<ErrorDto>,
    /// `true` si había más filas y se cortó en el límite (F-07.1).
    #[serde(default)]
    pub truncated: bool,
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
    /// Estado final de cada sentencia del script (F-07.8).
    #[serde(default)]
    pub statements: Vec<QueryStatementDto>,
    /// `true` si alguna sentencia se cortó en el límite de filas (F-07.1).
    #[serde(default)]
    pub truncated: bool,
}

/// Cabecera de la consulta cuando empieza: columnas y clase de sentencia.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryStartedDto {
    pub columns: Vec<ColumnMetaDto>,
    pub kind: StatementKindDto,
}

/// Confirmación de una sentencia destructiva (F-07.8).
///
/// El token lo emite `query.preview` y está ligado a la conexión y al SQL exacto. En producción
/// además se exige la confirmación tipada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryConfirmationDto {
    pub token: String,
    #[serde(default)]
    pub typed: Option<String>,
}

/// Ejecuta un script contra una conexión guardada (F-07.8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecuteQuery {
    pub connection: String,
    /// Base de datos del espacio de trabajo. Si falta, se usa la del perfil.
    #[serde(default)]
    pub database: Option<String>,
    pub sql: String,
    /// Límite de filas por sentencia (ajuste «Límite de filas»); el núcleo lo acota a 100 000.
    #[serde(default)]
    pub max_rows: Option<u32>,
    /// Tiempo máximo por sentencia en ms (ajuste «Timeout de sentencia»); `0`/ausente = sin límite.
    #[serde(default)]
    pub statement_timeout_ms: Option<u32>,
    /// Si es `true`, un error en una sentencia no detiene las siguientes.
    #[serde(default)]
    pub continue_on_error: bool,
    /// Obligatoria solo cuando el script contiene sentencias destructivas.
    #[serde(default)]
    pub confirmation: Option<QueryConfirmationDto>,
}

impl Message for ExecuteQuery {
    const TYPE: &'static str = "query.execute";
    const KIND: MessageKind = MessageKind::Command;
    type Output = MutationId;
}

impl CommandMessage for ExecuteQuery {}

/// Vista previa de una ejecución: sentencias, riesgo y token de confirmación (F-07.8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewQuery {
    pub connection: String,
    /// Base de datos del espacio de trabajo; no cambia el riesgo, pero forma parte del contexto.
    #[serde(default)]
    pub database: Option<String>,
    pub sql: String,
}

impl Message for PreviewQuery {
    const TYPE: &'static str = "query.preview";
    const KIND: MessageKind = MessageKind::Query;
    type Output = QueryPreviewDto;
}

impl QueryMessage for PreviewQuery {}

/// Sentencia tal como la ve la UI antes de ejecutar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatementPreviewDto {
    pub index: u32,
    /// Byte inicial del rango sobre el SQL enviado (UTF-8).
    pub start: usize,
    /// Byte final (exclusivo) del rango sobre el SQL enviado (UTF-8).
    pub end: usize,
    pub kind: StatementKindDto,
    pub write: bool,
    pub destructive: bool,
}

/// Resultado de `query.preview`: divide el script y describe su riesgo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryPreviewDto {
    pub statements: Vec<StatementPreviewDto>,
    pub destructive: bool,
    pub requires_confirmation: bool,
    pub requires_typed_confirmation: bool,
    /// Token ligado a la conexión y al SQL exacto; ausente si no es destructivo.
    #[serde(default)]
    pub token: Option<String>,
    /// Validez del token en milisegundos; `0` si no se emitió.
    pub expires_in_ms: u64,
}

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
    fn f_07_4_integers_beyond_javascript_precision_travel_as_text() {
        let safe = serde_json::to_value(CellValueDto::Int(9_007_199_254_740_991)).expect("json");
        assert_eq!(safe["value"], serde_json::json!(9_007_199_254_740_991_i64));

        for value in [1_234_567_890_123_456_789, i64::MIN, i64::MAX] {
            let wire = serde_json::to_value(CellValueDto::Int(value)).expect("json");
            assert_eq!(wire["value"], serde_json::json!(value.to_string()));
            let back: CellValueDto = serde_json::from_value(wire).expect("vuelta");
            assert_eq!(back, CellValueDto::Int(value));
        }
    }

    #[test]
    fn f_07_4_special_floats_survive_the_wire() {
        let wire = serde_json::to_value(CellValueDto::Float(f64::NAN)).expect("json");
        let back: CellValueDto = serde_json::from_value(wire).expect("NaN");
        assert!(matches!(back, CellValueDto::Float(value) if value.is_nan()));
        for value in [f64::INFINITY, f64::NEG_INFINITY, 1.0, 2.5] {
            let wire = serde_json::to_value(CellValueDto::Float(value)).expect("json");
            let back: CellValueDto = serde_json::from_value(wire).expect("vuelta");
            assert_eq!(back, CellValueDto::Float(value));
        }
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
    fn f_07_8_execute_query_accepts_legacy_payloads_and_confirmation() {
        let legacy: ExecuteQuery = serde_json::from_value(serde_json::json!({
            "connection": "conn-1",
            "sql": "SELECT 1",
        }))
        .expect("payload antiguo");
        assert!(!legacy.continue_on_error);
        assert!(legacy.confirmation.is_none());

        let confirmed: ExecuteQuery = serde_json::from_value(serde_json::json!({
            "connection": "conn-1",
            "sql": "DROP TABLE customers",
            "continueOnError": true,
            "confirmation": { "token": "v1.1.abc", "typed": "Tienda" },
        }))
        .expect("payload confirmado");
        assert!(confirmed.continue_on_error);
        let confirmation = confirmed.confirmation.expect("confirmación");
        assert_eq!(confirmation.token, "v1.1.abc");
        assert_eq!(confirmation.typed.as_deref(), Some("Tienda"));
    }

    #[test]
    fn f_07_8_preview_describes_statements_and_risk() {
        let preview = QueryPreviewDto {
            statements: vec![StatementPreviewDto {
                index: 0,
                start: 0,
                end: 19,
                kind: StatementKindDto::Delete,
                write: true,
                destructive: true,
            }],
            destructive: true,
            requires_confirmation: true,
            requires_typed_confirmation: true,
            token: Some("v1.1.abc".to_owned()),
            expires_in_ms: 300_000,
        };

        let value = serde_json::to_value(&preview).expect("serializa");
        assert_eq!(value["statements"][0]["kind"], serde_json::json!("delete"));
        assert_eq!(value["statements"][0]["write"], serde_json::json!(true));
        assert_eq!(value["requiresTypedConfirmation"], serde_json::json!(true));
        assert_eq!(value["expiresInMs"], serde_json::json!(300_000));
    }

    #[test]
    fn f_07_8_statement_dto_round_trips_and_defaults_optional_results() {
        let statement: QueryStatementDto = serde_json::from_value(serde_json::json!({
            "index": 1,
            "start": 10,
            "end": 25,
            "state": "error",
            "error": { "code": "pg.syntax-error", "message": "no compila" },
        }))
        .expect("sentencia");

        assert_eq!(statement.index, 1);
        assert_eq!(statement.state, QueryStatementStateDto::Error);
        assert_eq!(statement.duration_ms, None);
        assert_eq!(statement.rows, None);
        assert_eq!(statement.affected_rows, None);
        assert_eq!(
            statement.error.as_ref().map(|error| error.code.as_str()),
            Some("pg.syntax-error")
        );
    }

    #[test]
    fn f_07_7_summary_phases_default_to_empty_and_round_trip() {
        let legacy: QuerySummaryDto = serde_json::from_value(summary_value(serde_json::json!([])))
            .expect("resumen sin fases");
        assert!(legacy.phases.is_empty());
        assert!(legacy.statements.is_empty());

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
