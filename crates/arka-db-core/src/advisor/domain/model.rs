// SPDX-License-Identifier: GPL-3.0-or-later

//! Modelo del asesor de optimización (F-21.2).
//!
//! Rust puro: sin E/S, async, serde ni reloj. El asesor **propone**; nunca ejecuta DDL. Todo
//! hallazgo cita evidencia y un informe es inmutable una vez construido.

use crate::health::domain::MetricGap;
use crate::shared::{AppResult, DomainError, Timestamp};

/// Tipo de hallazgo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FindingKind {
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Severity {
    Info,
    Warning,
    Critical,
}

/// Confianza de un hallazgo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Confidence {
    Low,
    Medium,
    High,
}

/// Origen de un hallazgo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FindingSource {
    Rules,
    Ai,
}

/// Evidencia legible de un hallazgo. No puede estar vacía.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evidence(String);

impl Evidence {
    pub fn new(value: impl Into<String>) -> AppResult<Self> {
        let value = value.into();
        if value.trim().is_empty() {
            return Err(DomainError::new(
                "advisor.empty-evidence",
                "La evidencia de un hallazgo no puede estar vacía",
            ));
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Hallazgo del asesor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptimizationFinding {
    id: String,
    kind: FindingKind,
    severity: Severity,
    confidence: Confidence,
    table: Option<String>,
    columns: Vec<String>,
    evidence: Vec<Evidence>,
    suggested_sql: Option<String>,
    explanation: String,
    source: FindingSource,
}

impl OptimizationFinding {
    /// Crea un hallazgo. Sin evidencia no hay hallazgo.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: impl Into<String>,
        kind: FindingKind,
        severity: Severity,
        confidence: Confidence,
        table: Option<String>,
        columns: Vec<String>,
        evidence: Vec<Evidence>,
        suggested_sql: Option<String>,
        explanation: impl Into<String>,
        source: FindingSource,
    ) -> AppResult<Self> {
        let id = id.into();
        let explanation = explanation.into();
        if id.trim().is_empty() {
            return Err(DomainError::new(
                "advisor.invalid-finding",
                "Un hallazgo necesita un identificador estable",
            ));
        }
        if evidence.is_empty() {
            return Err(DomainError::new(
                "advisor.missing-evidence",
                "Un hallazgo sin evidencia no se muestra",
            ));
        }
        if explanation.trim().is_empty() {
            return Err(DomainError::new(
                "advisor.invalid-finding",
                "Un hallazgo necesita una explicación",
            ));
        }

        Ok(Self {
            id,
            kind,
            severity,
            confidence,
            table,
            columns,
            evidence,
            suggested_sql,
            explanation,
            source,
        })
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn kind(&self) -> FindingKind {
        self.kind
    }

    pub fn severity(&self) -> Severity {
        self.severity
    }

    pub fn confidence(&self) -> Confidence {
        self.confidence
    }

    pub fn table(&self) -> Option<&str> {
        self.table.as_deref()
    }

    pub fn columns(&self) -> &[String] {
        &self.columns
    }

    pub fn evidence(&self) -> &[Evidence] {
        &self.evidence
    }

    /// SQL propuesto. Es solo una propuesta: el asesor nunca lo ejecuta.
    pub fn suggested_sql(&self) -> Option<&str> {
        self.suggested_sql.as_deref()
    }

    pub fn explanation(&self) -> &str {
        &self.explanation
    }

    pub fn source(&self) -> FindingSource {
        self.source
    }
}

/// Informe inmutable generado por el asesor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptimizationReport {
    generated_at: Timestamp,
    window_minutes: u32,
    sources: Vec<String>,
    unavailable: Vec<MetricGap>,
    findings: Vec<OptimizationFinding>,
    summary: String,
}

impl OptimizationReport {
    pub fn new(
        generated_at: Timestamp,
        window_minutes: u32,
        sources: Vec<String>,
        unavailable: Vec<MetricGap>,
        findings: Vec<OptimizationFinding>,
        summary: impl Into<String>,
    ) -> AppResult<Self> {
        let summary = summary.into();
        if summary.trim().is_empty() {
            return Err(DomainError::new(
                "advisor.invalid-report",
                "El informe necesita un resumen",
            ));
        }
        Ok(Self {
            generated_at,
            window_minutes,
            sources,
            unavailable,
            findings,
            summary,
        })
    }

    pub fn generated_at(&self) -> Timestamp {
        self.generated_at
    }

    pub fn window_minutes(&self) -> u32 {
        self.window_minutes
    }

    pub fn sources(&self) -> &[String] {
        &self.sources
    }

    pub fn unavailable(&self) -> &[MetricGap] {
        &self.unavailable
    }

    pub fn findings(&self) -> &[OptimizationFinding] {
        &self.findings
    }

    pub fn summary(&self) -> &str {
        &self.summary
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evidence() -> Vec<Evidence> {
        vec![Evidence::new("seq_scan=1200").expect("evidencia")]
    }

    #[test]
    fn f_21_2_a_finding_without_evidence_is_rejected() {
        let error = OptimizationFinding::new(
            "f-1",
            FindingKind::MissingIndex,
            Severity::Warning,
            Confidence::Medium,
            Some("public.orders".to_owned()),
            vec!["customer_id".to_owned()],
            Vec::new(),
            None,
            "Falta un índice",
            FindingSource::Rules,
        )
        .unwrap_err();

        assert_eq!(error.code(), "advisor.missing-evidence");
    }

    #[test]
    fn f_21_2_a_finding_keeps_its_evidence_and_proposed_sql() {
        let finding = OptimizationFinding::new(
            "missing-index-orders-customer_id",
            FindingKind::MissingIndex,
            Severity::Warning,
            Confidence::Medium,
            Some("public.orders".to_owned()),
            vec!["customer_id".to_owned()],
            evidence(),
            Some("CREATE INDEX \"idx\" ON \"orders\" (\"customer_id\")".to_owned()),
            "La tabla se recorre secuencialmente",
            FindingSource::Rules,
        )
        .expect("hallazgo válido");

        assert_eq!(finding.kind(), FindingKind::MissingIndex);
        assert_eq!(finding.evidence().len(), 1);
        assert_eq!(
            finding.suggested_sql(),
            Some("CREATE INDEX \"idx\" ON \"orders\" (\"customer_id\")")
        );
        assert_eq!(finding.source(), FindingSource::Rules);
    }

    #[test]
    fn f_21_2_empty_ids_and_explanations_are_rejected() {
        let base = || {
            (
                FindingKind::SelectStar,
                Severity::Info,
                Confidence::High,
                evidence(),
            )
        };

        let (kind, severity, confidence, ev) = base();
        assert_eq!(
            OptimizationFinding::new(
                " ",
                kind,
                severity,
                confidence,
                None,
                Vec::new(),
                ev,
                None,
                "explicación",
                FindingSource::Rules,
            )
            .unwrap_err()
            .code(),
            "advisor.invalid-finding"
        );

        let (kind, severity, confidence, ev) = base();
        assert_eq!(
            OptimizationFinding::new(
                "id",
                kind,
                severity,
                confidence,
                None,
                Vec::new(),
                ev,
                None,
                " ",
                FindingSource::Rules,
            )
            .unwrap_err()
            .code(),
            "advisor.invalid-finding"
        );
    }

    #[test]
    fn f_21_2_a_report_is_immutable_and_requires_a_summary() {
        let report = OptimizationReport::new(
            Timestamp::from_unix_millis(10),
            1440,
            vec!["rules".to_owned()],
            Vec::new(),
            Vec::new(),
            "Sin hallazgos",
        )
        .expect("informe válido");
        assert_eq!(report.window_minutes(), 1440);
        assert_eq!(report.findings().len(), 0);
        assert_eq!(report.summary(), "Sin hallazgos");

        assert_eq!(
            OptimizationReport::new(
                Timestamp::from_unix_millis(10),
                0,
                Vec::new(),
                Vec::new(),
                Vec::new(),
                " ",
            )
            .unwrap_err()
            .code(),
            "advisor.invalid-report"
        );
    }
}
