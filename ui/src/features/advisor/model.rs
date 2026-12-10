// SPDX-License-Identifier: GPL-3.0-or-later

//! Lógica pura del asesor de optimización (F-21): orden, resumen, etiquetas, evidencia y SQL.
//!
//! La UI no decide qué es un hallazgo ni inventa métricas: solo ordena, filtra lo que no tiene
//! evidencia y traduce los enums del contrato a texto. No conoce Tauri, la red ni el motor.

use std::collections::HashSet;

use arka_db_contract::advisor::{
    ConfidenceDto, FindingKindDto, FindingSourceDto, OptimizationFindingDto, OptimizationReportDto,
    SeverityDto,
};
use arka_db_contract::health::MetricGapDto;

use crate::features::health::model::gap_reason_label;
use crate::i18n::t;

/// Métrica del hueco que declara la IA no implementada.
pub const GAP_AI: &str = "ai";

/// Huecos que, si faltan todos, dejan el informe sin ninguna fuente de datos real.
pub const DATA_GAP_METRICS: [&str; 4] = ["health.snapshot", "catalog", "queries", "index-usage"];

/// Texto visible de un tipo de hallazgo.
pub fn kind_label(kind: FindingKindDto) -> &'static str {
    match kind {
        FindingKindDto::MissingIndex => t("advisor.kind.missing_index"),
        FindingKindDto::UnusedIndex => t("advisor.kind.unused_index"),
        FindingKindDto::RepeatedQuery => t("advisor.kind.repeated_query"),
        FindingKindDto::SlowQuery => t("advisor.kind.slow_query"),
        FindingKindDto::SelectStar => "SELECT *",
        FindingKindDto::MissingPrimaryKey => t("advisor.kind.no_pk"),
        FindingKindDto::UnusedPredicate => t("advisor.kind.unused_predicate"),
        FindingKindDto::StaleStats => t("advisor.kind.stale_stats"),
    }
}

/// Etiqueta textual de la gravedad; el color nunca es la única señal.
pub fn severity_label(severity: SeverityDto) -> &'static str {
    match severity {
        SeverityDto::Critical => t("advisor.severity.critical"),
        SeverityDto::Warning => t("advisor.severity.warning"),
        SeverityDto::Info => t("advisor.severity.info"),
    }
}

/// Símbolo decorativo (siempre acompañado de texto) de la gravedad.
pub fn severity_symbol(severity: SeverityDto) -> &'static str {
    match severity {
        SeverityDto::Critical => "✕",
        SeverityDto::Warning => "!",
        SeverityDto::Info => "i",
    }
}

/// Modificador CSS de la gravedad.
pub fn severity_class(severity: SeverityDto) -> &'static str {
    match severity {
        SeverityDto::Critical => "advisor-severity--critical",
        SeverityDto::Warning => "advisor-severity--warning",
        SeverityDto::Info => "advisor-severity--info",
    }
}

/// Orden de gravedad: de mayor a menor.
pub fn severity_rank(severity: SeverityDto) -> u8 {
    match severity {
        SeverityDto::Critical => 3,
        SeverityDto::Warning => 2,
        SeverityDto::Info => 1,
    }
}

/// Etiqueta textual de la confianza.
pub fn confidence_label(confidence: ConfidenceDto) -> &'static str {
    match confidence {
        ConfidenceDto::High => t("advisor.confidence.high"),
        ConfidenceDto::Medium => t("advisor.confidence.medium"),
        ConfidenceDto::Low => t("advisor.confidence.low"),
    }
}

/// Orden de confianza: de mayor a menor.
pub fn confidence_rank(confidence: ConfidenceDto) -> u8 {
    match confidence {
        ConfidenceDto::High => 3,
        ConfidenceDto::Medium => 2,
        ConfidenceDto::Low => 1,
    }
}

/// Origen de un hallazgo.
pub fn finding_source_label(source: FindingSourceDto) -> &'static str {
    match source {
        FindingSourceDto::Rules => t("advisor.source.rules"),
        FindingSourceDto::Ai => t("advisor.source.ai"),
    }
}

/// Etiqueta legible de una fuente o hueco declarado por el backend.
pub fn report_source_label(source: &str) -> String {
    match source {
        "rules" => t("advisor.source.rules").to_owned(),
        "health" | "health.snapshot" => t("health.title").to_owned(),
        "schema" | "catalog" => t("schema.tab.schema").to_owned(),
        "engine-stats" | "queries" => t("advisor.source.engine_stats").to_owned(),
        "index-usage" => t("advisor.source.index_usage").to_owned(),
        "ai" => t("advisor.source.ai").to_owned(),
        other => other.to_owned(),
    }
}

/// Un hallazgo solo se muestra si trae evidencia real (la regla del contrato).
pub fn has_evidence(finding: &OptimizationFindingDto) -> bool {
    finding
        .evidence
        .iter()
        .any(|evidence| !evidence.trim().is_empty())
}

/// Hallazgos visibles ordenados por gravedad y después por confianza.
///
/// Sin evidencia no hay hallazgo: se filtran antes de ordenar. El `id` desempata para que dos
/// informes idénticos se pinten siempre igual.
pub fn ordered_findings(report: &OptimizationReportDto) -> Vec<&OptimizationFindingDto> {
    let mut findings: Vec<&OptimizationFindingDto> = report
        .findings
        .iter()
        .filter(|finding| has_evidence(finding))
        .collect();
    findings.sort_by(|left, right| {
        severity_rank(right.severity)
            .cmp(&severity_rank(left.severity))
            .then_with(|| confidence_rank(right.confidence).cmp(&confidence_rank(left.confidence)))
            .then_with(|| left.id.cmp(&right.id))
    });
    findings
}

/// Resumen de las tarjetas. Solo cuenta hallazgos visibles y lo que el informe afirma.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FindingSummary {
    pub total: usize,
    pub critical: usize,
    pub warning: usize,
    pub info: usize,
    /// Tablas distintas con `seq_scan` en un hallazgo de índice ausente.
    pub seq_scan_tables: usize,
    pub unused_indexes: usize,
    pub repeated_queries: usize,
}

fn has_seq_scan(finding: &OptimizationFindingDto) -> bool {
    finding
        .evidence
        .iter()
        .any(|evidence| evidence.trim_start().starts_with("seq_scan="))
}

/// Cuenta los hallazgos visibles por gravedad y por categoría.
pub fn summarize(report: &OptimizationReportDto) -> FindingSummary {
    let mut summary = FindingSummary::default();
    let mut seq_scan_tables: HashSet<&str> = HashSet::new();

    for finding in ordered_findings(report) {
        summary.total += 1;
        match finding.severity {
            SeverityDto::Critical => summary.critical += 1,
            SeverityDto::Warning => summary.warning += 1,
            SeverityDto::Info => summary.info += 1,
        }
        match finding.kind {
            FindingKindDto::MissingIndex if has_seq_scan(finding) => {
                let table = finding.table.as_deref().unwrap_or(finding.id.as_str());
                seq_scan_tables.insert(table);
            }
            FindingKindDto::UnusedIndex => summary.unused_indexes += 1,
            FindingKindDto::RepeatedQuery => summary.repeated_queries += 1,
            _ => {}
        }
    }

    summary.seq_scan_tables = seq_scan_tables.len();
    summary
}

/// Ámbito legible de un hallazgo: tabla y columnas, sin inventar las que faltan.
pub fn table_columns(finding: &OptimizationFindingDto) -> Option<String> {
    let columns: Vec<&str> = finding
        .columns
        .iter()
        .map(String::as_str)
        .filter(|column| !column.trim().is_empty())
        .collect();
    match (finding.table.as_deref(), columns.is_empty()) {
        (Some(table), true) => Some(table.to_owned()),
        (Some(table), false) => Some(format!("{table} ({})", columns.join(", "))),
        (None, false) => Some(columns.join(", ")),
        (None, true) => None,
    }
}

/// Normaliza el SQL propuesto para mostrarlo y copiarlo: sin líneas vacías en los extremos,
/// sin espacios finales y con un único `;` final. No reescribe el contenido de la sentencia.
pub fn format_sql(sql: &str) -> String {
    let mut lines: Vec<&str> = sql.lines().map(str::trim_end).collect();
    while lines.first().is_some_and(|line| line.trim().is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    if lines.is_empty() {
        return String::new();
    }

    let text = lines.join("\n");
    let trimmed = text.trim_start().trim_end();
    if trimmed.ends_with(';') {
        trimmed.to_owned()
    } else {
        format!("{trimmed};")
    }
}

/// SQL listo para el editor o el portapapeles, si el hallazgo lo propone.
pub fn suggested_sql(finding: &OptimizationFindingDto) -> Option<String> {
    finding
        .suggested_sql
        .as_deref()
        .map(format_sql)
        .filter(|sql| !sql.is_empty())
}

/// Hueco `ai`, si el backend lo declaró al pedir el análisis con IA.
pub fn ai_gap(report: &OptimizationReportDto) -> Option<&MetricGapDto> {
    report.unavailable.iter().find(|gap| gap.metric == GAP_AI)
}

/// Aviso legible de un hueco: métrica, motivo y mensaje del motor.
pub fn gap_notice(gap: &MetricGapDto) -> String {
    format!(
        "{} · {}: {}",
        report_source_label(&gap.metric),
        gap_reason_label(gap.reason),
        gap.message
    )
}

/// `true` cuando ninguna fuente de datos real respondió (solo quedan huecos).
pub fn all_sources_unavailable(report: &OptimizationReportDto) -> bool {
    report.sources.is_empty()
        || DATA_GAP_METRICS
            .iter()
            .all(|metric| report.unavailable.iter().any(|gap| gap.metric == *metric))
}

/// Estado del cuerpo del panel según el informe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentState {
    /// Hay al menos un hallazgo con evidencia.
    Ready,
    /// El informe llegó, pero no hay hallazgos con evidencia.
    Empty,
    /// No hay ninguna fuente de datos disponible.
    Unavailable,
}

pub fn content_state(report: &OptimizationReportDto) -> ContentState {
    if report.findings.iter().any(has_evidence) {
        ContentState::Ready
    } else if all_sources_unavailable(report) {
        ContentState::Unavailable
    } else {
        ContentState::Empty
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arka_db_contract::health::MetricGapReasonDto;

    fn finding(
        id: &str,
        kind: FindingKindDto,
        severity: SeverityDto,
        confidence: ConfidenceDto,
        table: Option<&str>,
        evidence: &[&str],
        sql: Option<&str>,
    ) -> OptimizationFindingDto {
        OptimizationFindingDto {
            id: id.to_owned(),
            kind,
            severity,
            confidence,
            table: table.map(str::to_owned),
            columns: vec!["customer_id".to_owned()],
            evidence: evidence.iter().map(|value| (*value).to_owned()).collect(),
            suggested_sql: sql.map(str::to_owned),
            explanation: "Explicación del hallazgo".to_owned(),
            source: FindingSourceDto::Rules,
        }
    }

    fn report(
        findings: Vec<OptimizationFindingDto>,
        gaps: Vec<MetricGapDto>,
    ) -> OptimizationReportDto {
        OptimizationReportDto {
            generated_at_unix_ms: 1_700_000_000_000,
            window_minutes: 1_440,
            sources: vec!["rules".to_owned(), "schema".to_owned()],
            unavailable: gaps,
            findings,
            summary: "Resumen del backend".to_owned(),
        }
    }

    fn gap(metric: &str, reason: MetricGapReasonDto) -> MetricGapDto {
        MetricGapDto {
            metric: metric.to_owned(),
            reason,
            message: "motivo legible".to_owned(),
        }
    }

    #[test]
    fn f_21_3_findings_are_ordered_by_severity_then_confidence() {
        let report = report(
            vec![
                finding(
                    "info-high",
                    FindingKindDto::SelectStar,
                    SeverityDto::Info,
                    ConfidenceDto::High,
                    None,
                    &["calls=2"],
                    None,
                ),
                finding(
                    "critical-low",
                    FindingKindDto::MissingPrimaryKey,
                    SeverityDto::Critical,
                    ConfidenceDto::Low,
                    Some("public.logs"),
                    &["sin pk"],
                    None,
                ),
                finding(
                    "warning-high",
                    FindingKindDto::SlowQuery,
                    SeverityDto::Warning,
                    ConfidenceDto::High,
                    None,
                    &["mean_ms=1200"],
                    None,
                ),
                finding(
                    "critical-high",
                    FindingKindDto::MissingIndex,
                    SeverityDto::Critical,
                    ConfidenceDto::High,
                    Some("public.orders"),
                    &["seq_scan=1200"],
                    None,
                ),
                finding(
                    "sin-evidencia",
                    FindingKindDto::MissingPrimaryKey,
                    SeverityDto::Critical,
                    ConfidenceDto::High,
                    Some("public.empty"),
                    &["   "],
                    None,
                ),
            ],
            Vec::new(),
        );

        let ids: Vec<&str> = ordered_findings(&report)
            .into_iter()
            .map(|finding| finding.id.as_str())
            .collect();
        assert_eq!(
            ids,
            ["critical-high", "critical-low", "warning-high", "info-high"]
        );
    }

    #[test]
    fn f_21_3_summary_counts_only_visible_and_stated_data() {
        let data = report(
            vec![
                finding(
                    "missing-a",
                    FindingKindDto::MissingIndex,
                    SeverityDto::Warning,
                    ConfidenceDto::Medium,
                    Some("public.orders"),
                    &["seq_scan=1200", "filas_vivas=10"],
                    Some("CREATE INDEX idx ON public.orders (customer_id)"),
                ),
                finding(
                    "missing-b",
                    FindingKindDto::MissingIndex,
                    SeverityDto::Warning,
                    ConfidenceDto::Low,
                    Some("public.orders"),
                    &["seq_scan=1200"],
                    None,
                ),
                finding(
                    "unused",
                    FindingKindDto::UnusedIndex,
                    SeverityDto::Info,
                    ConfidenceDto::Low,
                    Some("public.orders"),
                    &["idx_scan=0"],
                    None,
                ),
                finding(
                    "repeated",
                    FindingKindDto::RepeatedQuery,
                    SeverityDto::Warning,
                    ConfidenceDto::Medium,
                    None,
                    &["calls=25"],
                    None,
                ),
                finding(
                    "sin-evidencia",
                    FindingKindDto::SlowQuery,
                    SeverityDto::Critical,
                    ConfidenceDto::High,
                    None,
                    &[],
                    None,
                ),
            ],
            Vec::new(),
        );

        let summary = summarize(&data);
        assert_eq!(summary.total, 4);
        assert_eq!(summary.critical, 0);
        assert_eq!(summary.warning, 3);
        assert_eq!(summary.info, 1);
        // Dos hallazgos de la misma tabla cuentan una sola tabla con seq scans.
        assert_eq!(summary.seq_scan_tables, 1);
        assert_eq!(summary.unused_indexes, 1);
        assert_eq!(summary.repeated_queries, 1);

        let empty = summarize(&report(Vec::new(), Vec::new()));
        assert_eq!(empty, FindingSummary::default());
    }

    #[test]
    fn f_21_3_labels_cover_every_contract_value() {
        let kinds = [
            FindingKindDto::MissingIndex,
            FindingKindDto::UnusedIndex,
            FindingKindDto::RepeatedQuery,
            FindingKindDto::SlowQuery,
            FindingKindDto::SelectStar,
            FindingKindDto::MissingPrimaryKey,
            FindingKindDto::UnusedPredicate,
            FindingKindDto::StaleStats,
        ];
        for kind in kinds {
            assert!(!kind_label(kind).is_empty());
        }

        assert_eq!(severity_label(SeverityDto::Critical), "Crítica");
        assert_eq!(severity_label(SeverityDto::Warning), "Aviso");
        assert_eq!(severity_label(SeverityDto::Info), "Informativa");
        assert_eq!(severity_symbol(SeverityDto::Critical), "✕");
        assert_eq!(
            severity_class(SeverityDto::Warning),
            "advisor-severity--warning"
        );
        assert!(severity_rank(SeverityDto::Critical) > severity_rank(SeverityDto::Warning));

        assert_eq!(confidence_label(ConfidenceDto::High), "Alta");
        assert_eq!(confidence_label(ConfidenceDto::Medium), "Media");
        assert_eq!(confidence_label(ConfidenceDto::Low), "Baja");
        assert!(confidence_rank(ConfidenceDto::High) > confidence_rank(ConfidenceDto::Low));

        assert_eq!(
            finding_source_label(FindingSourceDto::Rules),
            "Reglas locales"
        );
        assert_eq!(finding_source_label(FindingSourceDto::Ai), "IA");
        assert_eq!(report_source_label("rules"), "Reglas locales");
        assert_eq!(
            report_source_label("engine-stats"),
            "Estadísticas del motor"
        );
        assert_eq!(report_source_label("index-usage"), "Uso de índices");
        assert_eq!(report_source_label("desconocida"), "desconocida");
    }

    #[test]
    fn f_21_3_a_finding_without_evidence_is_never_counted_or_rendered() {
        let blank = finding(
            "blank",
            FindingKindDto::MissingIndex,
            SeverityDto::Critical,
            ConfidenceDto::High,
            None,
            &["", "   "],
            None,
        );
        assert!(!has_evidence(&blank));

        let real = finding(
            "real",
            FindingKindDto::MissingIndex,
            SeverityDto::Warning,
            ConfidenceDto::Medium,
            None,
            &["seq_scan=1200"],
            None,
        );
        assert!(has_evidence(&real));
        assert_eq!(ordered_findings(&report(vec![blank], Vec::new())).len(), 0);
    }

    #[test]
    fn f_21_3_sql_is_trimmed_and_terminated_once() {
        assert_eq!(
            format_sql("  CREATE INDEX idx ON public.orders (customer_id)  "),
            "CREATE INDEX idx ON public.orders (customer_id);"
        );
        assert_eq!(
            format_sql("CREATE INDEX idx ON t (a);"),
            "CREATE INDEX idx ON t (a);"
        );
        assert_eq!(
            format_sql("\n\n  CREATE INDEX idx\n  ON t (a)  \n\n"),
            "CREATE INDEX idx\n  ON t (a);"
        );
        assert_eq!(format_sql("   \n\t\n"), "");
        assert_eq!(format_sql("SELECT 1; SELECT 2"), "SELECT 1; SELECT 2;");

        let with_sql = finding(
            "sql",
            FindingKindDto::MissingIndex,
            SeverityDto::Warning,
            ConfidenceDto::Medium,
            None,
            &["seq_scan=1200"],
            Some("CREATE INDEX idx ON t (a)"),
        );
        assert_eq!(
            suggested_sql(&with_sql).as_deref(),
            Some("CREATE INDEX idx ON t (a);")
        );
    }

    #[test]
    fn f_21_3_gaps_become_a_warning_and_ai_is_identified() {
        let query_gap = gap("queries", MetricGapReasonDto::Permission);
        let ai = gap("ai", MetricGapReasonDto::Unsupported);
        let report = report(Vec::new(), vec![query_gap, ai.clone()]);

        assert_eq!(ai_gap(&report).map(|gap| gap.metric.as_str()), Some("ai"));
        let notice = gap_notice(&ai);
        assert!(notice.contains("IA"));
        assert!(notice.contains("no soportado"));
        assert!(notice.contains("motivo legible"));
        assert!(!notice.contains("ai"));
    }

    #[test]
    fn f_21_3_content_state_separates_ready_empty_and_unavailable() {
        let ready = report(
            vec![finding(
                "f",
                FindingKindDto::MissingPrimaryKey,
                SeverityDto::Warning,
                ConfidenceDto::High,
                Some("public.logs"),
                &["sin pk"],
                None,
            )],
            Vec::new(),
        );
        assert_eq!(content_state(&ready), ContentState::Ready);

        let empty = report(
            Vec::new(),
            vec![gap("queries", MetricGapReasonDto::Timeout)],
        );
        assert_eq!(content_state(&empty), ContentState::Empty);

        let unavailable = report(
            Vec::new(),
            DATA_GAP_METRICS
                .iter()
                .map(|metric| gap(metric, MetricGapReasonDto::Unsupported))
                .collect(),
        );
        assert!(all_sources_unavailable(&unavailable));
        assert_eq!(content_state(&unavailable), ContentState::Unavailable);
    }

    #[test]
    fn f_21_3_scope_combines_table_and_columns_without_filling_gaps() {
        let finding = finding(
            "scope",
            FindingKindDto::MissingIndex,
            SeverityDto::Warning,
            ConfidenceDto::Medium,
            Some("public.orders"),
            &["seq_scan=1200"],
            None,
        );
        assert_eq!(
            table_columns(&finding).as_deref(),
            Some("public.orders (customer_id)")
        );

        let mut no_table = finding.clone();
        no_table.table = None;
        assert_eq!(table_columns(&no_table).as_deref(), Some("customer_id"));

        let mut nothing = finding;
        nothing.table = None;
        nothing.columns.clear();
        assert_eq!(table_columns(&nothing), None);
    }
}
