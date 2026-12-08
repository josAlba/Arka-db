// SPDX-License-Identifier: GPL-3.0-or-later

//! Motor de reglas locales del asesor (F-21.2).
//!
//! Reglas deterministas sobre el snapshot de salud, las consultas del motor y el catálogo. No
//! ejecutan DDL, no leen filas y no inventan métricas: si una fuente falta, la regla
//! correspondiente no se emite.

use std::collections::HashSet;

use crate::catalog::domain::{Database, Table, TableKind};
use crate::connections::domain::EngineKind;
use crate::health::domain::{HealthSnapshot, IndexUsage, QueryStatPage};

use super::model::{
    Confidence, Evidence, FindingKind, FindingSource, OptimizationFinding, Severity,
};

/// Una consulta se considera repetida a partir de este número de llamadas.
pub const REPEATED_CALLS: u64 = 20;
/// Una consulta se considera repetida si su tiempo medio supera este umbral.
pub const REPEATED_MEAN_MS: f64 = 500.0;
/// Una consulta es lenta si su tiempo medio supera este umbral.
pub const SLOW_MEAN_MS: f64 = 1_000.0;
/// Una consulta es lenta si su peor ejecución supera este umbral.
pub const SLOW_MAX_MS: f64 = 5_000.0;
/// Un recorrido secuencial se considera relevante a partir de este número de `seq_scan`.
pub const MISSING_INDEX_SEQ_SCANS: u64 = 1_000;

/// Reglas locales del asesor. Son puras y se pueden ejecutar sin IA ni red.
pub struct OptimizationRules;

impl OptimizationRules {
    /// Evalúa las reglas disponibles con las fuentes que sí existen.
    ///
    /// - Si `stats` está vacío, no se emiten hallazgos de consultas.
    /// - Si el snapshot no trae uso de tablas/índices, no se emiten hallazgos de índices.
    /// - Una tabla sin PK se detecta solo con el catálogo.
    pub fn evaluate(
        snapshot: &HealthSnapshot,
        stats: &QueryStatPage,
        database: &Database,
    ) -> Vec<OptimizationFinding> {
        let mut findings = Vec::new();
        findings.extend(missing_primary_keys(database));
        findings.extend(select_star(stats));
        findings.extend(repeated_queries(stats));
        findings.extend(slow_queries(stats));
        findings.extend(missing_indexes(snapshot, database));
        findings.extend(unused_indexes(snapshot, database));
        findings
    }
}

fn missing_primary_keys(database: &Database) -> Vec<OptimizationFinding> {
    let mut findings = Vec::new();
    for schema in database.schemas() {
        for table in schema.tables() {
            if table.kind() != TableKind::Table || !table.primary_key().is_empty() {
                continue;
            }
            let qualified = format!("{}.{}", schema.name(), table.name());
            let evidence = vec![
                format!("La tabla {qualified} no declara clave primaria"),
                format!("{} columnas sin clave primaria", table.columns().len()),
                "Sin clave primaria no hay identidad estable para filas ni réplicas".to_owned(),
            ];
            if let Some(finding) = build(
                format!("missing-primary-key-{}-{}", schema.name(), table.name()),
                FindingKind::MissingPrimaryKey,
                Severity::Warning,
                Confidence::High,
                Some(qualified),
                Vec::new(),
                evidence,
                None,
                "La tabla no tiene clave primaria: añade una antes de depender de ella para identificar filas.",
            ) {
                findings.push(finding);
            }
        }
    }
    findings
}

fn select_star(stats: &QueryStatPage) -> Vec<OptimizationFinding> {
    let mut findings = Vec::new();
    for stat in stats.items() {
        if !is_select_star(stat.sql_redacted()) {
            continue;
        }
        let evidence = vec![
            format!("fingerprint={}", stat.fingerprint()),
            format!("calls={}", stat.calls()),
            format!("total_ms={:.1}", stat.total_ms()),
            format!("mean_ms={:.1}", stat.mean_ms()),
            format!("max_ms={:.1}", stat.max_ms()),
        ];
        if let Some(finding) = build(
            format!("select-star-{}", stat.fingerprint()),
            FindingKind::SelectStar,
            Severity::Info,
            Confidence::High,
            None,
            Vec::new(),
            evidence,
            None,
            "La consulta selecciona todas las columnas: pide solo las necesarias para reducir E/S y estabilizar el plan.",
        ) {
            findings.push(finding);
        }
    }
    findings
}

fn repeated_queries(stats: &QueryStatPage) -> Vec<OptimizationFinding> {
    let mut findings = Vec::new();
    for stat in stats.items() {
        if stat.calls() < REPEATED_CALLS && stat.mean_ms() < REPEATED_MEAN_MS {
            continue;
        }
        let evidence = vec![
            format!("fingerprint={}", stat.fingerprint()),
            format!("calls={}", stat.calls()),
            format!("mean_ms={:.1}", stat.mean_ms()),
            format!("total_ms={:.1}", stat.total_ms()),
            format!("max_ms={:.1}", stat.max_ms()),
            format!("rows={}", stat.rows()),
        ];
        if let Some(finding) = build(
            format!("repeated-query-{}", stat.fingerprint()),
            FindingKind::RepeatedQuery,
            Severity::Warning,
            Confidence::Medium,
            None,
            Vec::new(),
            evidence,
            None,
            "La consulta se repite o consume tiempo medio alto: revisa si conviene paginar, filtrar o añadir un índice.",
        ) {
            findings.push(finding);
        }
    }
    findings
}

fn slow_queries(stats: &QueryStatPage) -> Vec<OptimizationFinding> {
    let mut findings = Vec::new();
    for stat in stats.items() {
        if stat.mean_ms() < SLOW_MEAN_MS && stat.max_ms() < SLOW_MAX_MS {
            continue;
        }
        let evidence = vec![
            format!("fingerprint={}", stat.fingerprint()),
            format!("calls={}", stat.calls()),
            format!("mean_ms={:.1}", stat.mean_ms()),
            format!("max_ms={:.1}", stat.max_ms()),
            format!("total_ms={:.1}", stat.total_ms()),
        ];
        if let Some(finding) = build(
            format!("slow-query-{}", stat.fingerprint()),
            FindingKind::SlowQuery,
            Severity::Warning,
            Confidence::High,
            None,
            Vec::new(),
            evidence,
            None,
            "La consulta supera el umbral de lentitud: revisa el plan y las columnas de filtro/orden.",
        ) {
            findings.push(finding);
        }
    }
    findings
}

fn missing_indexes(snapshot: &HealthSnapshot, database: &Database) -> Vec<OptimizationFinding> {
    let mut findings = Vec::new();
    for usage in snapshot.table_usage() {
        if usage.seq_scans() < MISSING_INDEX_SEQ_SCANS {
            continue;
        }
        let Some(table) = catalog_table(database, usage.schema(), usage.table()) else {
            continue;
        };
        if table.kind() != TableKind::Table {
            continue;
        }

        let primary_key: HashSet<&str> = table.primary_key().iter().map(String::as_str).collect();
        let covered: HashSet<&str> = usage
            .indexes()
            .iter()
            .filter_map(IndexUsage::leading_column)
            .collect();

        // Sin metadatos de índices no se puede afirmar que falte uno. Las columnas candidatas
        // salen de las FK (que Postgres/MySQL no indexan solas) y deben estar descubiertas.
        let mut candidates: Vec<&str> = table
            .foreign_keys()
            .iter()
            .flat_map(|foreign_key| foreign_key.columns())
            .map(String::as_str)
            .filter(|column| !primary_key.contains(column) && !covered.contains(column))
            .collect();
        candidates.sort_unstable();
        candidates.dedup();

        for column in candidates {
            let qualified = format!("{}.{}", usage.schema(), usage.table());
            let suggested_sql =
                create_index_sql(snapshot.engine(), usage.schema(), usage.table(), column);
            let evidence = vec![
                format!("seq_scan={}", usage.seq_scans()),
                format!("seq_tup_read={}", usage.seq_tup_read()),
                format!("filas_vivas={}", usage.live_rows()),
                format!("ningún índice existente empieza por «{column}»"),
            ];
            if let Some(finding) = build(
                format!(
                    "missing-index-{}-{}-{}",
                    usage.schema(),
                    usage.table(),
                    column
                ),
                FindingKind::MissingIndex,
                Severity::Warning,
                Confidence::Medium,
                Some(qualified),
                vec![column.to_owned()],
                evidence,
                Some(suggested_sql),
                format!(
                    "La tabla se recorre secuencialmente y las consultas filtran por «{column}» sin un índice que empiece por esa columna."
                ),
            ) {
                findings.push(finding);
            }
        }
    }
    findings
}

fn unused_indexes(snapshot: &HealthSnapshot, database: &Database) -> Vec<OptimizationFinding> {
    let mut findings = Vec::new();
    for usage in snapshot.table_usage() {
        // El snapshot puede cubrir más de una base (MySQL). Solo se informa de la base pedida.
        if catalog_table(database, usage.schema(), usage.table()).is_none() {
            continue;
        }
        for index in usage.indexes() {
            if index.scans() != 0 {
                continue;
            }
            let qualified = format!("{}.{}", usage.schema(), usage.table());
            let mut evidence = vec![
                format!("idx_scan=0 para el índice «{}»", index.name()),
                format!("tabla={qualified}"),
            ];
            if !index.columns().is_empty() {
                evidence.push(format!("columnas={}", index.columns().join(", ")));
            }
            if index.unique() {
                evidence.push(
                    "El índice es único: puede respaldar una restricción o una FK".to_owned(),
                );
            }
            if let Some(finding) = build(
                format!(
                    "unused-index-{}-{}-{}",
                    usage.schema(),
                    usage.table(),
                    index.name()
                ),
                FindingKind::UnusedIndex,
                Severity::Info,
                Confidence::Low,
                Some(qualified),
                index.columns().to_vec(),
                evidence,
                None,
                "El índice no registra uso en la ventana: revisa claves foráneas y restricciones antes de plantear eliminarlo.",
            ) {
                findings.push(finding);
            }
        }
    }
    findings
}

fn catalog_table<'a>(database: &'a Database, schema: &str, table: &str) -> Option<&'a Table> {
    database
        .schemas()
        .iter()
        .find(|candidate| candidate.name() == schema)
        .and_then(|schema| {
            schema
                .tables()
                .iter()
                .find(|candidate| candidate.name() == table)
        })
}

fn is_select_star(sql: &str) -> bool {
    let rest = sql.trim_start();
    let Some(head) = rest.get(..6) else {
        return false;
    };
    if !head.eq_ignore_ascii_case("select") {
        return false;
    }
    rest.get(6..)
        .unwrap_or_default()
        .trim_start()
        .starts_with('*')
}

fn create_index_sql(engine: EngineKind, schema: &str, table: &str, column: &str) -> String {
    let index = sanitize_index_name(table, column);
    format!(
        "CREATE INDEX {} ON {}.{} ({})",
        quote_identifier(engine, &index),
        quote_identifier(engine, schema),
        quote_identifier(engine, table),
        quote_identifier(engine, column),
    )
}

fn sanitize_index_name(table: &str, column: &str) -> String {
    let mut name = format!("idx_{table}_{column}");
    name.retain(|character| character.is_ascii_alphanumeric() || character == '_');
    name.truncate(60);
    if name.is_empty() {
        "idx_advisor".to_owned()
    } else {
        name
    }
}

fn quote_identifier(engine: EngineKind, value: &str) -> String {
    match engine {
        EngineKind::MySql | EngineKind::MariaDb => {
            format!("`{}`", value.replace('`', "``"))
        }
        EngineKind::SqlServer => format!("[{}]", value.replace(']', "]]")),
        _ => format!("\"{}\"", value.replace('"', "\"\"")),
    }
}

#[allow(clippy::too_many_arguments)]
fn build(
    id: String,
    kind: FindingKind,
    severity: Severity,
    confidence: Confidence,
    table: Option<String>,
    columns: Vec<String>,
    evidence: Vec<String>,
    suggested_sql: Option<String>,
    explanation: impl Into<String>,
) -> Option<OptimizationFinding> {
    let evidence: Vec<Evidence> = evidence
        .into_iter()
        .filter_map(|value| Evidence::new(value).ok())
        .collect();
    OptimizationFinding::new(
        id,
        kind,
        severity,
        confidence,
        table,
        columns,
        evidence,
        suggested_sql,
        explanation,
        FindingSource::Rules,
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::catalog::domain::{Column, ForeignKey, Schema, Table};
    use crate::connections::domain::ConnectionId;
    use crate::health::domain::{
        ConnectionStats, HealthStatus, QueryActivity, QueryStat, QueryStatSource, TableUsage,
    };
    use crate::shared::Timestamp;

    fn column(name: &str, ordinal: u32, primary: bool) -> Column {
        Column::new(name, ordinal, "int", false, primary, None).expect("columna")
    }

    fn table(name: &str, columns: &[&str], primary: &[&str], fks: &[(&str, &str)]) -> Table {
        let columns = columns
            .iter()
            .enumerate()
            .map(|(index, name)| {
                column(
                    name,
                    u32::try_from(index + 1).expect("ordinal"),
                    primary.contains(name),
                )
            })
            .collect();
        let primary = primary.iter().map(|name| (*name).to_owned()).collect();
        let foreign_keys = fks
            .iter()
            .map(|(column, referenced)| {
                ForeignKey::new(
                    None,
                    vec![(*column).to_owned()],
                    *referenced,
                    vec!["id".to_owned()],
                    None,
                    None,
                )
                .expect("clave foránea")
            })
            .collect();
        Table::new(name, TableKind::Table, columns, primary, foreign_keys).expect("tabla")
    }

    fn database(tables: Vec<Table>) -> Database {
        Database::new(
            "shop",
            vec![Schema::new("public", tables).expect("esquema")],
        )
        .expect("base")
    }

    fn snapshot(engine: EngineKind, usage: Vec<TableUsage>) -> HealthSnapshot {
        HealthSnapshot::new(
            ConnectionId::new("conn-1").expect("id"),
            engine,
            Timestamp::from_unix_millis(1),
            HealthStatus::Online,
            1,
            "16.1",
            None,
            ConnectionStats::default(),
            QueryActivity::default(),
            Vec::new(),
            Vec::new(),
            None,
            Vec::new(),
        )
        .expect("snapshot")
        .with_table_usage(usage)
    }

    fn stat(fingerprint: &str, sql: &str, calls: u64, mean_ms: f64, max_ms: f64) -> QueryStat {
        QueryStat::new(
            fingerprint,
            sql,
            calls,
            mean_ms * calls as f64,
            Some(mean_ms),
            max_ms,
            calls,
            None,
            Some("shop".to_owned()),
            None,
            None,
            QueryStatSource::Statements,
        )
        .expect("consulta")
    }

    fn kinds(findings: &[OptimizationFinding]) -> Vec<FindingKind> {
        findings.iter().map(OptimizationFinding::kind).collect()
    }

    #[test]
    fn f_21_2_a_table_without_primary_key_is_reported() {
        let database = database(vec![table("logs", &["message"], &[], &[])]);

        let findings = OptimizationRules::evaluate(
            &snapshot(EngineKind::Postgres, Vec::new()),
            &QueryStatPage::empty(),
            &database,
        );

        assert!(kinds(&findings).contains(&FindingKind::MissingPrimaryKey));
        let finding = findings
            .iter()
            .find(|finding| finding.kind() == FindingKind::MissingPrimaryKey)
            .expect("hallazgo");
        assert_eq!(finding.table(), Some("public.logs"));
        assert!(!finding.evidence().is_empty());
    }

    #[test]
    fn f_21_2_select_star_is_detected_case_insensitively() {
        let database = database(vec![table("orders", &["id"], &["id"], &[])]);
        let stats = QueryStatPage::new(
            vec![stat("q-1", "  select  *  from orders", 2, 10.0, 20.0)],
            1,
        );

        let findings = OptimizationRules::evaluate(
            &snapshot(EngineKind::Postgres, Vec::new()),
            &stats,
            &database,
        );

        let finding = findings
            .iter()
            .find(|finding| finding.kind() == FindingKind::SelectStar)
            .expect("select *");
        assert!(finding
            .evidence()
            .iter()
            .any(|evidence| evidence.as_str().contains("fingerprint=q-1")));
    }

    #[test]
    fn f_21_2_repeated_and_slow_queries_carry_their_metrics() {
        let database = database(vec![table("orders", &["id"], &["id"], &[])]);
        let stats = QueryStatPage::new(
            vec![stat(
                "q-2",
                "SELECT id FROM orders WHERE id = ?",
                25,
                1_200.0,
                6_000.0,
            )],
            1,
        );

        let findings = OptimizationRules::evaluate(
            &snapshot(EngineKind::Postgres, Vec::new()),
            &stats,
            &database,
        );
        let kinds = kinds(&findings);

        assert!(kinds.contains(&FindingKind::RepeatedQuery));
        assert!(kinds.contains(&FindingKind::SlowQuery));
        let repeated = findings
            .iter()
            .find(|finding| finding.kind() == FindingKind::RepeatedQuery)
            .expect("repetida");
        assert!(repeated
            .evidence()
            .iter()
            .any(|evidence| evidence.as_str() == "calls=25"));
    }

    #[test]
    fn f_21_2_missing_index_uses_seq_scans_and_an_uncovered_foreign_key() {
        let database = database(vec![
            table("customers", &["id"], &["id"], &[]),
            table(
                "orders",
                &["id", "customer_id"],
                &["id"],
                &[("customer_id", "customers")],
            ),
        ]);
        let covered = TableUsage::new(
            "public",
            "orders",
            2_400,
            90_000,
            500,
            vec![IndexUsage::new("orders_pkey", vec!["id".to_owned()], 50, true).expect("índice")],
        )
        .expect("uso");

        let findings = OptimizationRules::evaluate(
            &snapshot(EngineKind::Postgres, vec![covered]),
            &QueryStatPage::empty(),
            &database,
        );

        let finding = findings
            .iter()
            .find(|finding| finding.kind() == FindingKind::MissingIndex)
            .expect("índice candidato");
        assert_eq!(finding.columns(), &["customer_id".to_owned()]);
        let sql = finding.suggested_sql().expect("propuesta");
        assert!(sql.contains("CREATE INDEX"));
        assert!(sql.contains("\"customer_id\""));
        assert!(sql.contains("\"public\".\"orders\""));
        assert!(finding
            .evidence()
            .iter()
            .any(|evidence| evidence.as_str() == "seq_scan=2400"));
    }

    #[test]
    fn f_21_2_identifiers_are_quoted_per_dialect() {
        let database = database(vec![
            table("customers", &["id"], &["id"], &[]),
            table(
                "orders",
                &["id", "customer_id"],
                &["id"],
                &[("customer_id", "customers")],
            ),
        ]);
        let usage = TableUsage::new("public", "orders", 2_000, 1, 1, Vec::new()).expect("uso");

        let postgres = OptimizationRules::evaluate(
            &snapshot(EngineKind::Postgres, vec![usage.clone()]),
            &QueryStatPage::empty(),
            &database,
        );
        assert!(postgres
            .iter()
            .filter_map(OptimizationFinding::suggested_sql)
            .any(|sql| sql.contains('"')));

        let mysql = OptimizationRules::evaluate(
            &snapshot(EngineKind::MySql, vec![usage]),
            &QueryStatPage::empty(),
            &database,
        );
        assert!(mysql
            .iter()
            .filter_map(OptimizationFinding::suggested_sql)
            .any(|sql| sql.contains('`')));
    }

    #[test]
    fn f_21_2_unused_index_is_reported_without_suggesting_ddl() {
        let database = database(vec![table("orders", &["id"], &["id"], &[])]);
        let usage = TableUsage::new(
            "public",
            "orders",
            0,
            0,
            10,
            vec![
                IndexUsage::new("orders_old_idx", vec!["id".to_owned()], 0, false).expect("índice"),
            ],
        )
        .expect("uso");

        let findings = OptimizationRules::evaluate(
            &snapshot(EngineKind::Postgres, vec![usage]),
            &QueryStatPage::empty(),
            &database,
        );

        let finding = findings
            .iter()
            .find(|finding| finding.kind() == FindingKind::UnusedIndex)
            .expect("índice sin uso");
        assert_eq!(finding.suggested_sql(), None);
        assert!(finding
            .evidence()
            .iter()
            .any(|evidence| evidence.as_str().contains("idx_scan=0")));
    }

    #[test]
    fn f_21_2_missing_index_is_not_invented_without_usage_data() {
        let database = database(vec![table("orders", &["id", "customer_id"], &["id"], &[])]);

        let findings = OptimizationRules::evaluate(
            &snapshot(EngineKind::Postgres, Vec::new()),
            &QueryStatPage::empty(),
            &database,
        );

        assert!(findings.is_empty());
    }

    #[test]
    fn f_21_2_no_data_produces_no_findings() {
        let database = database(vec![table("orders", &["id"], &["id"], &[])]);

        let findings = OptimizationRules::evaluate(
            &snapshot(EngineKind::Postgres, Vec::new()),
            &QueryStatPage::empty(),
            &database,
        );

        assert!(findings.is_empty());
    }
}
