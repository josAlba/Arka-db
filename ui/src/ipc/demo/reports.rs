// SPDX-License-Identifier: GPL-3.0-or-later

//! Salud, asesor, historial, auditoría, copias, drivers, ajustes y asistente sintéticos.

use arka_db_contract::advisor::{
    ConfidenceDto, FindingKindDto, FindingSourceDto, OptimizationFindingDto, OptimizationReportDto,
    OptimizeDatabase, SeverityDto,
};
use arka_db_contract::assistant::{
    AiModelDto, AssistantAnswerDto, ContextPreviewDto, RewriteSql, SettingsDto,
    SqlRewriteSuggestionDto,
};
use arka_db_contract::backup::{
    BackupArtifactDto, BackupJobDto, BackupJobKindDto, DumpFormatDto, JobStateDto,
};
use arka_db_contract::catalog::TableKindDto;
use arka_db_contract::connection::EngineKindDto;
use arka_db_contract::driver::{
    DriverDescriptorDto, DriverStatusDto, EngineCapabilitiesDto, EngineFamilyDto,
};
use arka_db_contract::health::{
    CacheStatsDto, ConnectionStatsDto, HealthSnapshotDto, HealthStatusDto, IndexUsageDto,
    LockInfoDto, MetricGapDto, MetricGapReasonDto, QueryActivityDto, QueryStatDto,
    QueryStatOrderDto, QueryStatPageDto, QueryStatSourceDto, ReadQueryStats, SizeScopeDto,
    SizeStatDto, TableUsageDto,
};
use arka_db_contract::history::{
    AuditEntryDto, AuditOutcomeDto, AuditPageDto, AuditRiskDto, HistoryPageDto,
    QueryHistoryEntryDto, QueryHistoryStateDto, SavedQueryDto,
};
use arka_db_contract::query::StatementKindDto;
use arka_db_contract::schema::{
    ChangeDetailDto, ChangeKindDto, DdlDto, DialectDto, MigrationPlanDto, MigrationStepDto,
    ObjectChangeDto, RiskDto, SchemaDiffDto, SchemaTargetDto,
};

use super::{catalog, noise, now_ms, IpcError};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

pub fn settings() -> SettingsDto {
    SettingsDto {
        display_name: "Lucía Ortega".to_owned(),
        email: "lucia.ortega@ejemplo.dev".to_owned(),
        ai_model: Some("anthropic/claude-sonnet-4.5".to_owned()),
        context_length: Some(200_000),
        has_api_key: true,
        theme: "dark".to_owned(),
        reduce_motion: false,
        density: "comfortable".to_owned(),
        language: "es".to_owned(),
        editor_font_size: 13,
        row_limit: 10_000,
        statement_timeout_ms: 30_000,
        onboarded: true,
    }
}

pub fn models() -> Vec<AiModelDto> {
    [
        (
            "anthropic/claude-sonnet-4.5",
            "Claude Sonnet 4.5",
            Some(200_000),
        ),
        (
            "anthropic/claude-haiku-4.5",
            "Claude Haiku 4.5",
            Some(200_000),
        ),
        ("openai/gpt-4.1-mini", "GPT-4.1 mini", Some(1_047_576)),
        (
            "meta-llama/llama-3.3-70b-instruct",
            "Llama 3.3 70B Instruct",
            Some(131_072),
        ),
        (
            "ollama/qwen2.5-coder:14b",
            "Qwen2.5 Coder 14B (local)",
            None,
        ),
    ]
    .into_iter()
    .map(|(id, name, context_length)| AiModelDto {
        id: id.to_owned(),
        name: name.to_owned(),
        context_length,
    })
    .collect()
}

pub fn drivers() -> Vec<DriverDescriptorDto> {
    let sql = EngineCapabilitiesDto {
        sql: true,
        schemas: true,
        multiple_databases: true,
        materialized_views: true,
        routines: true,
        triggers: true,
        sequences: true,
        user_types: true,
        explain: true,
        cancellation: true,
        transactions: true,
        returning: true,
        ddl: true,
        backup: true,
        keyspace: false,
    };
    let entry = |id: &str,
                 name: &str,
                 family,
                 protocol: &str,
                 status,
                 port: Option<u16>,
                 min: &str,
                 caps| DriverDescriptorDto {
        id: id.to_owned(),
        name: name.to_owned(),
        family,
        protocol: protocol.to_owned(),
        status,
        default_port: port,
        min_version: Some(min.to_owned()),
        transports: if port.is_some() {
            vec!["tcp".to_owned(), "ssh".to_owned(), "tls".to_owned()]
        } else {
            vec!["file".to_owned()]
        },
        auth: if port.is_some() {
            vec!["password".to_owned()]
        } else {
            Vec::new()
        },
        capabilities: caps,
    };
    use DriverStatusDto as S;
    use EngineFamilyDto as F;
    vec![
        entry(
            "postgres",
            "PostgreSQL",
            F::Relational,
            "postgres-wire",
            S::Available,
            Some(5432),
            "12",
            sql,
        ),
        entry(
            "mysql",
            "MySQL",
            F::Relational,
            "mysql-wire",
            S::Available,
            Some(3306),
            "8.0",
            EngineCapabilitiesDto {
                materialized_views: false,
                returning: false,
                user_types: false,
                ..sql
            },
        ),
        entry(
            "mariadb",
            "MariaDB",
            F::Relational,
            "mysql-wire",
            S::Available,
            Some(3306),
            "10.5",
            EngineCapabilitiesDto {
                materialized_views: false,
                user_types: false,
                ..sql
            },
        ),
        entry(
            "sqlite",
            "SQLite",
            F::File,
            "embedded",
            S::Available,
            None,
            "3.35",
            EngineCapabilitiesDto {
                multiple_databases: false,
                routines: false,
                sequences: false,
                user_types: false,
                materialized_views: false,
                ..sql
            },
        ),
        entry(
            "redis",
            "Redis",
            F::KeyValue,
            "resp",
            S::Available,
            Some(6379),
            "6.2",
            EngineCapabilitiesDto {
                keyspace: true,
                ..EngineCapabilitiesDto::default()
            },
        ),
        entry(
            "sqlserver",
            "SQL Server",
            F::Relational,
            "tds",
            S::Planned,
            Some(1433),
            "2017",
            EngineCapabilitiesDto {
                backup: false,
                ..sql
            },
        ),
        entry(
            "mongodb",
            "MongoDB",
            F::Document,
            "mongodb-wire",
            S::Planned,
            Some(27017),
            "5.0",
            EngineCapabilitiesDto {
                multiple_databases: true,
                cancellation: true,
                ..EngineCapabilitiesDto::default()
            },
        ),
        entry(
            "influxdb",
            "InfluxDB",
            F::TimeSeries,
            "http",
            S::Beta,
            Some(8086),
            "2.7",
            EngineCapabilitiesDto::default(),
        ),
    ]
}

pub fn health(connection: &str) -> Result<HealthSnapshotDto, IpcError> {
    let server = catalog::online(connection)?;
    let seed = super::rows::hash(connection);
    let relational = !matches!(server.engine, EngineKindDto::Redis | EngineKindDto::Mongodb);
    let busiest: Vec<(String, String, u64, u64)> = server
        .databases
        .iter()
        .flat_map(|db| {
            db.tables
                .iter()
                .map(move |(table, rows)| (db.schema.clone(), table, *rows))
        })
        .filter(|(_, table, _)| table.kind == TableKindDto::Table)
        .map(|(schema, table, rows)| {
            (
                schema,
                table.name.clone(),
                rows,
                table.size_bytes.unwrap_or(0),
            )
        })
        .collect();
    let mut by_size = busiest.clone();
    by_size.sort_by_key(|(_, _, _, bytes)| std::cmp::Reverse(*bytes));
    let total: u64 = busiest.iter().map(|(_, _, _, bytes)| bytes).sum();

    let mut sizes = vec![SizeStatDto {
        scope: SizeScopeDto::Database,
        name: server
            .databases
            .first()
            .map_or_else(String::new, |db| db.name.clone()),
        bytes: total,
        growth_bytes: Some((total / 180) as i64),
    }];
    sizes.extend(
        by_size
            .iter()
            .take(6)
            .map(|(schema, name, _, bytes)| SizeStatDto {
                scope: SizeScopeDto::Table,
                name: format!("{schema}.{name}"),
                bytes: *bytes,
                growth_bytes: Some((bytes / 120) as i64),
            }),
    );
    if relational {
        sizes.push(SizeStatDto {
            scope: SizeScopeDto::Index,
            name: "orders_customer_id_idx".to_owned(),
            bytes: 41_943_040,
            growth_bytes: Some(212_992),
        });
        sizes.push(SizeStatDto {
            scope: SizeScopeDto::Wal,
            name: "pg_wal".to_owned(),
            bytes: 1_073_741_824,
            growth_bytes: None,
        });
    }

    let mut unavailable = Vec::new();
    if !relational {
        unavailable.push(MetricGapDto {
            metric: "locks".to_owned(),
            reason: MetricGapReasonDto::Unsupported,
            message: "El motor no expone bloqueos por relación".to_owned(),
        });
    }
    if server.read_only {
        unavailable.push(MetricGapDto {
            metric: "table_usage".to_owned(),
            reason: MetricGapReasonDto::Permission,
            message: "El usuario de solo lectura no puede leer pg_stat_user_tables".to_owned(),
        });
    }

    Ok(HealthSnapshotDto {
        connection: server.id.to_owned(),
        engine: server.engine,
        captured_at_unix_ms: now_ms(),
        status: HealthStatusDto::Online,
        latency_ms: server.latency_ms.unwrap_or(5),
        server_version: server.version.to_owned(),
        uptime_seconds: Some(3_542_400 + seed % 86_400),
        connections: ConnectionStatsDto {
            current: 38 + seed % 40,
            max: 200,
            active: 7 + seed % 6,
            idle: 24 + seed % 20,
            idle_in_transaction: seed % 3,
            rejected: 0,
            aborted: seed % 4,
        },
        activity: QueryActivityDto {
            active: 7,
            slow: 2,
            transactions: 1_804_221,
            commits: 1_802_977,
            rollbacks: 1_244,
            deadlocks: u64::from(seed.is_multiple_of(3)),
            rows_read: 9_412_004_118,
            rows_written: 48_220_917,
        },
        sizes,
        locks: if relational {
            vec![
                LockInfoDto {
                    pid: 48_211,
                    user: Some("app".to_owned()),
                    relation: Some("public.orders".to_owned()),
                    mode: "RowExclusiveLock".to_owned(),
                    granted: true,
                    blocking_pid: None,
                    wait_ms: None,
                },
                LockInfoDto {
                    pid: 48_377,
                    user: Some("etl".to_owned()),
                    relation: Some("public.orders".to_owned()),
                    mode: "ShareLock".to_owned(),
                    granted: false,
                    blocking_pid: Some(48_211),
                    wait_ms: Some(4_210),
                },
                LockInfoDto {
                    pid: 48_402,
                    user: Some("app".to_owned()),
                    relation: Some("public.payments".to_owned()),
                    mode: "AccessShareLock".to_owned(),
                    granted: true,
                    blocking_pid: None,
                    wait_ms: None,
                },
            ]
        } else {
            Vec::new()
        },
        cache: Some(CacheStatsDto {
            hit_ratio: 0.9874,
            blocks_hit: 88_204_117_330,
            blocks_read: 1_120_441_908,
        }),
        table_usage: if relational && !server.read_only {
            by_size
                .iter()
                .take(5)
                .enumerate()
                .map(|(n, (schema, name, rows, _))| TableUsageDto {
                    schema: schema.clone(),
                    table: name.clone(),
                    seq_scans: [12, 4_812, 3, 204, 9][n % 5],
                    seq_tup_read: rows * [12, 4_812, 3, 204, 9][n % 5],
                    live_rows: *rows,
                    indexes: vec![
                        IndexUsageDto {
                            name: format!("{name}_pkey"),
                            columns: vec!["id".to_owned()],
                            scans: 18_204_117 / (n as u64 + 1),
                            unique: true,
                        },
                        IndexUsageDto {
                            name: format!("{name}_created_at_idx"),
                            columns: vec!["created_at".to_owned()],
                            scans: if n == 1 { 0 } else { 2_118 },
                            unique: false,
                        },
                    ],
                })
                .collect()
        } else {
            Vec::new()
        },
        unavailable,
    })
}

const STATEMENTS: &[(&str, u64, f64, f64, u64)] = &[
    ("SELECT o.id, o.status, o.grand_total FROM orders o WHERE o.customer_id = $1 ORDER BY o.placed_at DESC LIMIT $2", 1_204_337, 0.84, 41.2, 12_043_370),
    ("SELECT * FROM products WHERE category_id = $1 AND is_active = $2", 402_118, 3.1, 88.4, 9_650_832),
    ("UPDATE carts SET updated_at = now(), status = $1 WHERE id = $2", 920_441, 0.41, 12.0, 920_441),
    ("SELECT count(*) FROM order_items oi JOIN product_variants pv ON pv.id = oi.variant_id WHERE pv.product_id = $1", 18_204, 212.7, 1_904.3, 18_204),
    ("INSERT INTO order_status_history (order_id, from_status, to_status, changed_at) VALUES ($1, $2, $3, now())", 611_092, 0.29, 7.8, 611_092),
    ("SELECT p.*, s.quantity FROM products p JOIN stock_levels s ON s.variant_id = p.id WHERE s.warehouse_id = $1", 22_871, 48.6, 640.1, 1_143_550),
    ("SELECT * FROM audit_log WHERE entity = $1 AND entity_id = $2", 4_102, 1_240.5, 6_882.0, 32_816),
    ("DELETE FROM carts WHERE status = $1 AND updated_at < now() - interval $2", 24, 3_410.2, 5_102.9, 412_330),
    ("SELECT r.rating, count(*) FROM reviews r WHERE r.product_id = $1 GROUP BY r.rating", 88_204, 6.2, 140.4, 441_020),
    ("SELECT c.email, c.full_name FROM customers c WHERE lower(c.email) = lower($1)", 301_778, 18.9, 210.0, 301_778),
    ("UPDATE stock_levels SET reserved = reserved + $1 WHERE variant_id = $2 AND warehouse_id = $3", 140_993, 1.2, 64.7, 140_993),
    ("SELECT date_trunc($1, placed_at) AS day, sum(grand_total) FROM orders WHERE placed_at >= $2 GROUP BY 1", 1_461, 812.4, 2_904.6, 43_830),
];

pub fn query_stats(message: &ReadQueryStats) -> Result<QueryStatPageDto, IpcError> {
    let server = catalog::online(&message.connection)?;
    let now = now_ms();
    let mut items: Vec<QueryStatDto> = STATEMENTS
        .iter()
        .enumerate()
        .map(|(n, (sql, calls, mean, max, rows))| QueryStatDto {
            fingerprint: format!("{:016x}", noise(n as u64 + 77)),
            sql_redacted: (*sql).to_owned(),
            calls: *calls,
            total_ms: *calls as f64 * mean,
            mean_ms: *mean,
            max_ms: *max,
            rows: *rows,
            user: Some(if n % 4 == 3 { "etl" } else { "app" }.to_owned()),
            database: server.databases.first().map(|db| db.name.clone()),
            first_seen: Some(now - 6 * DAY - n as i64 * HOUR),
            last_seen: Some(now - (n as i64 * 7 + 1) * MINUTE),
            source: QueryStatSourceDto::Statements,
        })
        .collect();
    match message.order {
        QueryStatOrderDto::Recent => items.sort_by_key(|item| std::cmp::Reverse(item.last_seen)),
        QueryStatOrderDto::Slowest => items.sort_by(|a, b| b.mean_ms.total_cmp(&a.mean_ms)),
        QueryStatOrderDto::Frequent => items.sort_by_key(|item| std::cmp::Reverse(item.calls)),
        QueryStatOrderDto::Rows => items.sort_by_key(|item| std::cmp::Reverse(item.rows)),
    }
    let total = items.len() as u64;
    let items = items
        .into_iter()
        .skip(message.offset as usize)
        .take(message.limit.max(1) as usize)
        .collect();
    Ok(QueryStatPageDto { items, total })
}

pub fn optimize(message: &OptimizeDatabase) -> Result<OptimizationReportDto, IpcError> {
    catalog::database(&message.connection, &message.database)?;
    let finding = |id: &str,
                   kind,
                   severity,
                   confidence,
                   table: &str,
                   columns: &[&str],
                   evidence: &[&str],
                   sql: Option<&str>,
                   explanation: &str| OptimizationFindingDto {
        id: id.to_owned(),
        kind,
        severity,
        confidence,
        table: Some(table.to_owned()),
        columns: columns.iter().map(|c| (*c).to_owned()).collect(),
        evidence: evidence.iter().map(|e| (*e).to_owned()).collect(),
        suggested_sql: sql.map(str::to_owned),
        explanation: explanation.to_owned(),
        source: FindingSourceDto::Rules,
    };
    let mut unavailable = Vec::new();
    if message.use_ai {
        unavailable.push(MetricGapDto {
            metric: "ai".to_owned(),
            reason: MetricGapReasonDto::Unsupported,
            message: "El análisis con IA todavía no está disponible".to_owned(),
        });
    }
    Ok(OptimizationReportDto {
        generated_at_unix_ms: now_ms(),
        window_minutes: message.window_minutes,
        sources: vec!["pg_stat_statements".to_owned(), "pg_stat_user_indexes".to_owned(), "catálogo".to_owned()],
        unavailable,
        findings: vec![
            finding("f-1", FindingKindDto::MissingIndex, SeverityDto::Critical, ConfidenceDto::High, "audit_log", &["entity", "entity_id"],
                &["4 102 llamadas · media 1 240 ms", "Seq Scan sobre 14,8 M filas en cada ejecución"],
                Some("CREATE INDEX CONCURRENTLY audit_log_entity_idx ON public.audit_log (entity, entity_id);"),
                "La consulta filtra por entidad e id sin índice y recorre la tabla completa."),
            finding("f-2", FindingKindDto::SlowQuery, SeverityDto::Warning, ConfidenceDto::Medium, "order_items", &["variant_id"],
                &["18 204 llamadas · media 212 ms · máx 1,9 s"],
                Some("CREATE INDEX CONCURRENTLY order_items_variant_id_idx ON public.order_items (variant_id);"),
                "El JOIN con product_variants no encuentra índice por variant_id."),
            finding("f-3", FindingKindDto::UnusedIndex, SeverityDto::Info, ConfidenceDto::High, "order_status_history", &["created_at"],
                &["0 escaneos en 30 días", "212 MB en disco"],
                Some("DROP INDEX CONCURRENTLY public.order_status_history_created_at_idx;"),
                "El índice no se usa y penaliza cada INSERT del histórico."),
            finding("f-4", FindingKindDto::SelectStar, SeverityDto::Info, ConfidenceDto::Medium, "products", &[],
                &["402 118 llamadas devuelven 10 columnas; la UI usa 4"], None,
                "Seleccionar solo las columnas necesarias reduce E/S y tráfico de red."),
            finding("f-5", FindingKindDto::StaleStats, SeverityDto::Warning, ConfidenceDto::Medium, "cart_items", &[],
                &["último ANALYZE hace 19 días", "+38 % filas desde entonces"],
                Some("ANALYZE public.cart_items;"),
                "Las estadísticas desactualizadas llevan al planificador a elegir mal los JOIN."),
        ],
        summary: "5 hallazgos: 1 crítico, 2 avisos y 2 informativos. El mayor impacto está en audit_log.".to_owned(),
    })
}

/// (sql, base, duración ms, filas, tipo, error).
/// (acción, objetivo, sql, riesgo, resultado, filas).
type AuditSeed = (
    &'static str,
    &'static str,
    Option<&'static str>,
    AuditRiskDto,
    AuditOutcomeDto,
    Option<u64>,
);

type HistorySeed = (
    &'static str,
    &'static str,
    u64,
    u64,
    StatementKindDto,
    Option<&'static str>,
);

const HISTORY: &[HistorySeed] = &[
    ("pg-shop-local", "SELECT * FROM orders WHERE status = 'pending' ORDER BY placed_at DESC LIMIT 200;", 38, 200, StatementKindDto::Select, None),
    ("pg-shop-local", "SELECT c.full_name, count(o.id) AS pedidos FROM customers c JOIN orders o ON o.customer_id = c.id GROUP BY 1 ORDER BY 2 DESC LIMIT 20;", 412, 20, StatementKindDto::Select, None),
    ("pg-billing-prod", "SELECT plan_id, count(*) FROM subscriptions WHERE status = 'active' GROUP BY plan_id;", 96, 12, StatementKindDto::Select, None),
    ("pg-shop-local", "UPDATE products SET is_active = false WHERE id = 8812;", 6, 1, StatementKindDto::Update, None),
    ("mysql-crm-prod", "SELECT * FROM deals WHERE stage_id = 4 AND owner_id = 12;", 54, 87, StatementKindDto::Select, None),
    ("pg-shop-local", "SELECT * FROM order_lines LIMIT 50;", 3, 0, StatementKindDto::Select, Some("la relación «order_lines» no existe")),
    ("pg-shop-staging", "ALTER TABLE reviews ADD COLUMN verified boolean NOT NULL DEFAULT false;", 1_204, 0, StatementKindDto::Ddl, None),
    ("mssql-reporting", "SELECT TOP 100 * FROM dbo.FactSales ORDER BY DateKey DESC;", 288, 100, StatementKindDto::Select, None),
    ("sqlite-inventario", "SELECT a.nombre, sum(m.cantidad) FROM articulos a JOIN movimientos m ON m.articulo_id = a.id GROUP BY a.id;", 22, 4_812, StatementKindDto::Select, None),
    ("pg-shop-local", "DELETE FROM carts WHERE status = 'expired' AND updated_at < now() - interval '90 days';", 3_410, 41_207, StatementKindDto::Delete, None),
    ("pg-billing-prod", "SELECT * FROM invoices WHERE account_id = 48210 ORDER BY created_at DESC;", 71, 38, StatementKindDto::Select, None),
    ("pg-shop-local", "SELECT pg_sleep(30);", 12_004, 0, StatementKindDto::Select, Some("cancelada por la persona")),
    ("pg-shop-local", "INSERT INTO tags (name, slug) VALUES ('Outlet', 'outlet');", 4, 1, StatementKindDto::Insert, None),
    ("mysql-crm-prod", "SELECT c.email FROM contacts c WHERE c.company_id = 3301;", 29, 14, StatementKindDto::Select, None),
    ("pg-shop-staging", "EXPLAIN ANALYZE SELECT * FROM order_items WHERE variant_id = 1204;", 188, 6, StatementKindDto::Other, None),
];

pub fn history(connection: Option<&str>, limit: u32, offset: u32, cleared: bool) -> HistoryPageDto {
    if cleared {
        return HistoryPageDto {
            items: Vec::new(),
            total: 0,
        };
    }
    let now = now_ms();
    let items: Vec<QueryHistoryEntryDto> = HISTORY
        .iter()
        .enumerate()
        .filter(|(_, entry)| connection.is_none_or(|c| c == entry.0))
        .map(
            |(n, (conn, sql, duration, rows, kind, error))| QueryHistoryEntryDto {
                id: format!("h-{:04}", 900 - n),
                connection: (*conn).to_owned(),
                sql_redacted: (*sql).to_owned(),
                started_at_unix_ms: now - (n as i64 * 47 + 3) * MINUTE,
                duration_ms: *duration,
                rows: *rows,
                state: match error {
                    Some(e) if e.starts_with("cancelada") => QueryHistoryStateDto::Cancelled,
                    Some(_) => QueryHistoryStateDto::Error,
                    None => QueryHistoryStateDto::Ok,
                },
                error: error.map(str::to_owned),
                kind: *kind,
            },
        )
        .collect();
    let total = items.len() as u64;
    HistoryPageDto {
        items: items
            .into_iter()
            .skip(offset as usize)
            .take(limit.max(1) as usize)
            .collect(),
        total,
    }
}

pub fn saved_seed() -> Vec<SavedQueryDto> {
    let now = now_ms();
    let saved = |id: &str,
                 name: &str,
                 folder: Option<&str>,
                 conn: Option<&str>,
                 sql: &str,
                 tags: &[&str],
                 age_days: i64| SavedQueryDto {
        id: id.to_owned(),
        name: name.to_owned(),
        folder: folder.map(str::to_owned),
        connection: conn.map(str::to_owned),
        sql: sql.to_owned(),
        tags: tags.iter().map(|t| (*t).to_owned()).collect(),
        created_at_unix_ms: now - age_days * DAY,
        updated_at_unix_ms: now - age_days * DAY / 3,
    };
    vec![
        saved("s-1", "Pedidos pendientes de hoy", Some("Operaciones"), Some("pg-shop-local"), "SELECT id, customer_id, grand_total, placed_at\nFROM orders\nWHERE status = 'pending'\n  AND placed_at >= current_date\nORDER BY placed_at DESC;", &["pedidos", "diario"], 42),
        saved("s-2", "Top 20 clientes por gasto", Some("Ventas"), Some("pg-shop-local"), "SELECT c.full_name, c.email, sum(o.grand_total) AS gasto\nFROM customers c\nJOIN orders o ON o.customer_id = c.id\nGROUP BY c.id\nORDER BY gasto DESC\nLIMIT 20;", &["clientes", "ventas"], 88),
        saved("s-3", "Stock bajo por almacén", Some("Logística"), Some("pg-shop-staging"), "SELECT w.name, pv.sku, s.quantity\nFROM stock_levels s\nJOIN warehouses w ON w.id = s.warehouse_id\nJOIN product_variants pv ON pv.id = s.variant_id\nWHERE s.quantity < 5\nORDER BY s.quantity;", &["stock"], 15),
        saved("s-4", "MRR por plan", Some("Finanzas"), Some("pg-billing-prod"), "SELECT * FROM v_revenue_by_plan ORDER BY 2 DESC;", &["finanzas", "mrr"], 120),
        saved("s-5", "Valoraciones recientes", None, None, "SELECT product_id, rating, title, created_at\nFROM reviews\nORDER BY created_at DESC\nLIMIT 100;", &[], 3),
    ]
}

pub fn audit(connection: Option<&str>, limit: u32, offset: u32) -> AuditPageDto {
    let now = now_ms();
    let rows: &[AuditSeed] = &[
        ("pg-shop-local", "query.execute", Some("UPDATE products SET is_active = false WHERE id = 8812;"), AuditRiskDto::Write, AuditOutcomeDto::Success, Some(1)),
        ("pg-shop-staging", "schema.apply_migration", Some("ALTER TABLE reviews ADD COLUMN verified boolean NOT NULL DEFAULT false;"), AuditRiskDto::Write, AuditOutcomeDto::Success, None),
        ("pg-shop-local", "query.execute", Some("DELETE FROM carts WHERE status = 'expired' AND updated_at < now() - interval '90 days';"), AuditRiskDto::Destructive, AuditOutcomeDto::Success, Some(41_207)),
        ("pg-billing-prod", "connections.unlock", None, AuditRiskDto::Write, AuditOutcomeDto::Cancelled, None),
        ("pg-shop-local", "data.apply", Some("UPDATE \"public\".\"customers\" SET \"phone\" = $1 WHERE \"id\" = $2"), AuditRiskDto::Write, AuditOutcomeDto::Success, Some(1)),
        ("sqlite-inventario", "backup.dump", None, AuditRiskDto::Read, AuditOutcomeDto::Success, None),
        ("mysql-crm-prod", "query.execute", Some("DROP TABLE tmp_import;"), AuditRiskDto::Destructive, AuditOutcomeDto::Error, None),
        ("redis-sesiones-prod", "redis.command", Some("FLUSHDB"), AuditRiskDto::Destructive, AuditOutcomeDto::Error, None),
        ("pg-shop-local", "connections.create", None, AuditRiskDto::Write, AuditOutcomeDto::Success, None),
    ];
    let items: Vec<AuditEntryDto> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| connection.is_none_or(|c| c == row.0))
        .map(
            |(n, (conn, action, sql, risk, outcome, affected))| AuditEntryDto {
                id: format!("a-{:04}", 500 - n),
                connection: Some((*conn).to_owned()),
                action: (*action).to_owned(),
                sql_redacted: sql.map(str::to_owned),
                risk: *risk,
                started_at_unix_ms: now - (n as i64 * 3 + 1) * HOUR,
                duration_ms: Some(12 + noise(n as u64) % 900),
                rows: *affected,
                outcome: *outcome,
                origin: if n % 4 == 1 {
                    "ventana de consulta"
                } else {
                    "app"
                }
                .to_owned(),
            },
        )
        .collect();
    let total = items.len() as u64;
    AuditPageDto {
        items: items
            .into_iter()
            .skip(offset as usize)
            .take(limit.max(1) as usize)
            .collect(),
        total,
    }
}

pub fn backups(connection: &str) -> Result<Vec<BackupArtifactDto>, IpcError> {
    let server = catalog::server(connection)?;
    let now = now_ms();
    let (format, ext) = match server.engine {
        EngineKindDto::Postgres => (DumpFormatDto::PostgresCustom, "dump"),
        EngineKindDto::Sqlite => (DumpFormatDto::SqliteFile, "db"),
        _ => (DumpFormatDto::Sql, "sql"),
    };
    Ok([
        (1, 1_884_212_004_u64),
        (8, 1_840_117_322),
        (15, 1_791_004_883),
        (31, 1_702_771_120),
    ]
    .into_iter()
    .map(|(days, bytes)| BackupArtifactDto {
        path: format!(
            "~/Copias/arka/{}/{}-{}.{ext}",
            server.id,
            server.id,
            &super::rows::timestamp(now - days * DAY)[..10]
        ),
        format,
        bytes: if server.engine == EngineKindDto::Sqlite {
            bytes / 300
        } else {
            bytes
        },
        sha256: format!(
            "{:016x}{:016x}{:016x}{:016x}",
            noise(days as u64),
            noise(days as u64 + 1),
            noise(days as u64 + 2),
            noise(days as u64 + 3)
        ),
        created_at_unix_ms: now - days * DAY - 3 * HOUR,
    })
    .collect())
}

/// Un trabajo de copia avanza `Queued → Running → Done` con cada lectura.
pub fn backup_job(id: &str, reads: u32, connection: &str) -> BackupJobDto {
    let now = now_ms();
    let state = match reads {
        0 => JobStateDto::Queued,
        1 | 2 => JobStateDto::Running,
        _ => JobStateDto::Done,
    };
    BackupJobDto {
        id: id.to_owned(),
        kind: if id.starts_with("restore") {
            BackupJobKindDto::Restore
        } else {
            BackupJobKindDto::Dump
        },
        state,
        started_at_unix_ms: Some(now - i64::from(reads) * 1_500),
        duration_ms: (state == JobStateDto::Done).then_some(4_812),
        artifact: (state == JobStateDto::Done)
            .then(|| {
                backups(connection)
                    .ok()
                    .and_then(|list| list.into_iter().next())
            })
            .flatten(),
        error: None,
    }
}

pub fn context(connection: Option<&str>, database: Option<&str>) -> ContextPreviewDto {
    let tables = connection
        .zip(database)
        .and_then(|(c, d)| catalog::database(c, d).ok())
        .map(|(server, index)| {
            server.databases[index]
                .tables
                .iter()
                .map(|(table, _)| {
                    let columns: Vec<String> = table
                        .columns
                        .iter()
                        .map(|c| format!("{} {}", c.name, c.data_type))
                        .collect();
                    format!("{}({})", table.name, columns.join(", "))
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let included = tables.len().min(25);
    let text = tables[..included].join("\n");
    ContextPreviewDto {
        estimated_tokens: (text.len() / 4) as u32,
        text,
        tables_included: included as u32,
        tables_total: tables.len() as u32,
    }
}

pub fn answer() -> AssistantAnswerDto {
    AssistantAnswerDto {
        text: "Para ver los clientes con más pedidos este mes puedes usar:\n\n```sql\nSELECT c.full_name, count(*) AS pedidos\nFROM orders o\nJOIN customers c ON c.id = o.customer_id\nWHERE o.placed_at >= date_trunc('month', now())\nGROUP BY c.id\nORDER BY pedidos DESC\nLIMIT 10;\n```\n\nEl índice `orders_customer_id_idx` cubre el JOIN; no hace falta crear nada nuevo.".to_owned(),
        prompt_tokens: Some(3_412),
        completion_tokens: Some(118),
    }
}

pub fn rewrite(message: &RewriteSql) -> SqlRewriteSuggestionDto {
    let base = message
        .selection
        .as_deref()
        .unwrap_or(&message.current_sql)
        .trim()
        .trim_end_matches(';');
    let sql = if base.is_empty() {
        "SELECT id, email, full_name\nFROM customers\nWHERE is_active\nORDER BY created_at DESC\nLIMIT 100;".to_owned()
    } else if base.to_ascii_lowercase().contains(" limit ") {
        format!("{base};")
    } else {
        format!("{base}\nLIMIT 100;")
    };
    SqlRewriteSuggestionDto {
        sql,
        explanation: format!(
            "Propuesta para «{}»: acoto el resultado y mantengo los filtros originales.",
            message.instruction.trim()
        ),
        warnings: vec![
            "Revisa el orden: sin ORDER BY, LIMIT devuelve filas arbitrarias.".to_owned(),
        ],
        destructive: false,
        estimated_prompt_tokens: Some(2_870),
    }
}

pub fn ddl(connection: &str, database: &str, table_name: &str) -> Result<DdlDto, IpcError> {
    let (server, index) = catalog::database(connection, database)?;
    let dialect = match server.engine {
        EngineKindDto::Postgres => DialectDto::Postgres,
        EngineKindDto::Mysql => DialectDto::Mysql,
        EngineKindDto::Mariadb => DialectDto::Mariadb,
        EngineKindDto::Sqlite => DialectDto::Sqlite,
        _ => {
            return Err(IpcError::new(
                "schema.dialect-unsupported",
                "Este motor todavía no genera DDL",
            ))
        }
    };
    let db = &server.databases[index];
    let (table, _) = db.table(table_name).ok_or_else(|| {
        IpcError::new(
            "schema.table-not-found",
            format!("La tabla «{table_name}» no existe"),
        )
    })?;
    if table.kind == TableKindDto::View {
        return Err(IpcError::new(
            "schema.ddl-unsupported",
            "Las vistas todavía no generan DDL",
        ));
    }
    let q = |name: &str| {
        if dialect == DialectDto::Postgres || dialect == DialectDto::Sqlite {
            format!("\"{name}\"")
        } else {
            format!("`{name}`")
        }
    };
    let mut lines: Vec<String> = table
        .columns
        .iter()
        .map(|c| {
            let mut line = format!("    {} {}", q(&c.name), c.data_type);
            if !c.nullable {
                line.push_str(" NOT NULL");
            }
            if let Some(default) = &c.default_value {
                line.push_str(&format!(" DEFAULT {default}"));
            }
            line
        })
        .collect();
    if !table.primary_key.is_empty() {
        let pk: Vec<String> = table.primary_key.iter().map(|c| q(c)).collect();
        lines.push(format!(
            "    CONSTRAINT {} PRIMARY KEY ({})",
            q(&format!("{}_pkey", table.name)),
            pk.join(", ")
        ));
    }
    for fk in &table.foreign_keys {
        lines.push(format!(
            "    CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({})",
            q(fk.name.as_deref().unwrap_or("fk")),
            fk.columns
                .iter()
                .map(|c| q(c))
                .collect::<Vec<_>>()
                .join(", "),
            q(&fk.referenced_table),
            fk.referenced_columns
                .iter()
                .map(|c| q(c))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let qualified = if dialect == DialectDto::Postgres {
        format!("{}.{}", q(&db.schema), q(&table.name))
    } else {
        q(&table.name)
    };
    Ok(DdlDto {
        sql: format!("CREATE TABLE {qualified} (\n{}\n);", lines.join(",\n")),
        dialect,
    })
}

pub fn diff(left: SchemaTargetDto, right: SchemaTargetDto) -> SchemaDiffDto {
    let table = |name: &str| format!("{}.{}", right.schema, name);
    SchemaDiffDto {
        changes: vec![
            ObjectChangeDto {
                object: table("reviews"),
                kind: ChangeKindDto::Modified,
                details: vec![ChangeDetailDto {
                    description: "Columna `verified` añadida".to_owned(),
                    up_sql: format!("ALTER TABLE {} ADD COLUMN \"verified\" boolean NOT NULL DEFAULT false;", table("reviews")),
                    down_sql: Some(format!("ALTER TABLE {} DROP COLUMN \"verified\";", table("reviews"))),
                    risk: RiskDto::Safe,
                    impact: Vec::new(),
                    manual: false,
                }],
            },
            ObjectChangeDto {
                object: table("gift_cards"),
                kind: ChangeKindDto::Added,
                details: vec![ChangeDetailDto {
                    description: "Tabla nueva".to_owned(),
                    up_sql: format!("CREATE TABLE {} (\"id\" bigint PRIMARY KEY, \"code\" varchar(24) NOT NULL, \"balance\" numeric(12,2) NOT NULL);", table("gift_cards")),
                    down_sql: Some(format!("DROP TABLE {};", table("gift_cards"))),
                    risk: RiskDto::Safe,
                    impact: Vec::new(),
                    manual: false,
                }],
            },
            ObjectChangeDto {
                object: table("customers"),
                kind: ChangeKindDto::Modified,
                details: vec![ChangeDetailDto {
                    description: "`phone` pasa de text a varchar(20)".to_owned(),
                    up_sql: format!("ALTER TABLE {} ALTER COLUMN \"phone\" TYPE varchar(20);", table("customers")),
                    down_sql: Some(format!("ALTER TABLE {} ALTER COLUMN \"phone\" TYPE text;", table("customers"))),
                    risk: RiskDto::Warning,
                    impact: vec![table("addresses")],
                    manual: false,
                }],
            },
        ],
        risk: RiskDto::Warning,
        left,
        right,
    }
}

pub fn plan(diff: SchemaDiffDto) -> MigrationPlanDto {
    let steps: Vec<MigrationStepDto> = diff
        .changes
        .iter()
        .flat_map(|change| change.details.iter())
        .zip(1..)
        .map(|(detail, order)| MigrationStepDto {
            order,
            up_sql: detail.up_sql.clone(),
            down_sql: detail.down_sql.clone(),
            risk: detail.risk,
            impact: detail.impact.clone(),
            manual: detail.manual,
        })
        .collect();
    let script = steps
        .iter()
        .map(|s| s.up_sql.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    MigrationPlanDto {
        risk: steps.iter().map(|s| s.risk).max().unwrap_or(RiskDto::Safe),
        destructive: steps.iter().any(|s| s.risk == RiskDto::Breaking),
        target: diff.right,
        steps,
        script,
    }
}
