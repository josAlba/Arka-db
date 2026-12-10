// SPDX-License-Identifier: GPL-3.0-or-later

//! Genera el informe del asesor para una base de datos (F-21.2).
//!
//! La query compone catálogo, salud y consultas del motor. Si una fuente falla, se declara en
//! `unavailable` y el informe sigue con lo disponible; solo la conexión o la base inexistentes
//! abortan.

use std::sync::Arc;

use arka_db_contract::advisor::{OptimizationReportDto, OptimizeDatabase};

use crate::advisor::application::report_to_dto;
use crate::advisor::domain::{
    OptimizationFinding, OptimizationReport, OptimizationRules, Severity,
};
use crate::catalog::application::CatalogReader;
use crate::catalog::domain::Database;
use crate::connections::application::{ConnectionReader, SecretReader};
use crate::connections::domain::{ConnectionId, ConnectionProfile, EngineKind};
use crate::health::application::{HealthReader, QueryStatsReader};
use crate::health::domain::{
    ConnectionStats, HealthSnapshot, HealthStatus, MetricGap, MetricGapReason, QueryActivity,
    QueryStatOrder, QueryStatPage, QueryStatsFilter,
};
use crate::shared::{AppResult, Clock, Ctx, DomainError, Handler, Timestamp};

/// Puerto de consultas del asesor sobre datos ya normalizados por `health`, `catalog` y el motor.
pub struct OptimizeDatabaseHandler {
    connections: Arc<dyn ConnectionReader>,
    secrets: Arc<dyn SecretReader>,
    catalog: Arc<dyn CatalogReader>,
    health: Arc<dyn HealthReader>,
    stats: Arc<dyn QueryStatsReader>,
    clock: Arc<dyn Clock>,
}

impl OptimizeDatabaseHandler {
    pub fn new(
        connections: Arc<dyn ConnectionReader>,
        secrets: Arc<dyn SecretReader>,
        catalog: Arc<dyn CatalogReader>,
        health: Arc<dyn HealthReader>,
        stats: Arc<dyn QueryStatsReader>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            connections,
            secrets,
            catalog,
            health,
            stats,
            clock,
        }
    }
}

#[async_trait::async_trait]
impl Handler<OptimizeDatabase> for OptimizeDatabaseHandler {
    async fn handle(
        &self,
        message: OptimizeDatabase,
        ctx: &Ctx,
    ) -> AppResult<OptimizationReportDto> {
        let connection = ConnectionId::new(message.connection)?;
        let profile = self.connections.find(&connection)?.ok_or_else(|| {
            DomainError::new(
                "advisor.connection-not-found",
                "La conexión no existe en el espacio de trabajo",
            )
            .with_detail("connection", connection.as_str())
        })?;
        let secrets = self.secrets.resolve(&profile)?;

        if message.database.trim().is_empty() {
            return Err(DomainError::new(
                "advisor.database-not-found",
                "La base de datos no existe en el catálogo de la conexión",
            )
            .with_detail("connection", connection.as_str())
            .with_detail("database", message.database));
        }

        let mut unavailable = Vec::new();
        let mut sources = vec!["rules".to_owned()];

        let snapshot = match self.health.snapshot(&profile, &secrets, ctx).await {
            Ok(snapshot) => {
                sources.push("health".to_owned());
                snapshot
            }
            Err(error) => fallback_snapshot(&profile, self.clock.now(), &error)?,
        };
        merge_gaps(&mut unavailable, snapshot.unavailable());

        let database = match self.catalog.snapshot(&profile, &secrets, ctx).await {
            Ok(catalog) => {
                let database = catalog
                    .databases()
                    .iter()
                    .find(|database| database.name() == message.database.as_str())
                    .cloned()
                    .ok_or_else(|| {
                        DomainError::new(
                            "advisor.database-not-found",
                            "La base de datos no existe en el catálogo de la conexión",
                        )
                        .with_detail("connection", connection.as_str())
                        .with_detail("database", message.database.clone())
                    })?;
                sources.push("schema".to_owned());
                database
            }
            Err(error) => {
                unavailable.push(gap_from_error("catalog", &error));
                empty_database(&message.database)?
            }
        };

        let filter = QueryStatsFilter::new(message.window_minutes, QueryStatOrder::Slowest, 500, 0);
        let stats = match self.stats.page(&profile, &secrets, &filter, ctx).await {
            Ok(page) => {
                sources.push("engine-stats".to_owned());
                page
            }
            Err(error) => {
                unavailable.push(gap_from_error("queries", &error));
                QueryStatPage::empty()
            }
        };

        if !snapshot.table_usage().is_empty() {
            sources.push("index-usage".to_owned());
        } else if !database.schemas().is_empty()
            && matches!(
                profile.engine(),
                EngineKind::Postgres | EngineKind::MySql | EngineKind::MariaDb | EngineKind::Sqlite
            )
            && !unavailable
                .iter()
                .any(|gap| gap.metric() == "health.snapshot")
        {
            unavailable.push(MetricGap::new(
                "index-usage",
                MetricGapReason::Unsupported,
                "El motor no aportó uso de tablas e índices; no se emiten hallazgos de índices",
            ));
        }

        if message.use_ai {
            unavailable.push(MetricGap::new(
                "ai",
                MetricGapReason::Unsupported,
                "La IA del asesor no está implementada en este paso; se devuelve el informe de reglas locales",
            ));
        }

        let findings = OptimizationRules::evaluate(&snapshot, &stats, &database);
        let summary = summarize(&findings);
        let report = OptimizationReport::new(
            self.clock.now(),
            filter.window_minutes(),
            sources,
            unavailable,
            findings,
            summary,
        )?;

        Ok(report_to_dto(&report))
    }
}

fn fallback_snapshot(
    profile: &ConnectionProfile,
    now: Timestamp,
    error: &DomainError,
) -> AppResult<HealthSnapshot> {
    let gap = gap_from_error("health.snapshot", error);
    HealthSnapshot::new(
        profile.id().clone(),
        profile.engine(),
        now,
        HealthStatus::Error,
        0,
        "unknown",
        None,
        ConnectionStats::default(),
        QueryActivity::default(),
        Vec::new(),
        Vec::new(),
        None,
        vec![gap],
    )
}

fn empty_database(name: &str) -> AppResult<Database> {
    Database::new(name, Vec::new()).map_err(|_| {
        DomainError::new(
            "advisor.database-not-found",
            "La base de datos no existe en el catálogo de la conexión",
        )
        .with_detail("database", name)
    })
}

fn gap_from_error(metric: &str, error: &DomainError) -> MetricGap {
    let reason = match error.details().get("reason").map(String::as_str) {
        Some("permission") => MetricGapReason::Permission,
        Some("timeout") => MetricGapReason::Timeout,
        _ => MetricGapReason::Unsupported,
    };
    MetricGap::new(metric, reason, error.message())
}

fn merge_gaps(target: &mut Vec<MetricGap>, extra: &[MetricGap]) {
    for gap in extra {
        if target
            .iter()
            .any(|existing| existing.metric() == gap.metric())
        {
            continue;
        }
        target.push(gap.clone());
    }
}

fn summarize(findings: &[OptimizationFinding]) -> String {
    if findings.is_empty() {
        return "Sin hallazgos con las fuentes disponibles".to_owned();
    }
    let mut critical = 0;
    let mut warning = 0;
    let mut info = 0;
    for finding in findings {
        match finding.severity() {
            Severity::Critical => critical += 1,
            Severity::Warning => warning += 1,
            Severity::Info => info += 1,
        }
    }
    format!(
        "{} hallazgos: {critical} críticos, {warning} avisos, {info} informativos",
        findings.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_contract::advisor::FindingKindDto;
    use arka_db_contract::Message;

    use crate::catalog::domain::{
        CatalogSnapshot, CatalogState, Column, ForeignKey, Schema, Table, TableKind,
    };
    use crate::connections::application::fakes::{FakeRepository, FakeSecrets};
    use crate::connections::application::ConnectionWriter;
    use crate::connections::domain::{ConnectionName, ConnectionSecrets, Environment, SqlitePath};
    use crate::health::domain::{QueryStat, QueryStatSource, SizeScope, SizeStat, TableUsage};

    struct FixedClock(Timestamp);
    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            self.0
        }
    }

    struct FixedCatalog(CatalogSnapshot);
    #[async_trait::async_trait]
    impl CatalogReader for FixedCatalog {
        async fn snapshot(
            &self,
            _profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            _ctx: &Ctx,
        ) -> AppResult<CatalogSnapshot> {
            Ok(self.0.clone())
        }
    }

    struct FixedHealth(HealthSnapshot);
    #[async_trait::async_trait]
    impl HealthReader for FixedHealth {
        async fn snapshot(
            &self,
            _profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            _ctx: &Ctx,
        ) -> AppResult<HealthSnapshot> {
            Ok(self.0.clone())
        }
    }

    struct FixedStats(QueryStatPage);
    #[async_trait::async_trait]
    impl QueryStatsReader for FixedStats {
        async fn page(
            &self,
            _profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            _filter: &QueryStatsFilter,
            _ctx: &Ctx,
        ) -> AppResult<QueryStatPage> {
            Ok(self.0.clone())
        }
    }

    struct UnavailableStats;
    #[async_trait::async_trait]
    impl QueryStatsReader for UnavailableStats {
        async fn page(
            &self,
            _profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            _filter: &QueryStatsFilter,
            _ctx: &Ctx,
        ) -> AppResult<QueryStatPage> {
            Err(
                DomainError::new("health.unavailable", "pg_stat_statements no está instalado")
                    .with_detail("reason", "unsupported"),
            )
        }
    }

    struct UnavailableCatalog;
    #[async_trait::async_trait]
    impl CatalogReader for UnavailableCatalog {
        async fn snapshot(
            &self,
            _profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            _ctx: &Ctx,
        ) -> AppResult<CatalogSnapshot> {
            Err(DomainError::new(
                "catalog.unavailable",
                "No se pudo introspeccionar el catálogo",
            )
            .with_detail("reason", "permission"))
        }
    }

    struct UnavailableHealth;
    #[async_trait::async_trait]
    impl HealthReader for UnavailableHealth {
        async fn snapshot(
            &self,
            _profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            _ctx: &Ctx,
        ) -> AppResult<HealthSnapshot> {
            Err(DomainError::new(
                "health.unavailable",
                "El usuario no puede leer pg_stat_activity",
            )
            .with_detail("reason", "permission"))
        }
    }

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

    fn shop_database() -> Database {
        let tables = vec![
            table("customers", &["id"], &["id"], &[]),
            // `audit_log` no declara PK a propósito.
            table("audit_log", &["id", "message"], &[], &[]),
        ];
        Database::new(
            "shop",
            vec![Schema::new("public", tables).expect("esquema")],
        )
        .expect("base")
    }

    fn catalog() -> CatalogSnapshot {
        CatalogSnapshot::new(
            ConnectionId::new("conn-1").expect("id"),
            EngineKind::Sqlite,
            "3.45.0",
            vec![shop_database()],
            Timestamp::from_unix_millis(1),
            CatalogState::Fresh,
        )
        .expect("catálogo")
    }

    fn snapshot(usage: Vec<TableUsage>) -> HealthSnapshot {
        HealthSnapshot::new(
            ConnectionId::new("conn-1").expect("id"),
            EngineKind::Sqlite,
            Timestamp::from_unix_millis(3_000),
            HealthStatus::Online,
            1,
            "3.45.0",
            None,
            ConnectionStats::default(),
            QueryActivity::default(),
            vec![SizeStat::new(SizeScope::Database, "shop", 4_096, None).expect("tamaño")],
            Vec::new(),
            None,
            Vec::new(),
        )
        .expect("snapshot")
        .with_table_usage(usage)
    }

    fn stats() -> QueryStatPage {
        let stat = QueryStat::new(
            "q-1",
            "SELECT * FROM audit_log",
            25,
            30_000.0,
            Some(1_200.0),
            6_000.0,
            25,
            None,
            Some("shop".to_owned()),
            None,
            None,
            QueryStatSource::Statements,
        )
        .expect("consulta");
        QueryStatPage::new(vec![stat], 1)
    }

    fn profile() -> ConnectionProfile {
        ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            SqlitePath::new("/tmp/shop.db").expect("ruta"),
            Environment::Dev,
        )
        .expect("perfil")
    }

    fn handler(
        stats: Arc<dyn QueryStatsReader>,
        health: Arc<dyn HealthReader>,
    ) -> (OptimizeDatabaseHandler, Arc<FakeRepository>) {
        handler_with_catalog(Arc::new(FixedCatalog(catalog())), stats, health)
    }

    fn handler_with_catalog(
        catalog: Arc<dyn CatalogReader>,
        stats: Arc<dyn QueryStatsReader>,
        health: Arc<dyn HealthReader>,
    ) -> (OptimizeDatabaseHandler, Arc<FakeRepository>) {
        let repository = Arc::new(FakeRepository::default());
        repository.save(&profile()).expect("guardar perfil");
        let handler = OptimizeDatabaseHandler::new(
            repository.clone(),
            Arc::new(FakeSecrets::default()),
            catalog,
            health,
            stats,
            Arc::new(FixedClock(Timestamp::from_unix_millis(9_000))),
        );
        (handler, repository)
    }

    fn message(use_ai: bool) -> OptimizeDatabase {
        OptimizeDatabase {
            connection: "conn-1".to_owned(),
            database: "shop".to_owned(),
            window_minutes: 1_440,
            use_ai,
        }
    }

    #[test]
    fn f_21_2_optimize_composes_rules_and_sources() {
        let usage = vec![
            TableUsage::new("public", "customers", 2_500, 50_000, 100, Vec::new()).expect("uso"),
        ];
        let (handler, repository) = handler(
            Arc::new(FixedStats(stats())),
            Arc::new(FixedHealth(snapshot(usage))),
        );

        let report = pollster::block_on(handler.handle(message(false), &Ctx::new()))
            .expect("informe válido");

        assert_eq!(report.window_minutes, 1_440);
        assert_eq!(report.generated_at_unix_ms, 9_000);
        assert!(report.sources.contains(&"rules".to_owned()));
        assert!(report.sources.contains(&"schema".to_owned()));
        assert!(report.sources.contains(&"engine-stats".to_owned()));
        assert!(report.sources.contains(&"index-usage".to_owned()));
        assert!(report
            .findings
            .iter()
            .any(|finding| finding.kind == FindingKindDto::MissingPrimaryKey));
        assert!(report
            .findings
            .iter()
            .any(|finding| finding.kind == FindingKindDto::SelectStar));
        // Es una query: no muta el espacio de trabajo.
        assert_eq!(repository.list().expect("listar").len(), 1);
    }

    #[test]
    fn f_21_2_a_failed_stats_source_keeps_the_report_and_declares_the_gap() {
        let (handler, _) = handler(
            Arc::new(UnavailableStats),
            Arc::new(FixedHealth(snapshot(Vec::new()))),
        );

        let report = pollster::block_on(handler.handle(message(false), &Ctx::new()))
            .expect("el catálogo y las reglas siguen");

        assert!(report
            .findings
            .iter()
            .any(|finding| finding.kind == FindingKindDto::MissingPrimaryKey));
        assert!(report.unavailable.iter().any(|gap| gap.metric == "queries"
            && gap.reason == arka_db_contract::health::MetricGapReasonDto::Unsupported));
        assert!(!report.sources.contains(&"engine-stats".to_owned()));
    }

    #[test]
    fn f_21_2_a_failed_catalog_source_keeps_query_rules_and_declares_the_gap() {
        let (handler, _) = handler_with_catalog(
            Arc::new(UnavailableCatalog),
            Arc::new(FixedStats(stats())),
            Arc::new(FixedHealth(snapshot(Vec::new()))),
        );

        let report = pollster::block_on(handler.handle(message(false), &Ctx::new()))
            .expect("las consultas siguen");

        // Sin catálogo no se puede afirmar que falte una PK, pero el patrón SELECT * sí.
        assert!(!report
            .findings
            .iter()
            .any(|finding| finding.kind == FindingKindDto::MissingPrimaryKey));
        assert!(report
            .findings
            .iter()
            .any(|finding| finding.kind == FindingKindDto::SelectStar));
        assert!(report.unavailable.iter().any(|gap| gap.metric == "catalog"
            && gap.reason == arka_db_contract::health::MetricGapReasonDto::Permission));
        assert!(!report.sources.contains(&"schema".to_owned()));
    }

    #[test]
    fn f_21_2_a_failed_health_source_still_produces_a_report_with_a_gap() {
        let (handler, _) = handler(
            Arc::new(FixedStats(QueryStatPage::empty())),
            Arc::new(UnavailableHealth),
        );

        let report = pollster::block_on(handler.handle(message(false), &Ctx::new()))
            .expect("el catálogo sigue disponible");

        assert!(report
            .findings
            .iter()
            .any(|finding| finding.kind == FindingKindDto::MissingPrimaryKey));
        assert!(report
            .unavailable
            .iter()
            .any(|gap| gap.metric == "health.snapshot"
                && gap.reason == arka_db_contract::health::MetricGapReasonDto::Permission));
        // No se duplica el hueco de índices cuando la salud entera falló.
        assert!(!report
            .unavailable
            .iter()
            .any(|gap| gap.metric == "index-usage"));
    }

    #[test]
    fn f_21_2_use_ai_declares_it_unavailable_without_calling_any_network() {
        let (handler, _) = handler(
            Arc::new(FixedStats(QueryStatPage::empty())),
            Arc::new(FixedHealth(snapshot(Vec::new()))),
        );

        let report = pollster::block_on(handler.handle(message(true), &Ctx::new()))
            .expect("informe de reglas");

        assert!(report.unavailable.iter().any(|gap| gap.metric == "ai"
            && gap.reason == arka_db_contract::health::MetricGapReasonDto::Unsupported));
    }

    #[test]
    fn f_21_2_unknown_connection_and_database_have_stable_codes() {
        let (handler, _) = handler(
            Arc::new(FixedStats(QueryStatPage::empty())),
            Arc::new(FixedHealth(snapshot(Vec::new()))),
        );

        let missing_connection = pollster::block_on(handler.handle(
            OptimizeDatabase {
                connection: "conn-404".to_owned(),
                database: "shop".to_owned(),
                window_minutes: 0,
                use_ai: false,
            },
            &Ctx::new(),
        ))
        .expect_err("conexión inexistente");
        assert_eq!(missing_connection.code(), "advisor.connection-not-found");

        let missing_database = pollster::block_on(handler.handle(
            OptimizeDatabase {
                connection: "conn-1".to_owned(),
                database: "missing".to_owned(),
                window_minutes: 0,
                use_ai: false,
            },
            &Ctx::new(),
        ))
        .expect_err("base inexistente");
        assert_eq!(missing_database.code(), "advisor.database-not-found");
        assert_eq!(
            missing_database
                .details()
                .get("database")
                .map(String::as_str),
            Some("missing")
        );
    }

    #[test]
    fn f_21_2_optimize_is_a_query_message() {
        assert_eq!(OptimizeDatabase::TYPE, "advisor.optimize");
        assert_eq!(OptimizeDatabase::KIND, arka_db_contract::MessageKind::Query);
    }

    #[test]
    fn f_21_2_the_handler_only_depends_on_reader_ports() {
        // Si un puerto de lectura gana métodos de escritura, este test deja de compilar.
        let connections: Arc<dyn ConnectionReader> = Arc::new(FakeRepository::default());
        let secrets: Arc<dyn SecretReader> = Arc::new(FakeSecrets::default());
        let catalog: Arc<dyn CatalogReader> = Arc::new(FixedCatalog(catalog()));
        let health: Arc<dyn HealthReader> = Arc::new(FixedHealth(snapshot(Vec::new())));
        let stats: Arc<dyn QueryStatsReader> = Arc::new(FixedStats(QueryStatPage::empty()));
        let clock: Arc<dyn Clock> = Arc::new(FixedClock(Timestamp::from_unix_millis(1)));
        let _ = OptimizeDatabaseHandler::new(connections, secrets, catalog, health, stats, clock);
    }
}
