// SPDX-License-Identifier: GPL-3.0-or-later

//! DTOs y mensajes del contexto `health` (F-15.1, F-15.2).
//!
//! El snapshot de salud y la página de consultas del motor son dos superficies separadas
//! (ADR-0014): la UI puede refrescar la salud sin paginar consultas y viceversa.

use serde::{Deserialize, Serialize};

use crate::connection::EngineKindDto;
use crate::{Message, MessageKind, QueryMessage};

/// Motivo por el que una métrica no está disponible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MetricGapReasonDto {
    Permission,
    Unsupported,
    Timeout,
}

/// Métrica que el motor o el usuario no permiten medir. Nunca se sustituye por un cero falso.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricGapDto {
    pub metric: String,
    pub reason: MetricGapReasonDto,
    pub message: String,
}

/// Contadores de conexiones y sesiones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionStatsDto {
    pub current: u64,
    pub max: u64,
    pub active: u64,
    pub idle: u64,
    pub idle_in_transaction: u64,
    pub rejected: u64,
    pub aborted: u64,
}

/// Actividad acumulada del motor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryActivityDto {
    pub active: u64,
    pub slow: u64,
    pub transactions: u64,
    pub commits: u64,
    pub rollbacks: u64,
    pub deadlocks: u64,
    pub rows_read: u64,
    pub rows_written: u64,
}

/// Ámbito de una métrica de tamaño.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SizeScopeDto {
    Database,
    Table,
    Index,
    Wal,
    Temp,
}

/// Tamaño de una base, tabla, índice, WAL o temporal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SizeStatDto {
    pub scope: SizeScopeDto,
    pub name: String,
    pub bytes: u64,
    #[serde(default)]
    pub growth_bytes: Option<i64>,
}

/// Bloqueo o espera visible en el motor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LockInfoDto {
    pub pid: i64,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub relation: Option<String>,
    pub mode: String,
    pub granted: bool,
    #[serde(default)]
    pub blocking_pid: Option<i64>,
    #[serde(default)]
    pub wait_ms: Option<u64>,
}

/// Aciertos y lecturas de bloques del búfer del motor.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheStatsDto {
    pub hit_ratio: f64,
    pub blocks_hit: u64,
    pub blocks_read: u64,
}

/// Uso acumulado de un índice según las estadísticas del motor (F-21.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexUsageDto {
    pub name: String,
    /// Columnas del índice en orden; la primera es la columna líder.
    pub columns: Vec<String>,
    /// `idx_scan` acumulado en la ventana que el motor exponga.
    pub scans: u64,
    pub unique: bool,
}

/// Uso acumulado de una tabla y de sus índices (F-21.1).
///
/// Su ausencia en el snapshot significa que el motor no pudo aportar la métrica; no se
/// sustituye por ceros falsos.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableUsageDto {
    pub schema: String,
    pub table: String,
    pub seq_scans: u64,
    pub seq_tup_read: u64,
    pub live_rows: u64,
    #[serde(default)]
    pub indexes: Vec<IndexUsageDto>,
}

/// Estado del snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HealthStatusDto {
    Online,
    Error,
}

/// Snapshot de salud de una conexión (F-15.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthSnapshotDto {
    pub connection: String,
    pub engine: EngineKindDto,
    pub captured_at_unix_ms: i64,
    pub status: HealthStatusDto,
    pub latency_ms: u32,
    pub server_version: String,
    #[serde(default)]
    pub uptime_seconds: Option<u64>,
    pub connections: ConnectionStatsDto,
    pub activity: QueryActivityDto,
    pub sizes: Vec<SizeStatDto>,
    pub locks: Vec<LockInfoDto>,
    #[serde(default)]
    pub cache: Option<CacheStatsDto>,
    /// Uso de tablas e índices para el asesor (F-21.1). Vacío si el motor no lo expone.
    #[serde(default)]
    pub table_usage: Vec<TableUsageDto>,
    #[serde(default)]
    pub unavailable: Vec<MetricGapDto>,
}

/// Lee el snapshot de salud de una conexión guardada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadHealth {
    pub connection: String,
}

impl Message for ReadHealth {
    const TYPE: &'static str = "health.snapshot";
    const KIND: MessageKind = MessageKind::Query;
    type Output = HealthSnapshotDto;
}

impl QueryMessage for ReadHealth {}

/// Origen de una consulta del motor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueryStatSourceDto {
    Activity,
    Statements,
    Slowlog,
    Local,
}

/// Orden de la página de consultas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueryStatOrderDto {
    #[default]
    Recent,
    Slowest,
    Frequent,
    Rows,
}

/// Consulta agregada del motor, siempre con SQL redactado.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryStatDto {
    pub fingerprint: String,
    pub sql_redacted: String,
    pub calls: u64,
    pub total_ms: f64,
    pub mean_ms: f64,
    pub max_ms: f64,
    pub rows: u64,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub database: Option<String>,
    #[serde(default)]
    pub first_seen: Option<i64>,
    #[serde(default)]
    pub last_seen: Option<i64>,
    pub source: QueryStatSourceDto,
}

/// Página de consultas del motor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryStatPageDto {
    pub items: Vec<QueryStatDto>,
    pub total: u64,
}

/// Lee consultas recientes, lentas, frecuentes o con más filas (F-15.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadQueryStats {
    pub connection: String,
    #[serde(default)]
    pub window_minutes: u32,
    #[serde(default)]
    pub order: QueryStatOrderDto,
    #[serde(default = "default_limit")]
    pub limit: u32,
    #[serde(default)]
    pub offset: u32,
}

fn default_limit() -> u32 {
    100
}

impl Message for ReadQueryStats {
    const TYPE: &'static str = "health.queries";
    const KIND: MessageKind = MessageKind::Query;
    type Output = QueryStatPageDto;
}

impl QueryMessage for ReadQueryStats {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_15_1_health_dtos_use_camel_case_and_lowercase_enums() {
        let snapshot = HealthSnapshotDto {
            connection: "conn-1".to_owned(),
            engine: EngineKindDto::Postgres,
            captured_at_unix_ms: 10,
            status: HealthStatusDto::Online,
            latency_ms: 3,
            server_version: "16.1".to_owned(),
            uptime_seconds: Some(60),
            connections: ConnectionStatsDto::default(),
            activity: QueryActivityDto::default(),
            sizes: vec![SizeStatDto {
                scope: SizeScopeDto::Database,
                name: "shop".to_owned(),
                bytes: 1024,
                growth_bytes: None,
            }],
            locks: vec![LockInfoDto {
                pid: 7,
                user: Some("arka".to_owned()),
                relation: Some("public.orders".to_owned()),
                mode: "AccessShareLock".to_owned(),
                granted: true,
                blocking_pid: None,
                wait_ms: None,
            }],
            cache: Some(CacheStatsDto {
                hit_ratio: 0.99,
                blocks_hit: 99,
                blocks_read: 1,
            }),
            table_usage: vec![TableUsageDto {
                schema: "public".to_owned(),
                table: "orders".to_owned(),
                seq_scans: 12,
                seq_tup_read: 340,
                live_rows: 20,
                indexes: vec![IndexUsageDto {
                    name: "orders_pkey".to_owned(),
                    columns: vec!["id".to_owned()],
                    scans: 0,
                    unique: true,
                }],
            }],
            unavailable: vec![MetricGapDto {
                metric: "locks".to_owned(),
                reason: MetricGapReasonDto::Unsupported,
                message: "no aplica".to_owned(),
            }],
        };

        let value = serde_json::to_value(&snapshot).expect("serializa");
        assert_eq!(value["capturedAtUnixMs"], serde_json::json!(10));
        assert_eq!(value["status"], serde_json::json!("online"));
        assert_eq!(value["engine"], serde_json::json!("postgres"));
        assert_eq!(value["sizes"][0]["scope"], serde_json::json!("database"));
        assert_eq!(value["tableUsage"][0]["table"], serde_json::json!("orders"));
        assert_eq!(
            value["tableUsage"][0]["indexes"][0]["name"],
            serde_json::json!("orders_pkey")
        );
        assert_eq!(
            value["unavailable"][0]["reason"],
            serde_json::json!("unsupported")
        );
    }

    #[test]
    fn f_15_1_read_health_is_a_query_message() {
        assert_eq!(ReadHealth::TYPE, "health.snapshot");
        assert_eq!(ReadHealth::KIND, MessageKind::Query);
    }

    #[test]
    fn f_15_2_query_stats_accept_legacy_payloads() {
        let message: ReadQueryStats = serde_json::from_value(serde_json::json!({
            "connection": "conn-1"
        }))
        .expect("payload mínimo");
        assert_eq!(message.limit, 100);
        assert_eq!(message.window_minutes, 0);
        assert_eq!(message.order, QueryStatOrderDto::Recent);

        let value = serde_json::to_value(&message).expect("serializa");
        assert_eq!(value["windowMinutes"], serde_json::json!(0));
    }
}
