// SPDX-License-Identifier: GPL-3.0-or-later

//! Salud y consultas del motor para MySQL y MariaDB (F-15.1, F-15.2).
//!
//! Usa `SHOW GLOBAL STATUS`, `information_schema` y `performance_schema`. Si una vista no
//! existe o el usuario no tiene permiso, la métrica se declara no disponible; nunca se eleva
//! privilegio ni se cambia la configuración del servidor.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Instant;

use arka_db_core::connections::{ConnectionProfile, ConnectionSecrets};
use arka_db_core::health::{
    redact_sql, CacheStats, ConnectionStats, HealthReader, HealthSnapshot, HealthStatus,
    IndexUsage, LockInfo, MetricGap, MetricGapReason, QueryActivity, QueryStat, QueryStatOrder,
    QueryStatPage, QueryStatSource, QueryStatsFilter, QueryStatsReader, SizeScope, SizeStat,
    TableUsage,
};
use arka_db_core::shared::{AppResult, Clock, Ctx, DomainError, Timestamp};
use mysql_async::prelude::Queryable;

use super::catalog::{connect, mysql_error};
use crate::health_util::{connect_timeout, elapsed_ms, ensure_active, metric, query_timeout};

pub struct MySqlHealth {
    clock: Arc<dyn Clock>,
}

impl MySqlHealth {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self { clock }
    }
}

#[async_trait::async_trait]
impl HealthReader for MySqlHealth {
    async fn snapshot(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        ctx: &Ctx,
    ) -> AppResult<HealthSnapshot> {
        ensure_active(ctx)?;
        let started = Instant::now();
        let target = profile.location().server_target().ok_or_else(|| {
            DomainError::new(
                "mysql.invalid-location",
                "La conexión MySQL/MariaDB no tiene destino de red",
            )
        })?;
        let (pool, mut connection) = connect_timeout(connect(
            target,
            profile.tls(),
            secrets,
            profile.read_only().is_locked(),
        ))
        .await?;
        // Límite de sesión: MySQL y MariaDB usan nombres distintos. Si el usuario no puede
        // cambiarlo, el timeout local sigue protegiendo la UI.
        let _ = connection
            .query_drop("SET SESSION max_execution_time = 5000")
            .await;
        let _ = connection
            .query_drop("SET SESSION max_statement_time = 5")
            .await;
        ensure_active(ctx)?;

        let mut gaps = Vec::new();
        let server_version = metric("server.version", &mut gaps, async {
            connection
                .query_first::<String, _>("SELECT VERSION()")
                .await
                .map_err(mysql_error)?
                .ok_or_else(|| {
                    DomainError::new("health.invalid-metric", "El servidor no devolvió versión")
                })
        })
        .await
        .unwrap_or_else(|| "unknown".to_owned());

        let status = metric("activity", &mut gaps, async {
            let rows: Vec<(String, String)> = connection
                .query("SHOW GLOBAL STATUS")
                .await
                .map_err(mysql_error)?;
            Ok(rows
                .into_iter()
                .filter_map(|(key, value)| value.parse::<u64>().ok().map(|value| (key, value)))
                .collect::<BTreeMap<_, _>>())
        })
        .await
        .unwrap_or_default();

        let max_connections = metric("connections.max", &mut gaps, async {
            let rows: Vec<(String, String)> = connection
                .query("SHOW VARIABLES LIKE 'max_connections'")
                .await
                .map_err(mysql_error)?;
            rows.first()
                .and_then(|(_, value)| value.parse::<u64>().ok())
                .ok_or_else(|| {
                    DomainError::new(
                        "health.invalid-metric",
                        "El servidor no devolvió max_connections",
                    )
                })
        })
        .await
        .unwrap_or(0);

        let processlist = metric("connections", &mut gaps, async {
            let rows: Vec<(String, u64)> = connection
                .query(
                    "SELECT COMMAND, COUNT(*) FROM information_schema.PROCESSLIST GROUP BY COMMAND",
                )
                .await
                .map_err(mysql_error)?;
            let mut active = 0u64;
            let mut idle = 0u64;
            for (command, count) in rows {
                if command.eq_ignore_ascii_case("Sleep") {
                    idle = idle.saturating_add(count);
                } else {
                    active = active.saturating_add(count);
                }
            }
            Ok((active, idle))
        })
        .await
        .unwrap_or((0, 0));

        let idle_in_transaction = metric("connections.idle_in_transaction", &mut gaps, async {
            connection
                .query_first::<u64, _>("SELECT COUNT(*) FROM information_schema.INNODB_TRX")
                .await
                .map_err(mysql_error)?
                .ok_or_else(|| {
                    DomainError::new(
                        "health.invalid-metric",
                        "MySQL no devolvió transacciones abiertas",
                    )
                })
        })
        .await
        .unwrap_or(0);

        let database_name = metric("database.name", &mut gaps, async {
            let value = connection
                .query_first::<Option<String>, _>("SELECT DATABASE()")
                .await
                .map_err(mysql_error)?;
            Ok(value.flatten())
        })
        .await
        .flatten()
        .or_else(|| target.database().map(str::to_owned));

        ensure_active(ctx)?;
        let mut sizes = Vec::new();
        if let Some(database) = database_name.clone() {
            let database_bytes = metric("sizes.database", &mut gaps, async {
                connection
                    .exec_first::<u64, _, _>(
                        "SELECT CAST(COALESCE(SUM(DATA_LENGTH + INDEX_LENGTH), 0) AS UNSIGNED)
                         FROM information_schema.TABLES
                         WHERE TABLE_SCHEMA = ?",
                        (database.clone(),),
                    )
                    .await
                    .map_err(mysql_error)?
                    .ok_or_else(|| {
                        DomainError::new("health.invalid-metric", "Sin tamaño de base de datos")
                    })
            })
            .await;
            if let Some(bytes) = database_bytes {
                sizes.push(SizeStat::new(
                    SizeScope::Database,
                    database.clone(),
                    bytes,
                    None,
                )?);
            }

            let tables = metric("sizes.tables", &mut gaps, async {
                let rows: Vec<(String, u64)> = connection
                    .exec(
                        "SELECT TABLE_NAME, CAST(COALESCE(DATA_LENGTH + INDEX_LENGTH, 0) AS UNSIGNED)
                         FROM information_schema.TABLES
                         WHERE TABLE_SCHEMA = ? AND TABLE_TYPE = 'BASE TABLE'
                         ORDER BY DATA_LENGTH + INDEX_LENGTH DESC
                         LIMIT 5",
                        (database.clone(),),
                    )
                    .await
                    .map_err(mysql_error)?;
                Ok(rows)
            })
            .await
            .unwrap_or_default();
            for (name, bytes) in tables {
                sizes.push(SizeStat::new(SizeScope::Table, name, bytes, None)?);
            }
        } else {
            // Sin base seleccionada se mide el conjunto de bases de usuario del servidor; así el
            // inspector no muestra un tamaño vacío solo porque la conexión no fijó un esquema.
            let database_bytes = metric("sizes.database", &mut gaps, async {
                connection
                    .query_first::<u64, _>(
                        "SELECT CAST(COALESCE(SUM(DATA_LENGTH + INDEX_LENGTH), 0) AS UNSIGNED)
                         FROM information_schema.TABLES
                         WHERE TABLE_SCHEMA NOT IN ('information_schema', 'mysql', 'performance_schema', 'sys')",
                    )
                    .await
                    .map_err(mysql_error)?
                    .ok_or_else(|| {
                        DomainError::new("health.invalid-metric", "Sin tamaño de bases")
                    })
            })
            .await;
            if let Some(bytes) = database_bytes {
                sizes.push(SizeStat::new(
                    SizeScope::Database,
                    "all databases",
                    bytes,
                    None,
                )?);
            }

            let tables = metric("sizes.tables", &mut gaps, async {
                connection
                    .query::<(String, u64), _>(
                        "SELECT CONCAT(TABLE_SCHEMA, '.', TABLE_NAME),
                                CAST(COALESCE(DATA_LENGTH + INDEX_LENGTH, 0) AS UNSIGNED)
                         FROM information_schema.TABLES
                         WHERE TABLE_TYPE = 'BASE TABLE'
                           AND TABLE_SCHEMA NOT IN ('information_schema', 'mysql', 'performance_schema', 'sys')
                         ORDER BY DATA_LENGTH + INDEX_LENGTH DESC
                         LIMIT 5",
                    )
                    .await
                    .map_err(mysql_error)
            })
            .await
            .unwrap_or_default();
            for (name, bytes) in tables {
                sizes.push(SizeStat::new(SizeScope::Table, name, bytes, None)?);
            }
        }

        ensure_active(ctx)?;
        let locks = metric("locks", &mut gaps, async {
            // MariaDB trae performance_schema desactivado por defecto: sin esto el usuario
            // solo ve un error genérico y no sabe cómo arreglarlo.
            let performance_schema: Option<i64> = connection
                .query_first("SELECT @@performance_schema")
                .await
                .map_err(|error| {
                    DomainError::new(
                        "health.performance-schema",
                        "No se pudo comprobar performance_schema",
                    )
                    .with_detail("cause", error.to_string())
                })?;
            if performance_schema == Some(0) {
                return Err(DomainError::new(
                    "health.performance-schema-off",
                    "performance_schema está desactivado en el servidor; actívalo para ver bloqueos",
                ));
            }
            let waits: Vec<(Option<u64>, Option<u64>)> = connection
                .query("SELECT REQUESTING_THREAD_ID, BLOCKING_THREAD_ID FROM performance_schema.data_lock_waits")
                .await
                .map_err(|error| {
                    DomainError::new(
                        "health.locks-unavailable",
                        "No se pudieron leer las esperas de bloqueo de performance_schema",
                    )
                    .with_detail("cause", error.to_string())
                })?;
            let blockers: BTreeMap<u64, i64> = waits
                .into_iter()
                .filter_map(|(requesting, blocking)| {
                    Some((requesting?, i64::try_from(blocking?).ok()?))
                })
                .collect();
            let rows: Vec<LockRow> = connection
                .query(
                    "SELECT THREAD_ID, OBJECT_SCHEMA, OBJECT_NAME, LOCK_MODE, LOCK_STATUS
                     FROM performance_schema.data_locks
                     LIMIT 100",
                )
                .await
                .map_err(|error| {
                    DomainError::new(
                        "health.locks-unavailable",
                        "No se pudieron leer los bloqueos de performance_schema",
                    )
                    .with_detail("cause", error.to_string())
                })?;
            let mut locks = Vec::with_capacity(rows.len());
            for (thread, schema, object, mode, status) in rows {
                // Un bloqueo de una transacción sin hilo asociado no se puede atribuir.
                let Some(thread) = thread else { continue };
                let relation = match (schema, object) {
                    (Some(schema), Some(object)) => Some(format!("{schema}.{object}")),
                    (Some(schema), None) => Some(schema),
                    (None, Some(object)) => Some(object),
                    (None, None) => None,
                };
                locks.push(LockInfo::new(
                    i64::try_from(thread).unwrap_or(i64::MAX),
                    None,
                    relation,
                    mode,
                    status.eq_ignore_ascii_case("GRANTED"),
                    blockers.get(&thread).copied(),
                    None,
                )?);
            }
            Ok(locks)
        })
        .await
        .unwrap_or_default();

        let commits = status_value(&status, "Com_commit", "activity.commits", &mut gaps);
        let rollbacks = status_value(&status, "Com_rollback", "activity.rollbacks", &mut gaps);
        let deadlocks = status_value(&status, "Innodb_deadlocks", "activity.deadlocks", &mut gaps);
        let rows_read = status_value(&status, "Innodb_rows_read", "activity.rows_read", &mut gaps);
        let rows_written = status_value(
            &status,
            "Innodb_rows_inserted",
            "activity.rows_written",
            &mut gaps,
        )
        .saturating_add(status_value(
            &status,
            "Innodb_rows_updated",
            "activity.rows_written",
            &mut gaps,
        ))
        .saturating_add(status_value(
            &status,
            "Innodb_rows_deleted",
            "activity.rows_written",
            &mut gaps,
        ));
        let slow = status_value(&status, "Slow_queries", "activity.slow", &mut gaps);
        let blocks_hit = status_value(
            &status,
            "Innodb_buffer_pool_read_requests",
            "cache",
            &mut gaps,
        )
        .saturating_sub(status_value(
            &status,
            "Innodb_buffer_pool_reads",
            "cache",
            &mut gaps,
        ));
        let blocks_read = status_value(&status, "Innodb_buffer_pool_reads", "cache", &mut gaps);
        let uptime_seconds = Some(status_value(&status, "Uptime", "server.uptime", &mut gaps));
        let cache = if blocks_hit.saturating_add(blocks_read) == 0 {
            None
        } else {
            CacheStats::from_blocks(blocks_hit, blocks_read).ok()
        };

        let current = status_value(
            &status,
            "Threads_connected",
            "connections.current",
            &mut gaps,
        );
        let active = processlist.0;
        let idle = processlist.1;
        let rejected = status_value(
            &status,
            "Aborted_connects",
            "connections.rejected",
            &mut gaps,
        );
        let aborted = status_value(&status, "Aborted_clients", "connections.aborted", &mut gaps);
        let connections = ConnectionStats::new(
            current,
            max_connections,
            active,
            idle,
            idle_in_transaction,
            rejected,
            aborted,
        );
        let activity = QueryActivity::new(
            active,
            slow,
            commits.saturating_add(rollbacks),
            commits,
            rollbacks,
            deadlocks,
            rows_read,
            rows_written,
        );

        ensure_active(ctx)?;
        // F-21.1: uso de índices para el asesor. MySQL/MariaDB no expone `seq_scan` por tabla
        // de forma portable; se informa `seq_scans` como 0 y no se inventan candidatos por
        // recorrido secuencial. El uso por índice sí se lee de `performance_schema`.
        let table_usage = metric("tables.usage", &mut gaps, async {
            let table_rows: Vec<(String, String, u64)> = connection
                .query(
                    "SELECT TABLE_SCHEMA, TABLE_NAME, CAST(COALESCE(TABLE_ROWS, 0) AS UNSIGNED)
                     FROM information_schema.TABLES
                     WHERE TABLE_SCHEMA NOT IN ('information_schema', 'mysql', 'performance_schema', 'sys')
                       AND TABLE_TYPE = 'BASE TABLE'
                     ORDER BY TABLE_ROWS DESC
                     LIMIT 500",
                )
                .await
                .map_err(mysql_error)?;
            let index_rows: Vec<(String, String, String, u64, u64, Option<String>)> = connection
                .query(
                    "SELECT s.OBJECT_SCHEMA, s.OBJECT_NAME, s.INDEX_NAME, s.COUNT_STAR,
                            st.NON_UNIQUE,
                            GROUP_CONCAT(st.COLUMN_NAME ORDER BY st.SEQ_IN_INDEX SEPARATOR ',')
                     FROM performance_schema.table_io_waits_summary_by_index_usage s
                     JOIN information_schema.STATISTICS st
                       ON st.TABLE_SCHEMA = s.OBJECT_SCHEMA
                      AND st.TABLE_NAME = s.OBJECT_NAME
                      AND st.INDEX_NAME = s.INDEX_NAME
                     WHERE s.INDEX_NAME IS NOT NULL
                     GROUP BY s.OBJECT_SCHEMA, s.OBJECT_NAME, s.INDEX_NAME,
                              s.COUNT_STAR, st.NON_UNIQUE
                     ORDER BY s.COUNT_STAR ASC
                     LIMIT 500",
                )
                .await
                .map_err(mysql_error)?;

            let mut indexes: HashMap<(String, String), Vec<IndexUsage>> = HashMap::new();
            for (schema, table, name, scans, non_unique, columns) in index_rows {
                // Un índice funcional no tiene columna: su nombre llega NULL.
                let columns = columns
                    .unwrap_or_default()
                    .split(',')
                    .filter(|column| !column.trim().is_empty())
                    .map(str::to_owned)
                    .collect();
                indexes
                    .entry((schema, table))
                    .or_default()
                    .push(IndexUsage::new(name, columns, scans, non_unique == 0)?);
            }

            let mut usage = Vec::with_capacity(table_rows.len());
            for (schema, table, live_rows) in table_rows {
                let table_indexes = indexes
                    .remove(&(schema.clone(), table.clone()))
                    .unwrap_or_default();
                usage.push(TableUsage::new(
                    schema,
                    table,
                    0,
                    0,
                    live_rows,
                    table_indexes,
                )?);
            }
            Ok(usage)
        })
        .await
        .unwrap_or_default();

        ensure_active(ctx)?;
        drop(connection);
        let _ = pool.disconnect().await;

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
impl QueryStatsReader for MySqlHealth {
    async fn page(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        filter: &QueryStatsFilter,
        ctx: &Ctx,
    ) -> AppResult<QueryStatPage> {
        ensure_active(ctx)?;
        let target = profile.location().server_target().ok_or_else(|| {
            DomainError::new(
                "mysql.invalid-location",
                "La conexión MySQL/MariaDB no tiene destino de red",
            )
        })?;
        let (pool, mut connection) = connect_timeout(connect(
            target,
            profile.tls(),
            secrets,
            profile.read_only().is_locked(),
        ))
        .await?;
        ensure_active(ctx)?;

        let window = if filter.window_minutes() == 0 {
            525_600
        } else {
            filter.window_minutes()
        };
        let limit = filter.limit();
        let offset = filter.offset();
        let order = order_clause(filter.order());

        let total = query_timeout(async {
            connection
                .exec_first::<u64, _, _>(
                    "SELECT COUNT(*)
                     FROM performance_schema.events_statements_summary_by_digest
                     WHERE DIGEST_TEXT IS NOT NULL
                       AND LAST_SEEN >= NOW() - INTERVAL ? MINUTE",
                    (window,),
                )
                .await
                .map_err(stats_error)
        })
        .await?
        .unwrap_or(0);

        // `order` es una cláusula fija por enum; ventana, límite y desplazamiento van parametrizados.
        let sql = format!(
            "SELECT DIGEST, DIGEST_TEXT, COUNT_STAR, SUM_TIMER_WAIT, AVG_TIMER_WAIT,
                    MAX_TIMER_WAIT, SUM_ROWS_SENT, SCHEMA_NAME,
                    IFNULL(CAST(UNIX_TIMESTAMP(FIRST_SEEN) * 1000 AS SIGNED), 0),
                    IFNULL(CAST(UNIX_TIMESTAMP(LAST_SEEN) * 1000 AS SIGNED), 0)
             FROM performance_schema.events_statements_summary_by_digest
             WHERE DIGEST_TEXT IS NOT NULL
               AND LAST_SEEN >= NOW() - INTERVAL ? MINUTE
             ORDER BY {order}
             LIMIT ? OFFSET ?"
        );
        let rows: Vec<(
            Option<String>,
            String,
            u64,
            u64,
            u64,
            u64,
            u64,
            Option<String>,
            i64,
            i64,
        )> = query_timeout(async {
            connection
                .exec(&sql, (window, limit, offset))
                .await
                .map_err(stats_error)
        })
        .await?;

        let mut items = Vec::with_capacity(rows.len());
        for (index, row) in rows.into_iter().enumerate() {
            ensure_active(ctx)?;
            let (digest, text, calls, total_ps, mean_ps, max_ps, rows_count, database, first, last) =
                row;
            let fingerprint = digest
                .filter(|digest| !digest.trim().is_empty())
                .unwrap_or_else(|| format!("mysql-{}", offset.saturating_add(index as u32)));
            let first_seen = (first > 0).then(|| Timestamp::from_unix_millis(first));
            let last_seen = (last > 0).then(|| Timestamp::from_unix_millis(last));
            items.push(QueryStat::new(
                fingerprint,
                redact_sql(&text),
                calls,
                ps_to_ms(total_ps),
                Some(ps_to_ms(mean_ps)),
                ps_to_ms(max_ps),
                rows_count,
                None,
                database,
                first_seen,
                last_seen,
                QueryStatSource::Statements,
            )?);
        }

        drop(connection);
        let _ = pool.disconnect().await;
        Ok(QueryStatPage::new(items, total))
    }
}

/// `(hilo, esquema, objeto, modo, estado)`.
type LockRow = (Option<u64>, Option<String>, Option<String>, String, String);

fn ps_to_ms(picoseconds: u64) -> f64 {
    picoseconds as f64 / 1_000_000_000.0
}

fn status_value(
    status: &BTreeMap<String, u64>,
    key: &str,
    metric: &str,
    gaps: &mut Vec<MetricGap>,
) -> u64 {
    match status.get(key) {
        Some(value) => *value,
        None => {
            gaps.push(MetricGap::new(
                metric,
                MetricGapReason::Unsupported,
                format!("SHOW GLOBAL STATUS no expone {key}"),
            ));
            0
        }
    }
}

fn order_clause(order: QueryStatOrder) -> &'static str {
    match order {
        QueryStatOrder::Recent => "LAST_SEEN DESC",
        QueryStatOrder::Slowest => "MAX_TIMER_WAIT DESC",
        QueryStatOrder::Frequent => "COUNT_STAR DESC",
        QueryStatOrder::Rows => "SUM_ROWS_SENT DESC",
    }
}

fn stats_error(error: mysql_async::Error) -> DomainError {
    let (reason, message) = match &error {
        mysql_async::Error::Server(server) => match server.code {
            1044 | 1142 | 1227 => (
                "permission",
                "El usuario no tiene permiso para leer performance_schema",
            ),
            1146 | 1109 => (
                "unsupported",
                "performance_schema o la tabla de resumen de sentencias no está disponible",
            ),
            _ => (
                "unsupported",
                "No se pudieron leer las consultas del motor en MySQL/MariaDB",
            ),
        },
        _ => (
            "unsupported",
            "No se pudieron leer las consultas del motor en MySQL/MariaDB",
        ),
    };
    DomainError::new("health.unavailable", message)
        .with_detail("metric", "queries")
        .with_detail("reason", reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_15_2_mysql_orders_use_static_safe_clauses() {
        assert_eq!(order_clause(QueryStatOrder::Recent), "LAST_SEEN DESC");
        assert_eq!(order_clause(QueryStatOrder::Slowest), "MAX_TIMER_WAIT DESC");
        assert_eq!(order_clause(QueryStatOrder::Frequent), "COUNT_STAR DESC");
        assert_eq!(order_clause(QueryStatOrder::Rows), "SUM_ROWS_SENT DESC");
    }

    #[test]
    fn f_15_2_mysql_timer_picoseconds_convert_to_ms() {
        assert!((ps_to_ms(1_000_000_000) - 1.0).abs() < f64::EPSILON);
        assert!((ps_to_ms(2_500_000_000) - 2.5).abs() < f64::EPSILON);
    }

    #[test]
    fn f_15_1_missing_status_keys_become_gaps_instead_of_fake_zeros() {
        let mut gaps = Vec::new();
        let status = BTreeMap::new();
        let value = status_value(&status, "Slow_queries", "activity.slow", &mut gaps);
        assert_eq!(value, 0);
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].reason(), MetricGapReason::Unsupported);
    }
}
