// SPDX-License-Identifier: GPL-3.0-or-later

use arka_db_contract::advisor::{
    ConfidenceDto, FindingKindDto, FindingSourceDto, OptimizationFindingDto, OptimizationReportDto,
    SeverityDto,
};

use crate::advisor::domain::{
    Confidence, FindingKind, FindingSource, OptimizationFinding, OptimizationReport, Severity,
};
use crate::health::application::gap_to_dto;

pub fn report_to_dto(report: &OptimizationReport) -> OptimizationReportDto {
    OptimizationReportDto {
        generated_at_unix_ms: report.generated_at().as_unix_millis(),
        window_minutes: report.window_minutes(),
        sources: report.sources().to_vec(),
        unavailable: report.unavailable().iter().map(gap_to_dto).collect(),
        findings: report.findings().iter().map(finding_to_dto).collect(),
        summary: report.summary().to_owned(),
    }
}

fn finding_to_dto(finding: &OptimizationFinding) -> OptimizationFindingDto {
    OptimizationFindingDto {
        id: finding.id().to_owned(),
        kind: kind_to_dto(finding.kind()),
        severity: severity_to_dto(finding.severity()),
        confidence: confidence_to_dto(finding.confidence()),
        table: finding.table().map(str::to_owned),
        columns: finding.columns().to_vec(),
        evidence: finding
            .evidence()
            .iter()
            .map(|evidence| evidence.as_str().to_owned())
            .collect(),
        suggested_sql: finding.suggested_sql().map(str::to_owned),
        explanation: finding.explanation().to_owned(),
        source: source_to_dto(finding.source()),
    }
}

fn kind_to_dto(kind: FindingKind) -> FindingKindDto {
    match kind {
        FindingKind::MissingIndex => FindingKindDto::MissingIndex,
        FindingKind::UnusedIndex => FindingKindDto::UnusedIndex,
        FindingKind::RepeatedQuery => FindingKindDto::RepeatedQuery,
        FindingKind::SlowQuery => FindingKindDto::SlowQuery,
        FindingKind::SelectStar => FindingKindDto::SelectStar,
        FindingKind::MissingPrimaryKey => FindingKindDto::MissingPrimaryKey,
        FindingKind::UnusedPredicate => FindingKindDto::UnusedPredicate,
        FindingKind::StaleStats => FindingKindDto::StaleStats,
    }
}

fn severity_to_dto(severity: Severity) -> SeverityDto {
    match severity {
        Severity::Info => SeverityDto::Info,
        Severity::Warning => SeverityDto::Warning,
        Severity::Critical => SeverityDto::Critical,
    }
}

fn confidence_to_dto(confidence: Confidence) -> ConfidenceDto {
    match confidence {
        Confidence::Low => ConfidenceDto::Low,
        Confidence::Medium => ConfidenceDto::Medium,
        Confidence::High => ConfidenceDto::High,
    }
}

fn source_to_dto(source: FindingSource) -> FindingSourceDto {
    match source {
        FindingSource::Rules => FindingSourceDto::Rules,
        FindingSource::Ai => FindingSourceDto::Ai,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::advisor::domain::{Evidence, OptimizationFinding};
    use crate::shared::Timestamp;

    #[test]
    fn f_21_2_report_maps_every_field_and_enum() {
        let finding = OptimizationFinding::new(
            "select-star-q-1",
            FindingKind::SelectStar,
            Severity::Info,
            Confidence::High,
            Some("public.orders".to_owned()),
            vec!["id".to_owned()],
            vec![Evidence::new("calls=2").expect("evidencia")],
            None,
            "Selecciona todas las columnas",
            FindingSource::Rules,
        )
        .expect("hallazgo");
        let report = OptimizationReport::new(
            Timestamp::from_unix_millis(1_000),
            60,
            vec!["rules".to_owned()],
            Vec::new(),
            vec![finding],
            "1 hallazgo",
        )
        .expect("informe");

        let dto = report_to_dto(&report);

        assert_eq!(dto.generated_at_unix_ms, 1_000);
        assert_eq!(dto.window_minutes, 60);
        assert_eq!(dto.sources, vec!["rules".to_owned()]);
        assert_eq!(dto.findings.len(), 1);
        assert_eq!(dto.findings[0].kind, FindingKindDto::SelectStar);
        assert_eq!(dto.findings[0].severity, SeverityDto::Info);
        assert_eq!(dto.findings[0].confidence, ConfidenceDto::High);
        assert_eq!(dto.findings[0].source, FindingSourceDto::Rules);
        assert_eq!(dto.findings[0].evidence, vec!["calls=2".to_owned()]);
    }
}
