// SPDX-License-Identifier: GPL-3.0-or-later

//! DTOs y mensajes del contexto `advisor` (F-21).
//!
//! El asesor propone; nunca ejecuta DDL. `suggestedSql` es una propuesta revisable que la UI
//! puede abrir en el editor o convertir en una migración con el wizard de F-09.

use serde::{Deserialize, Serialize};

use crate::health::MetricGapDto;
use crate::{Message, MessageKind, QueryMessage};

/// Tipo de hallazgo del asesor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKindDto {
    MissingIndex,
    UnusedIndex,
    RepeatedQuery,
    SlowQuery,
    SelectStar,
    MissingPrimaryKey,
    UnusedPredicate,
    StaleStats,
}

/// Gravedad de un hallazgo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SeverityDto {
    Info,
    Warning,
    Critical,
}

/// Confianza de un hallazgo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConfidenceDto {
    Low,
    Medium,
    High,
}

/// Origen de un hallazgo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FindingSourceDto {
    Rules,
    Ai,
}

/// Hallazgo del asesor con su evidencia y, si aplica, una propuesta de SQL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptimizationFindingDto {
    pub id: String,
    pub kind: FindingKindDto,
    pub severity: SeverityDto,
    pub confidence: ConfidenceDto,
    #[serde(default)]
    pub table: Option<String>,
    #[serde(default)]
    pub columns: Vec<String>,
    /// Evidencia legible. Sin evidencia no hay hallazgo.
    pub evidence: Vec<String>,
    /// Propuesta de SQL; nunca se ejecuta automáticamente.
    #[serde(default)]
    pub suggested_sql: Option<String>,
    pub explanation: String,
    pub source: FindingSourceDto,
}

/// Informe del asesor para una base de datos y una ventana temporal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptimizationReportDto {
    pub generated_at_unix_ms: i64,
    pub window_minutes: u32,
    /// Fuentes consultadas: `rules`, `engine-stats`, `schema`, `index-usage`…
    pub sources: Vec<String>,
    /// Métricas no disponibles, con su motivo. El informe sigue con lo que sí existe.
    #[serde(default)]
    pub unavailable: Vec<MetricGapDto>,
    pub findings: Vec<OptimizationFindingDto>,
    pub summary: String,
}

/// Ejecuta las reglas locales del asesor sobre una base de datos (F-21.2).
///
/// La IA es opt-in (`useAi`). En este paso, si se pide, el informe devuelve las reglas y declara
/// la IA como no implementada en `unavailable`; nunca llama a la red.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptimizeDatabase {
    pub connection: String,
    pub database: String,
    #[serde(default)]
    pub window_minutes: u32,
    #[serde(default)]
    pub use_ai: bool,
}

impl Message for OptimizeDatabase {
    const TYPE: &'static str = "advisor.optimize";
    const KIND: MessageKind = MessageKind::Query;
    type Output = OptimizationReportDto;
}

impl QueryMessage for OptimizeDatabase {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_21_2_optimize_is_a_query_with_a_stable_type() {
        assert_eq!(OptimizeDatabase::TYPE, "advisor.optimize");
        assert_eq!(OptimizeDatabase::KIND, MessageKind::Query);
    }

    #[test]
    fn f_21_2_report_dtos_use_camel_case_and_snake_case_kinds() {
        let finding = OptimizationFindingDto {
            id: "missing-index-orders-customer_id".to_owned(),
            kind: FindingKindDto::MissingIndex,
            severity: SeverityDto::Warning,
            confidence: ConfidenceDto::Medium,
            table: Some("public.orders".to_owned()),
            columns: vec!["customer_id".to_owned()],
            evidence: vec!["seq_scan=1200".to_owned()],
            suggested_sql: Some(
                "CREATE INDEX \"idx_orders_customer_id\" ON \"public\".\"orders\" (\"customer_id\")"
                    .to_owned(),
            ),
            explanation: "La tabla se recorre secuencialmente".to_owned(),
            source: FindingSourceDto::Rules,
        };
        let report = OptimizationReportDto {
            generated_at_unix_ms: 1_700_000_000_000,
            window_minutes: 1440,
            sources: vec!["rules".to_owned(), "schema".to_owned()],
            unavailable: vec![MetricGapDto {
                metric: "ai".to_owned(),
                reason: crate::health::MetricGapReasonDto::Unsupported,
                message: "La IA no está implementada".to_owned(),
            }],
            findings: vec![finding],
            summary: "1 hallazgo".to_owned(),
        };

        let value = serde_json::to_value(&report).expect("serializa");
        assert_eq!(
            value["generatedAtUnixMs"],
            serde_json::json!(1_700_000_000_000_i64)
        );
        assert_eq!(value["windowMinutes"], serde_json::json!(1440));
        assert_eq!(
            value["findings"][0]["kind"],
            serde_json::json!("missing_index")
        );
        assert_eq!(
            value["findings"][0]["severity"],
            serde_json::json!("warning")
        );
        assert_eq!(
            value["findings"][0]["confidence"],
            serde_json::json!("medium")
        );
        assert_eq!(value["findings"][0]["source"], serde_json::json!("rules"));
        assert_eq!(
            value["findings"][0]["suggestedSql"],
            serde_json::json!(
                "CREATE INDEX \"idx_orders_customer_id\" ON \"public\".\"orders\" (\"customer_id\")"
            )
        );
        assert_eq!(
            value["unavailable"][0]["reason"],
            serde_json::json!("unsupported")
        );
    }

    #[test]
    fn f_21_2_optimize_accepts_legacy_payloads() {
        let message: OptimizeDatabase = serde_json::from_value(serde_json::json!({
            "connection": "conn-1",
            "database": "shop"
        }))
        .expect("payload mínimo");
        assert_eq!(message.window_minutes, 0);
        assert!(!message.use_ai);
    }
}
