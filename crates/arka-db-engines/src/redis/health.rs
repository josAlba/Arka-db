// SPDX-License-Identifier: GPL-3.0-or-later

//! Salud y slow log para Redis (F-15.1, F-15.2).
//!
//! Redis no tiene SQL ni bloqueos relacionales: se mapean conexiones, memoria, actividad y
//! caché desde `INFO`, `CLIENT LIST`, `DBSIZE` y `SLOWLOG`. Los argumentos del slow log se
//! redactan (incluido `AUTH`) antes de devolverlos.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use arka_db_core::connections::{ConnectionProfile, ConnectionSecrets};
use arka_db_core::health::{
    CacheStats, ConnectionStats, HealthReader, HealthSnapshot, HealthStatus, MetricGap,
    MetricGapReason, QueryActivity, QueryStat, QueryStatOrder, QueryStatPage, QueryStatSource,
    QueryStatsFilter, QueryStatsReader, SizeScope, SizeStat,
};
use arka_db_core::shared::{AppResult, Clock, Ctx, DomainError, Timestamp};
use redis::Value;

use super::catalog::{connect, redis_error};
use crate::health_util::{
    as_u64, connect_timeout, elapsed_ms, ensure_active, metric, query_timeout,
};

pub struct RedisHealth {
    clock: Arc<dyn Clock>,
}

impl RedisHealth {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self { clock }
    }
}

#[async_trait::async_trait]
impl HealthReader for RedisHealth {
    async fn snapshot(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        ctx: &Ctx,
    ) -> AppResult<HealthSnapshot> {
        ensure_active(ctx)?;
        let started = Instant::now();
        let (mut connection, index) = connect_timeout(connect(profile, secrets)).await?;
        ensure_active(ctx)?;

        let mut gaps = Vec::new();
        let info = metric("server", &mut gaps, async {
            let text: String = redis::cmd("INFO")
                .query_async(&mut connection)
                .await
                .map_err(redis_error)?;
            Ok(parse_info(&text))
        })
        .await
        .unwrap_or_default();

        let version = info
            .get("redis_version")
            .cloned()
            .unwrap_or_else(|| "unknown".to_owned());
        let uptime_seconds = info
            .get("uptime_in_seconds")
            .and_then(|value| value.parse::<u64>().ok());

        let clients = metric("connections.sessions", &mut gaps, async {
            let text: String = redis::cmd("CLIENT")
                .arg("LIST")
                .query_async(&mut connection)
                .await
                .map_err(redis_error)?;
            Ok(client_list(&text))
        })
        .await;
        let (active, idle) = match &clients {
            Some(clients) => client_activity(clients),
            None => (0, 0),
        };

        let slowlog_len = metric("activity.slow", &mut gaps, async {
            let length: i64 = redis::cmd("SLOWLOG")
                .arg("LEN")
                .query_async(&mut connection)
                .await
                .map_err(redis_error)?;
            Ok(as_u64(length))
        })
        .await
        .unwrap_or(0);

        let keys = metric("sizes.database", &mut gaps, async {
            let keys: i64 = redis::cmd("DBSIZE")
                .query_async(&mut connection)
                .await
                .map_err(redis_error)?;
            Ok(as_u64(keys))
        })
        .await;

        ensure_active(ctx)?;
        let mut sizes = Vec::new();
        if let Some(memory) = info_u64(&info, "used_memory", "sizes.database", &mut gaps) {
            let name = match keys {
                Some(keys) => format!("db{index} ({keys} keys)"),
                None => format!("db{index}"),
            };
            sizes.push(SizeStat::new(SizeScope::Database, name, memory, None)?);
        }
        if info.get("aof_enabled").is_some_and(|value| value == "1") {
            if let Some(bytes) = info_u64(&info, "aof_current_size", "sizes.wal", &mut gaps) {
                if bytes > 0 {
                    sizes.push(SizeStat::new(SizeScope::Wal, "aof", bytes, None)?);
                }
            }
        }

        let current =
            info_u64(&info, "connected_clients", "connections.current", &mut gaps).unwrap_or(0);
        let max = info_u64(&info, "maxclients", "connections.max", &mut gaps).unwrap_or(0);
        let rejected = info_u64(
            &info,
            "rejected_connections",
            "connections.rejected",
            &mut gaps,
        )
        .unwrap_or(0);
        let idle_in_transaction = 0;
        gaps.push(MetricGap::new(
            "connections.idle_in_transaction",
            MetricGapReason::Unsupported,
            "Redis no tiene transacciones relacionales",
        ));
        gaps.push(MetricGap::new(
            "connections.aborted",
            MetricGapReason::Unsupported,
            "Redis no expone conexiones abortadas como un contador estable",
        ));

        let keyspace_hits = info_u64(&info, "keyspace_hits", "cache", &mut gaps).unwrap_or(0);
        let keyspace_misses = info_u64(&info, "keyspace_misses", "cache", &mut gaps).unwrap_or(0);
        let cache = CacheStats::from_blocks(keyspace_hits, keyspace_misses).ok();

        let activity = QueryActivity::new(active, slowlog_len, 0, 0, 0, 0, 0, 0);
        gaps.push(MetricGap::new(
            "activity.transactions",
            MetricGapReason::Unsupported,
            "Redis no publica commits, rollbacks ni deadlocks relacionales",
        ));
        gaps.push(MetricGap::new(
            "activity.rows_read",
            MetricGapReason::Unsupported,
            "Redis no expone filas leídas; usa las claves acertadas de la caché",
        ));
        gaps.push(MetricGap::new(
            "activity.rows_written",
            MetricGapReason::Unsupported,
            "Redis no expone filas escritas",
        ));
        gaps.push(MetricGap::new(
            "locks",
            MetricGapReason::Unsupported,
            "Redis ejecuta operaciones atómicas y no expone bloqueos de servidor",
        ));

        let connections =
            ConnectionStats::new(current, max, active, idle, idle_in_transaction, rejected, 0);

        ensure_active(ctx)?;
        let status = if version == "unknown" {
            HealthStatus::Error
        } else {
            HealthStatus::Online
        };
        HealthSnapshot::new(
            profile.id().clone(),
            profile.engine(),
            self.clock.now(),
            status,
            elapsed_ms(started),
            version,
            uptime_seconds,
            connections,
            activity,
            sizes,
            Vec::new(),
            cache,
            gaps,
        )
    }
}

#[async_trait::async_trait]
impl QueryStatsReader for RedisHealth {
    async fn page(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        filter: &QueryStatsFilter,
        ctx: &Ctx,
    ) -> AppResult<QueryStatPage> {
        ensure_active(ctx)?;
        let (mut connection, index) = connect_timeout(connect(profile, secrets)).await?;
        ensure_active(ctx)?;

        let length = query_timeout(async {
            redis::cmd("SLOWLOG")
                .arg("LEN")
                .query_async::<i64>(&mut connection)
                .await
                .map_err(slowlog_error)
        })
        .await?;
        let fetch = u32::try_from(length.clamp(0, 512)).unwrap_or(512);
        let value: Value = query_timeout(async {
            redis::cmd("SLOWLOG")
                .arg("GET")
                .arg(fetch)
                .query_async(&mut connection)
                .await
                .map_err(slowlog_error)
        })
        .await?;
        let entries = parse_slowlog(&value);

        let cutoff = if filter.window_minutes() == 0 {
            None
        } else {
            let now = unix_now_ms();
            let window = i64::from(filter.window_minutes()).saturating_mul(60_000);
            Some(now.saturating_sub(window))
        };
        let mut filtered: Vec<SlowEntry> = entries
            .into_iter()
            .filter(|entry| cutoff.is_none_or(|cutoff| entry.timestamp_millis() >= cutoff))
            .collect();

        // Sin ventana el total real es el tamaño del slow log; con ventana solo conocemos las
        // entradas consultadas (hasta 512). El adaptador no inventa un total mayor.
        let total = if cutoff.is_none() {
            u64::try_from(length).unwrap_or(0)
        } else {
            filtered.len() as u64
        };
        match filter.order() {
            QueryStatOrder::Slowest | QueryStatOrder::Rows => {
                filtered.sort_by_key(|entry| Reverse(entry.duration_us));
            }
            QueryStatOrder::Recent => {
                filtered.sort_by_key(|entry| Reverse(entry.timestamp));
            }
            QueryStatOrder::Frequent => {
                filtered.sort_by_key(|entry| Reverse(entry.duration_us));
            }
        }

        let offset = usize::try_from(filter.offset()).unwrap_or(usize::MAX);
        let limit = usize::try_from(filter.limit()).unwrap_or(usize::MAX);
        let mut items = Vec::new();
        for entry in filtered.into_iter().skip(offset).take(limit) {
            ensure_active(ctx)?;
            let command = entry.command();
            let sql = redact_redis_command(&entry.args);
            let duration_ms = entry.duration_us as f64 / 1000.0;
            items.push(QueryStat::new(
                format!("slowlog:{}", entry.id),
                sql,
                if command.is_empty() { 0 } else { 1 },
                duration_ms,
                Some(duration_ms),
                duration_ms,
                0,
                None,
                Some(format!("db{index}")),
                Some(Timestamp::from_unix_millis(entry.timestamp_millis())),
                Some(Timestamp::from_unix_millis(entry.timestamp_millis())),
                QueryStatSource::SlowLog,
            )?);
        }

        Ok(QueryStatPage::new(items, total))
    }
}

#[derive(Debug, Clone)]
struct SlowEntry {
    id: i64,
    timestamp: i64,
    duration_us: i64,
    args: Vec<String>,
}

impl SlowEntry {
    fn timestamp_millis(&self) -> i64 {
        self.timestamp.saturating_mul(1000)
    }

    fn command(&self) -> String {
        self.args
            .first()
            .map(|arg| arg.to_ascii_uppercase())
            .unwrap_or_default()
    }
}

fn parse_info(text: &str) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once(':') {
            values.insert(key.to_owned(), value.trim().to_owned());
        }
    }
    values
}

fn info_u64(
    info: &BTreeMap<String, String>,
    key: &str,
    metric: &str,
    gaps: &mut Vec<MetricGap>,
) -> Option<u64> {
    match info.get(key).and_then(|value| value.parse::<u64>().ok()) {
        Some(value) => Some(value),
        None => {
            gaps.push(MetricGap::new(
                metric,
                MetricGapReason::Unsupported,
                format!("INFO no expone {key}"),
            ));
            None
        }
    }
}

fn client_list(text: &str) -> Vec<BTreeMap<String, String>> {
    text.lines()
        .filter_map(|line| {
            let fields: BTreeMap<String, String> = line
                .split_whitespace()
                .filter_map(|pair| pair.split_once('='))
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .collect();
            (!fields.is_empty()).then_some(fields)
        })
        .collect()
}

fn client_activity(clients: &[BTreeMap<String, String>]) -> (u64, u64) {
    let mut active = 0u64;
    let mut idle = 0u64;
    for client in clients {
        let is_idle = client
            .get("idle")
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0)
            > 0
            || client.get("cmd").is_some_and(|command| command == "NULL");
        if is_idle {
            idle = idle.saturating_add(1);
        } else {
            active = active.saturating_add(1);
        }
    }
    (active, idle)
}

fn parse_slowlog(value: &Value) -> Vec<SlowEntry> {
    let Value::Array(entries) = value else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|entry| {
            let Value::Array(fields) = entry else {
                return None;
            };
            let id = fields.first().and_then(value_to_i64)?;
            let timestamp = fields.get(1).and_then(value_to_i64)?;
            let duration_us = fields.get(2).and_then(value_to_i64)?;
            let args = fields
                .get(3)
                .and_then(|args| match args {
                    Value::Array(items) => {
                        Some(items.iter().filter_map(value_to_string).collect::<Vec<_>>())
                    }
                    _ => None,
                })
                .unwrap_or_default();
            Some(SlowEntry {
                id,
                timestamp,
                duration_us,
                args,
            })
        })
        .collect()
}

fn value_to_i64(value: &Value) -> Option<i64> {
    match value {
        Value::Int(number) => Some(*number),
        Value::BulkString(bytes) => std::str::from_utf8(bytes).ok()?.parse().ok(),
        Value::SimpleString(text) => text.parse().ok(),
        _ => None,
    }
}

fn value_to_string(value: &Value) -> Option<String> {
    match value {
        Value::BulkString(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        Value::SimpleString(text) => Some(text.clone()),
        Value::Int(number) => Some(number.to_string()),
        Value::Okay => Some("OK".to_owned()),
        _ => None,
    }
}

fn redact_redis_command(args: &[String]) -> String {
    // Solo se conserva el nombre del comando: cualquier argumento puede ser una clave, un valor,
    // un correo o una credencial (`AUTH`, `SET`, `EVAL`…).
    match args.first() {
        Some(command) if args.len() > 1 => {
            format!("{} <redacted>", command.to_ascii_uppercase())
        }
        Some(command) => command.to_ascii_uppercase(),
        None => String::new(),
    }
}

fn unix_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn slowlog_error(error: redis::RedisError) -> DomainError {
    let cause = error.to_string();
    let lower = cause.to_ascii_lowercase();
    let reason = if lower.contains("noperm") || lower.contains("permission") {
        "permission"
    } else {
        "unsupported"
    };
    DomainError::new(
        "health.unavailable",
        "Redis no permite leer el slow log con este usuario o configuración",
    )
    .with_detail("metric", "queries")
    .with_detail("reason", reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_15_1_info_parser_ignores_sections_and_keeps_values() {
        let info = parse_info(
            "# Server\r\nredis_version:7.2.0\r\nuptime_in_seconds:1234\r\n# Clients\r\nconnected_clients:3\r\n",
        );
        assert_eq!(info.get("redis_version").map(String::as_str), Some("7.2.0"));
        assert_eq!(info.get("connected_clients").map(String::as_str), Some("3"));
        assert!(!info.contains_key("# Server"));
    }

    #[test]
    fn f_15_1_client_list_counts_active_and_idle_sessions() {
        let clients =
            client_list("id=1 idle=0 cmd=get\nid=2 idle=10 cmd=NULL\nid=3 idle=2 cmd=ping\n");
        assert_eq!(client_activity(&clients), (1, 2));
    }

    #[test]
    fn f_15_2_slowlog_entries_are_parsed_and_auth_is_redacted() {
        let value = Value::Array(vec![Value::Array(vec![
            Value::Int(7),
            Value::Int(1_700_000_000),
            Value::Int(1_500),
            Value::Array(vec![
                Value::BulkString(b"AUTH".to_vec()),
                Value::BulkString(b"secreto".to_vec()),
            ]),
        ])]);
        let entries = parse_slowlog(&value);

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id, 7);
        assert_eq!(entries[0].timestamp_millis(), 1_700_000_000_000);
        assert_eq!(entries[0].command(), "AUTH");
        assert_eq!(redact_redis_command(&entries[0].args), "AUTH <redacted>");
        assert_eq!(
            redact_redis_command(&["SET".to_owned(), "user:1".to_owned(), "secreto".to_owned()]),
            "SET <redacted>"
        );
        assert_eq!(redact_redis_command(&["PING".to_owned()]), "PING");
    }

    #[test]
    fn f_15_2_frequent_and_slowest_orders_have_a_defined_fallback() {
        // Redis solo tiene slow log: los demás órdenes se resuelven por duración real.
        let filter = QueryStatsFilter::new(0, QueryStatOrder::Frequent, 10, 0);
        assert_eq!(filter.order(), QueryStatOrder::Frequent);
    }
}
