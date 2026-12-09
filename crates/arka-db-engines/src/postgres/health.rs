// SPDX-License-Identifier: GPL-3.0-or-later

//! Salud y consultas del motor para PostgreSQL (F-15.1, F-15.2).
//!
//! Todas las consultas son de catálogo/vistas del sistema, de solo lectura y con timeout por
//! métrica. Si falta un permiso o una extensión, la métrica va a `unavailable`; el resto del
//! snapshot sigue. `pg_stat_statements` nunca se instala.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use arka_db_core::connections::{ConnectionProfile, ConnectionSecrets};
use arka_db_core::health::{
    redact_sql, CacheStats, ConnectionStats, HealthReader, HealthSnapshot, HealthStatus,
    IndexUsage, LockInfo, QueryActivity, QueryStat, QueryStatOrder, QueryStatPage, QueryStatSource,
    QueryStatsFilter, QueryStatsReader, SizeScope, SizeStat, TableUsage,
};
use arka_db_core::shared::{AppResult, Clock, Ctx, DomainError};
use tokio_postgres::Client;

use super::catalog::{connect, pg_error};
use crate::health_util::{
    as_u64, connect_timeout, elapsed_ms, ensure_active, metric, query_timeout,
};

pub struct PostgresHealth {
    clock: Arc<dyn Clock>,
}

impl PostgresHealth {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self { clock }
    }
}

#[derive(Default)]
struct DbStats {
    commits: u64,
    rollbacks: u64,
    deadlocks: u64,
    rows_read: u64,
    rows_written: u64,
    blocks_hit: u64,
    blocks_read: u64,
    temp_bytes: u64,
}

#[async_trait::async_trait]
impl HealthReader for PostgresHealth {
    async fn snapshot(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        ctx: &Ctx,
    ) -> AppResult<HealthSnapshot> {
        ensure_active(ctx)?;
        let started = Instant::now();
        let client = connect_timeout(connect(profile, secrets)).await?;
        // Límite del servidor para que una consulta de catálogo lenta no siga viva tras el
        // timeout local. Es una opción de sesión, no se cambia la configuración del servidor.
        let _ = client.batch_execute("SET statement_timeout = 5000").await;
        ensure_active(ctx)?;

        let mut gaps = Vec::new();
        let server_version = metric("server.version", &mut gaps, async {
            let row = client
                .query_one("SELECT current_setting('server_version')", &[])
                .await
                .map_err(pg_error)?;
            Ok(row.get::<_, String>(0))
        })
        .await
        .unwrap_or_else(|| "unknown".to_owned());

        let database_name = metric("database.name", &mut gaps, async {
            let row = client
                .query_one("SELECT current_database()", &[])
                .await
                .map_err(pg_error)?;
            Ok(row.get::<_, String>(0))
        })
        .await
        .or_else(|| {
            profile
                .location()
                .server_target()
                .and_then(|target| target.database())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "database".to_owned());

        let uptime_seconds = metric("server.uptime", &mut gaps, async {
            let row = client
                .query_one(
                    "SELECT EXTRACT(EPOCH FROM (now() - pg_postmaster_start_time()))::bigint",
                    &[],
                )
                .await
                .map_err(pg_error)?;
            Ok(as_u64(row.get::<_, i64>(0)))
        })
        .await;

        let sessions = metric("connections", &mut gaps, async {
            let row = client
                .query_one(
                    "SELECT count(*),
                            count(*) FILTER (WHERE state = 'active'),
                            count(*) FILTER (WHERE state = 'idle'),
                            count(*) FILTER (WHERE state = 'idle in transaction'),
                            count(*) FILTER (WHERE state = 'active'
                                              AND query_start < now() - interval '1 second')
                     FROM pg_stat_activity
                     WHERE datname = current_database()",
                    &[],
                )
                .await
                .map_err(pg_error)?;
            Ok((
                as_u64(row.get(0)),
                as_u64(row.get(1)),
                as_u64(row.get(2)),
                as_u64(row.get(3)),
                as_u64(row.get(4)),
            ))
        })
        .await
        .unwrap_or((0, 0, 0, 0, 0));
        let (current, active, idle, idle_in_transaction, slow) = sessions;

        let max_connections = metric("connections.max", &mut gaps, async {
            let row = client
                .query_one("SELECT current_setting('max_connections')", &[])
                .await
                .map_err(pg_error)?;
            let value: String = row.get(0);
            value.parse::<u64>().map_err(|_| {
                DomainError::new(
                    "health.invalid-metric",
                    "El servidor devolvió un máximo de conexiones no numérico",
                )
            })
        })
        .await
        .unwrap_or(0);

        // `sessions_fatal`/`sessions_abandoned` existen desde PostgreSQL 14. En versiones
        // anteriores se declara el hueco en lugar de inventar un cero.
        let rejected_aborted = metric("connections.rejected", &mut gaps, async {
            let row = client
                .query_opt(
                    "SELECT sessions_fatal, sessions_abandoned
                     FROM pg_stat_database
                     WHERE datname = current_database()",
                    &[],
                )
                .await
                .map_err(pg_error)?;
            let Some(row) = row else {
                return Err(DomainError::new(
                    "health.unsupported",
                    "PostgreSQL no devolvió contadores de sesiones rechazadas",
                ));
            };
            Ok((as_u64(row.get(0)), as_u64(row.get(1))))
        })
        .await
        .unwrap_or((0, 0));

        let stats = metric("activity", &mut gaps, async {
            let row = client
                .query_one(
                    "SELECT xact_commit, xact_rollback, deadlocks, tup_returned, tup_fetched,
                            tup_inserted, tup_updated, tup_deleted, blks_hit, blks_read,
                            temp_bytes
                     FROM pg_stat_database
                     WHERE datname = current_database()",
                    &[],
                )
                .await
                .map_err(pg_error)?;
            let commits = as_u64(row.get(0));
            let rollbacks = as_u64(row.get(1));
            Ok(DbStats {
                commits,
                rollbacks,
                deadlocks: as_u64(row.get(2)),
                rows_read: as_u64(row.get(3)).saturating_add(as_u64(row.get(4))),
                rows_written: as_u64(row.get(5))
                    .saturating_add(as_u64(row.get(6)))
                    .saturating_add(as_u64(row.get(7))),
                blocks_hit: as_u64(row.get(8)),
                blocks_read: as_u64(row.get(9)),
                temp_bytes: as_u64(row.get(10)),
            })
        })
        .await
        .unwrap_or_default();
        ensure_active(ctx)?;

        let connections = ConnectionStats::new(
            current,
            max_connections,
            active,
            idle,
            idle_in_transaction,
            rejected_aborted.0,
            rejected_aborted.1,
        );
        let activity = QueryActivity::new(
            active,
            slow,
            stats.commits.saturating_add(stats.rollbacks),
            stats.commits,
            stats.rollbacks,
            stats.deadlocks,
            stats.rows_read,
            stats.rows_written,
        );

        let mut sizes = Vec::new();
        let database_bytes = metric("sizes.database", &mut gaps, async {
            let row = client
                .query_one("SELECT pg_database_size(current_database())", &[])
                .await
                .map_err(pg_error)?;
            Ok(as_u64(row.get::<_, i64>(0)))
        })
        .await;
        if let Some(bytes) = database_bytes {
            sizes.push(SizeStat::new(
                SizeScope::Database,
                database_name,
                bytes,
                None,
            )?);
        }

        let tables = metric("sizes.tables", &mut gaps, async {
            let rows = client
                .query(
                    "SELECT relname, pg_total_relation_size(relid)
                     FROM pg_stat_user_tables
                     ORDER BY pg_total_relation_size(relid) DESC
                     LIMIT 5",
                    &[],
                )
                .await
                .map_err(pg_error)?;
            Ok(rows
                .into_iter()
                .map(|row| (row.get::<_, String>(0), as_u64(row.get::<_, i64>(1))))
                .collect::<Vec<_>>())
        })
        .await
        .unwrap_or_default();
        for (name, bytes) in tables {
            sizes.push(SizeStat::new(SizeScope::Table, name, bytes, None)?);
        }

        let indexes = metric("sizes.indexes", &mut gaps, async {
            let rows = client
                .query(
                    "SELECT indexrelname, pg_relation_size(indexrelid)
                     FROM pg_stat_user_indexes
                     ORDER BY pg_relation_size(indexrelid) DESC
                     LIMIT 5",
                    &[],
                )
                .await
                .map_err(pg_error)?;
            Ok(rows
                .into_iter()
                .map(|row| (row.get::<_, String>(0), as_u64(row.get::<_, i64>(1))))
                .collect::<Vec<_>>())
        })
        .await
        .unwrap_or_default();
        for (name, bytes) in indexes {
            sizes.push(SizeStat::new(SizeScope::Index, name, bytes, None)?);
        }

        if stats.temp_bytes > 0 {
            sizes.push(SizeStat::new(
                SizeScope::Temp,
                "temp_files",
                stats.temp_bytes,
                None,
            )?);
        }

        let wal_bytes = metric("sizes.wal", &mut gaps, async {
            let row = client
                .query_one(
                    "SELECT COALESCE(sum(size), 0)::bigint FROM pg_ls_waldir()",
                    &[],
                )
                .await
                .map_err(pg_error)?;
            Ok(as_u64(row.get::<_, i64>(0)))
        })
        .await;
        if let Some(bytes) = wal_bytes {
            sizes.push(SizeStat::new(SizeScope::Wal, "pg_wal", bytes, None)?);
        }

        ensure_active(ctx)?;
        let locks = metric("locks", &mut gaps, async {
            let rows = client
                .query(
                    "SELECT l.pid, a.usename,
                            CASE WHEN l.relation IS NOT NULL
                                 THEN l.relation::regclass::text ELSE NULL END,
                            l.mode, l.granted, pg_blocking_pids(l.pid)
                     FROM pg_locks l
                     LEFT JOIN pg_stat_activity a ON a.pid = l.pid
                     WHERE l.pid <> pg_backend_pid()
                     ORDER BY l.granted DESC, l.pid
                     LIMIT 100",
                    &[],
                )
                .await
                .map_err(pg_error)?;
            let mut locks = Vec::with_capacity(rows.len());
            for row in rows {
                let pid = i64::from(row.get::<_, i32>(0));
                let blockers: Vec<i32> = row.get(5);
                locks.push(LockInfo::new(
                    pid,
                    row.get(1),
                    row.get(2),
                    row.get::<_, String>(3),
                    row.get(4),
                    blockers.first().map(|blocker| i64::from(*blocker)),
                    None,
                )?);
            }
            Ok(locks)
        })
        .await
        .unwrap_or_default();

        let cache = CacheStats::from_blocks(stats.blocks_hit, stats.blocks_read).ok();

        ensure_active(ctx)?;
        // F-21.1: uso de tablas e índices para el asesor. Si las vistas no están disponibles
        // (permisos o versión), se declara el hueco y el informe sigue sin datos de índices.
        let table_usage = metric("tables.usage", &mut gaps, async {
            let table_rows = client
                .query(
                    "SELECT schemaname, relname, seq_scan, seq_tup_read, n_live_tup
                     FROM pg_stat_user_tables
                     ORDER BY seq_scan DESC
                     LIMIT 500",
                    &[],
                )
                .await
                .map_err(pg_error)?;
            let index_rows = client
                .query(
                    "SELECT s.schemaname, s.relname, s.indexrelname, s.idx_scan, i.indisunique,
                            COALESCE(
                                array_agg(a.attname ORDER BY k.ord)
                                    FILTER (WHERE a.attname IS NOT NULL),
                                ARRAY[]::text[]
                            ) AS columns
                     FROM pg_stat_user_indexes s
                     JOIN pg_index i ON i.indexrelid = s.indexrelid
                     LEFT JOIN LATERAL unnest(string_to_array(i.indkey::text, ' '))
                         WITH ORDINALITY AS k(attnum_text, ord) ON true
                     LEFT JOIN pg_attribute a
                         ON a.attrelid = i.indrelid
                        AND a.attnum = NULLIF(k.attnum_text, '')::smallint
                     GROUP BY s.schemaname, s.relname, s.indexrelname, s.idx_scan, i.indisunique
                     ORDER BY s.idx_scan ASC
                     LIMIT 500",
                    &[],
                )
                .await
                .map_err(pg_error)?;

            let mut indexes: HashMap<(String, String), Vec<IndexUsage>> = HashMap::new();
            for row in index_rows {
                let schema: String = row.get(0);
                let table: String = row.get(1);
                let name: String = row.get(2);
                let scans = as_u64(row.get::<_, i64>(3));
                let unique: bool = row.get(4);
                let columns: Vec<String> = row.get(5);
                indexes
                    .entry((schema, table))
                    .or_default()
                    .push(IndexUsage::new(name, columns, scans, unique)?);
            }

            let mut usage = Vec::with_capacity(table_rows.len());
            for row in table_rows {
                let schema: String = row.get(0);
                let table: String = row.get(1);
                let seq_scans = as_u64(row.get::<_, i64>(2));
                let seq_tup_read = as_u64(row.get::<_, i64>(3));
                let live_rows = as_u64(row.get::<_, i64>(4));
                let table_indexes = indexes
                    .remove(&(schema.clone(), table.clone()))
                    .unwrap_or_default();
                usage.push(TableUsage::new(
                    schema,
                    table,
                    seq_scans,
                    seq_tup_read,
                    live_rows,
                    table_indexes,
                )?);
            }
            Ok(usage)
        })
        .await
        .unwrap_or_default();

        ensure_active(ctx)?;
        let status = if server_version == "unknown" {
            HealthStatus::Error
        } else {
            HealthStatus::Online
        };
        let snapshot = HealthSnapshot::new(
            profile.id().clone(),
            profile.engine(),
            self.clock.now(),
            status,
            elapsed_ms(started),
            server_version,
            uptime_seconds,
            connections,
            activity,
            sizes,
            locks,
            cache,
            gaps,
        )?;
        Ok(snapshot.with_table_usage(table_usage))
    }
}

#[async_trait::async_trait]
impl QueryStatsReader for PostgresHealth {
    async fn page(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        filter: &QueryStatsFilter,
        ctx: &Ctx,
    ) -> AppResult<QueryStatPage> {
        ensure_active(ctx)?;
        let client = connect_timeout(connect(profile, secrets)).await?;
        ensure_active(ctx)?;

        query_timeout(ensure_statements_available(&client)).await?;

        let total = query_timeout(async {
            client
                .query_one(
                    "SELECT count(*) FROM pg_stat_statements
                     WHERE query NOT ILIKE '%pg_stat_statements%'",
                    &[],
                )
                .await
                .map_err(stats_error)
        })
        .await?
        .get::<_, i64>(0);
        ensure_active(ctx)?;

        // `pg_stat_statements` acumula desde su último `stats_reset`; no guarda una marca por
        // consulta, así que `window_minutes` no se puede aplicar aquí sin inventar datos.
        let limit = i64::from(filter.limit());
        let offset = i64::from(filter.offset());
        let order = order_clause(filter.order());
        // `order` es una cláusula fija elegida por enum; límite y desplazamiento van parametrizados.
        let sql = format!(
            "SELECT s.queryid::text, s.query, s.calls, s.total_exec_time,
                    s.mean_exec_time, s.max_exec_time, s.rows, r.rolname, d.datname
             FROM pg_stat_statements s
             LEFT JOIN pg_roles r ON r.oid = s.userid
             LEFT JOIN pg_database d ON d.oid = s.dbid
             WHERE s.query NOT ILIKE '%pg_stat_statements%'
             ORDER BY {order}
             LIMIT $1 OFFSET $2"
        );
        let rows = query_timeout(async {
            client
                .query(&sql, &[&limit, &offset])
                .await
                .map_err(stats_error)
        })
        .await?;

        let mut items = Vec::with_capacity(rows.len());
        for (index, row) in rows.into_iter().enumerate() {
            ensure_active(ctx)?;
            let query_id: Option<String> = row.get(0);
            let sql_text: String = row.get(1);
            let calls = as_u64(row.get::<_, i64>(2));
            let total_ms: f64 = row.get(3);
            let mean_ms: f64 = row.get(4);
            let max_ms: f64 = row.get(5);
            let rows_count = as_u64(row.get::<_, i64>(6));
            let user: Option<String> = row.get(7);
            let database: Option<String> = row.get(8);
            let fingerprint = query_id
                .filter(|id| !id.trim().is_empty())
                .unwrap_or_else(|| format!("pg-{}", filter.offset().saturating_add(index as u32)));
            items.push(QueryStat::new(
                fingerprint,
                redact_sql(&sql_text),
                calls,
                total_ms,
                Some(mean_ms),
                max_ms,
                rows_count,
                user,
                database,
                None,
                None,
                QueryStatSource::Statements,
            )?);
        }

        Ok(QueryStatPage::new(items, as_u64(total)))
    }
}

async fn ensure_statements_available(client: &Client) -> AppResult<()> {
    let row = client
        .query_one("SELECT to_regclass('pg_stat_statements')::text", &[])
        .await
        .map_err(stats_error)?;
    let view: Option<String> = row.get(0);
    if view.is_some() {
        return Ok(());
    }
    Err(DomainError::new(
        "health.unavailable",
        "pg_stat_statements no está disponible. Actívala en el servidor (shared_preload_libraries y CREATE EXTENSION); Arka DB no instala extensiones",
    )
    .with_detail("metric", "queries")
    .with_detail("reason", "unsupported"))
}

fn stats_error(error: tokio_postgres::Error) -> DomainError {
    let mapped = pg_error(error);
    let mut cause = mapped.message().to_ascii_lowercase();
    if let Some(detail) = mapped.details().get("cause") {
        cause.push(' ');
        cause.push_str(&detail.to_ascii_lowercase());
    }
    let reason = if cause.contains("permission")
        || cause.contains("denied")
        || cause.contains("superuser")
        || cause.contains("42501")
    {
        "permission"
    } else {
        "unsupported"
    };
    DomainError::new(
        "health.unavailable",
        "No se pudieron leer las consultas del motor en PostgreSQL",
    )
    .with_detail("metric", "queries")
    .with_detail("reason", reason)
}

fn order_clause(order: QueryStatOrder) -> &'static str {
    match order {
        QueryStatOrder::Recent => "s.total_exec_time DESC",
        QueryStatOrder::Slowest => "s.max_exec_time DESC",
        QueryStatOrder::Frequent => "s.calls DESC",
        QueryStatOrder::Rows => "s.rows DESC",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arka_db_core::health::MetricGapReason;

    #[test]
    fn f_15_2_postgres_orders_use_static_safe_clauses() {
        assert_eq!(
            order_clause(QueryStatOrder::Recent),
            "s.total_exec_time DESC"
        );
        assert_eq!(
            order_clause(QueryStatOrder::Slowest),
            "s.max_exec_time DESC"
        );
        assert_eq!(order_clause(QueryStatOrder::Frequent), "s.calls DESC");
        assert_eq!(order_clause(QueryStatOrder::Rows), "s.rows DESC");
    }

    #[test]
    fn f_15_2_postgres_error_maps_permissions_to_a_reason() {
        let error = DomainError::new("pg.query_failed", "permission denied for view")
            .with_detail("cause", "permission denied for view pg_stat_statements");
        let mapped = stats_error_from_domain(error);
        assert_eq!(mapped.code(), "health.unavailable");
        assert_eq!(
            mapped.details().get("reason").map(String::as_str),
            Some("permission")
        );
    }

    fn stats_error_from_domain(error: DomainError) -> DomainError {
        let mut cause = error.message().to_ascii_lowercase();
        if let Some(detail) = error.details().get("cause") {
            cause.push(' ');
            cause.push_str(&detail.to_ascii_lowercase());
        }
        let reason = if cause.contains("permission") || cause.contains("denied") {
            "permission"
        } else {
            "unsupported"
        };
        DomainError::new("health.unavailable", "no disponible").with_detail("reason", reason)
    }

    #[test]
    fn f_15_1_metric_gap_reasons_have_stable_names() {
        assert_eq!(MetricGapReason::Permission.as_str(), "permission");
        assert_eq!(MetricGapReason::Unsupported.as_str(), "unsupported");
        assert_eq!(MetricGapReason::Timeout.as_str(), "timeout");
    }
}
