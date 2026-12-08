// SPDX-License-Identifier: GPL-3.0-or-later

//! Modelo de salud de una conexión y de las consultas del motor (F-15.1, F-15.2).
//!
//! Rust puro: sin E/S, async, serde ni reloj. Lo que el motor no permite medir se declara en
//! [`MetricGap`]; nunca se inventa un valor.

use crate::connections::domain::{ConnectionId, EngineKind};
use crate::shared::{AppResult, DomainError, Timestamp};

/// Estado de un snapshot de salud.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HealthStatus {
    Online,
    Error,
}

/// Motivo de una métrica no disponible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MetricGapReason {
    Permission,
    Unsupported,
    Timeout,
}

impl MetricGapReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Permission => "permission",
            Self::Unsupported => "unsupported",
            Self::Timeout => "timeout",
        }
    }
}

/// Métrica declarada como no disponible, con su motivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricGap {
    metric: String,
    reason: MetricGapReason,
    message: String,
}

impl MetricGap {
    pub fn new(
        metric: impl Into<String>,
        reason: MetricGapReason,
        message: impl Into<String>,
    ) -> Self {
        Self {
            metric: metric.into(),
            reason,
            message: message.into(),
        }
    }

    pub fn metric(&self) -> &str {
        &self.metric
    }

    pub fn reason(&self) -> MetricGapReason {
        self.reason
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

/// Contadores de conexiones y sesiones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ConnectionStats {
    current: u64,
    max: u64,
    active: u64,
    idle: u64,
    idle_in_transaction: u64,
    rejected: u64,
    aborted: u64,
}

impl ConnectionStats {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        current: u64,
        max: u64,
        active: u64,
        idle: u64,
        idle_in_transaction: u64,
        rejected: u64,
        aborted: u64,
    ) -> Self {
        Self {
            current,
            max,
            active,
            idle,
            idle_in_transaction,
            rejected,
            aborted,
        }
    }

    pub fn current(&self) -> u64 {
        self.current
    }
    pub fn max(&self) -> u64 {
        self.max
    }
    pub fn active(&self) -> u64 {
        self.active
    }
    pub fn idle(&self) -> u64 {
        self.idle
    }
    pub fn idle_in_transaction(&self) -> u64 {
        self.idle_in_transaction
    }
    pub fn rejected(&self) -> u64 {
        self.rejected
    }
    pub fn aborted(&self) -> u64 {
        self.aborted
    }
}

/// Actividad acumulada del motor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QueryActivity {
    active: u64,
    slow: u64,
    transactions: u64,
    commits: u64,
    rollbacks: u64,
    deadlocks: u64,
    rows_read: u64,
    rows_written: u64,
}

impl QueryActivity {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        active: u64,
        slow: u64,
        transactions: u64,
        commits: u64,
        rollbacks: u64,
        deadlocks: u64,
        rows_read: u64,
        rows_written: u64,
    ) -> Self {
        Self {
            active,
            slow,
            transactions,
            commits,
            rollbacks,
            deadlocks,
            rows_read,
            rows_written,
        }
    }

    pub fn active(&self) -> u64 {
        self.active
    }
    pub fn slow(&self) -> u64 {
        self.slow
    }
    pub fn transactions(&self) -> u64 {
        self.transactions
    }
    pub fn commits(&self) -> u64 {
        self.commits
    }
    pub fn rollbacks(&self) -> u64 {
        self.rollbacks
    }
    pub fn deadlocks(&self) -> u64 {
        self.deadlocks
    }
    pub fn rows_read(&self) -> u64 {
        self.rows_read
    }
    pub fn rows_written(&self) -> u64 {
        self.rows_written
    }
}

/// Ámbito de una métrica de tamaño.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SizeScope {
    Database,
    Table,
    Index,
    Wal,
    Temp,
}

/// Tamaño de una base, tabla, índice, WAL o temporal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SizeStat {
    scope: SizeScope,
    name: String,
    bytes: u64,
    growth_bytes: Option<i64>,
}

impl SizeStat {
    pub fn new(
        scope: SizeScope,
        name: impl Into<String>,
        bytes: u64,
        growth_bytes: Option<i64>,
    ) -> AppResult<Self> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(DomainError::new(
                "health.invalid-size",
                "Una métrica de tamaño necesita un nombre",
            ));
        }
        Ok(Self {
            scope,
            name,
            bytes,
            growth_bytes,
        })
    }

    pub fn scope(&self) -> SizeScope {
        self.scope
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
    pub fn growth_bytes(&self) -> Option<i64> {
        self.growth_bytes
    }
}

/// Bloqueo o espera visible en el motor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockInfo {
    pid: i64,
    user: Option<String>,
    relation: Option<String>,
    mode: String,
    granted: bool,
    blocking_pid: Option<i64>,
    wait_ms: Option<u64>,
}

impl LockInfo {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        pid: i64,
        user: Option<String>,
        relation: Option<String>,
        mode: impl Into<String>,
        granted: bool,
        blocking_pid: Option<i64>,
        wait_ms: Option<u64>,
    ) -> AppResult<Self> {
        let mode = mode.into();
        if mode.trim().is_empty() {
            return Err(DomainError::new(
                "health.invalid-lock",
                "Un bloqueo necesita su modo",
            ));
        }
        Ok(Self {
            pid,
            user,
            relation,
            mode,
            granted,
            blocking_pid,
            wait_ms,
        })
    }

    pub fn pid(&self) -> i64 {
        self.pid
    }
    pub fn user(&self) -> Option<&str> {
        self.user.as_deref()
    }
    pub fn relation(&self) -> Option<&str> {
        self.relation.as_deref()
    }
    pub fn mode(&self) -> &str {
        &self.mode
    }
    pub fn granted(&self) -> bool {
        self.granted
    }
    pub fn blocking_pid(&self) -> Option<i64> {
        self.blocking_pid
    }
    pub fn wait_ms(&self) -> Option<u64> {
        self.wait_ms
    }
}

/// Aciertos y lecturas de bloques del búfer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CacheStats {
    hit_ratio: f64,
    blocks_hit: u64,
    blocks_read: u64,
}

impl CacheStats {
    pub fn new(hit_ratio: f64, blocks_hit: u64, blocks_read: u64) -> AppResult<Self> {
        if !hit_ratio.is_finite() || !(0.0..=1.0).contains(&hit_ratio) {
            return Err(DomainError::new(
                "health.invalid-cache-ratio",
                "El porcentaje de acierto de caché debe estar entre 0 y 1",
            ));
        }
        Ok(Self {
            hit_ratio,
            blocks_hit,
            blocks_read,
        })
    }

    /// Deriva el porcentaje de acierto; si no hubo lecturas, el resultado es 0.
    pub fn from_blocks(blocks_hit: u64, blocks_read: u64) -> AppResult<Self> {
        let total = blocks_hit.saturating_add(blocks_read);
        let ratio = if total == 0 {
            0.0
        } else {
            blocks_hit as f64 / total as f64
        };
        Self::new(ratio, blocks_hit, blocks_read)
    }

    pub fn hit_ratio(&self) -> f64 {
        self.hit_ratio
    }
    pub fn blocks_hit(&self) -> u64 {
        self.blocks_hit
    }
    pub fn blocks_read(&self) -> u64 {
        self.blocks_read
    }
}

/// Uso acumulado de un índice según el motor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexUsage {
    name: String,
    columns: Vec<String>,
    scans: u64,
    unique: bool,
}

impl IndexUsage {
    pub fn new(
        name: impl Into<String>,
        columns: Vec<String>,
        scans: u64,
        unique: bool,
    ) -> AppResult<Self> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(DomainError::new(
                "health.invalid-index-usage",
                "Una métrica de índice necesita un nombre",
            ));
        }
        if columns.iter().any(|column| column.trim().is_empty()) {
            return Err(DomainError::new(
                "health.invalid-index-usage",
                "Las columnas de un índice no pueden estar vacías",
            ));
        }
        Ok(Self {
            name,
            columns,
            scans,
            unique,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn columns(&self) -> &[String] {
        &self.columns
    }

    /// Primera columna del índice; es la que decide si un filtro puede usarlo.
    pub fn leading_column(&self) -> Option<&str> {
        self.columns.first().map(String::as_str)
    }

    pub fn scans(&self) -> u64 {
        self.scans
    }

    pub fn unique(&self) -> bool {
        self.unique
    }
}

/// Uso acumulado de una tabla y de sus índices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableUsage {
    schema: String,
    table: String,
    seq_scans: u64,
    seq_tup_read: u64,
    live_rows: u64,
    indexes: Vec<IndexUsage>,
}

impl TableUsage {
    pub fn new(
        schema: impl Into<String>,
        table: impl Into<String>,
        seq_scans: u64,
        seq_tup_read: u64,
        live_rows: u64,
        indexes: Vec<IndexUsage>,
    ) -> AppResult<Self> {
        let schema = schema.into();
        let table = table.into();
        if schema.trim().is_empty() {
            return Err(DomainError::new(
                "health.invalid-table-usage",
                "Una métrica de tabla necesita su esquema",
            ));
        }
        if table.trim().is_empty() {
            return Err(DomainError::new(
                "health.invalid-table-usage",
                "Una métrica de tabla necesita su nombre",
            ));
        }
        Ok(Self {
            schema,
            table,
            seq_scans,
            seq_tup_read,
            live_rows,
            indexes,
        })
    }

    pub fn schema(&self) -> &str {
        &self.schema
    }

    pub fn table(&self) -> &str {
        &self.table
    }

    pub fn seq_scans(&self) -> u64 {
        self.seq_scans
    }

    pub fn seq_tup_read(&self) -> u64 {
        self.seq_tup_read
    }

    pub fn live_rows(&self) -> u64 {
        self.live_rows
    }

    pub fn indexes(&self) -> &[IndexUsage] {
        &self.indexes
    }
}

/// Snapshot de salud de una conexión.
#[derive(Debug, Clone, PartialEq)]
pub struct HealthSnapshot {
    connection: ConnectionId,
    engine: EngineKind,
    captured_at: Timestamp,
    status: HealthStatus,
    latency_ms: u32,
    server_version: String,
    uptime_seconds: Option<u64>,
    connections: ConnectionStats,
    activity: QueryActivity,
    sizes: Vec<SizeStat>,
    locks: Vec<LockInfo>,
    cache: Option<CacheStats>,
    table_usage: Vec<TableUsage>,
    unavailable: Vec<MetricGap>,
}

impl HealthSnapshot {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        connection: ConnectionId,
        engine: EngineKind,
        captured_at: Timestamp,
        status: HealthStatus,
        latency_ms: u32,
        server_version: impl Into<String>,
        uptime_seconds: Option<u64>,
        connections: ConnectionStats,
        activity: QueryActivity,
        sizes: Vec<SizeStat>,
        locks: Vec<LockInfo>,
        cache: Option<CacheStats>,
        unavailable: Vec<MetricGap>,
    ) -> AppResult<Self> {
        let server_version = server_version.into();
        if server_version.trim().is_empty() {
            return Err(DomainError::new(
                "health.invalid-version",
                "El snapshot necesita la versión del motor",
            ));
        }
        Ok(Self {
            connection,
            engine,
            captured_at,
            status,
            latency_ms,
            server_version,
            uptime_seconds,
            connections,
            activity,
            sizes,
            locks,
            cache,
            table_usage: Vec::new(),
            unavailable,
        })
    }

    /// Adjunta el uso de tablas e índices recogido por el motor (F-21.1).
    ///
    /// Se mantiene fuera de [`HealthSnapshot::new`] para que los motores que no lo exponen no
    /// tengan que declararlo como cero: sin datos, la lista queda vacía.
    pub fn with_table_usage(mut self, table_usage: Vec<TableUsage>) -> Self {
        self.table_usage = table_usage;
        self
    }

    pub fn connection(&self) -> &ConnectionId {
        &self.connection
    }
    pub fn engine(&self) -> EngineKind {
        self.engine
    }
    pub fn captured_at(&self) -> Timestamp {
        self.captured_at
    }
    pub fn status(&self) -> HealthStatus {
        self.status
    }
    pub fn latency_ms(&self) -> u32 {
        self.latency_ms
    }
    pub fn server_version(&self) -> &str {
        &self.server_version
    }
    pub fn uptime_seconds(&self) -> Option<u64> {
        self.uptime_seconds
    }
    pub fn connections(&self) -> &ConnectionStats {
        &self.connections
    }
    pub fn activity(&self) -> &QueryActivity {
        &self.activity
    }
    pub fn sizes(&self) -> &[SizeStat] {
        &self.sizes
    }
    pub fn locks(&self) -> &[LockInfo] {
        &self.locks
    }
    pub fn cache(&self) -> Option<&CacheStats> {
        self.cache.as_ref()
    }
    pub fn table_usage(&self) -> &[TableUsage] {
        &self.table_usage
    }
    pub fn unavailable(&self) -> &[MetricGap] {
        &self.unavailable
    }
}

/// Origen de una consulta del motor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QueryStatSource {
    Activity,
    Statements,
    SlowLog,
    Local,
}

/// Criterio de orden de la página de consultas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum QueryStatOrder {
    #[default]
    Recent,
    Slowest,
    Frequent,
    Rows,
}

/// Filtro de consultas del motor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryStatsFilter {
    window_minutes: u32,
    order: QueryStatOrder,
    limit: u32,
    offset: u32,
}

impl QueryStatsFilter {
    /// Normaliza el filtro sin fallar por valores de UI: `limit` queda en `1..=500` y la ventana
    /// en `0..=10080` minutos (una semana). `window_minutes = 0` significa «sin filtro temporal».
    pub fn new(window_minutes: u32, order: QueryStatOrder, limit: u32, offset: u32) -> Self {
        Self {
            window_minutes: window_minutes.min(10_080),
            order,
            limit: limit.clamp(1, 500),
            offset,
        }
    }

    pub fn window_minutes(&self) -> u32 {
        self.window_minutes
    }
    pub fn order(&self) -> QueryStatOrder {
        self.order
    }
    pub fn limit(&self) -> u32 {
        self.limit
    }
    pub fn offset(&self) -> u32 {
        self.offset
    }
}

/// Consulta agregada del motor. El SQL siempre viaja redactado.
#[derive(Debug, Clone, PartialEq)]
pub struct QueryStat {
    fingerprint: String,
    sql_redacted: String,
    calls: u64,
    total_ms: f64,
    mean_ms: f64,
    max_ms: f64,
    rows: u64,
    user: Option<String>,
    database: Option<String>,
    first_seen: Option<Timestamp>,
    last_seen: Option<Timestamp>,
    source: QueryStatSource,
}

impl QueryStat {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        fingerprint: impl Into<String>,
        sql_redacted: impl Into<String>,
        calls: u64,
        total_ms: f64,
        mean_ms: Option<f64>,
        max_ms: f64,
        rows: u64,
        user: Option<String>,
        database: Option<String>,
        first_seen: Option<Timestamp>,
        last_seen: Option<Timestamp>,
        source: QueryStatSource,
    ) -> AppResult<Self> {
        let fingerprint = fingerprint.into();
        if fingerprint.trim().is_empty() {
            return Err(DomainError::new(
                "health.invalid-query-stat",
                "Una consulta del motor necesita una huella",
            ));
        }
        for (name, value) in [("total_ms", total_ms), ("max_ms", max_ms)] {
            if !value.is_finite() || value < 0.0 {
                return Err(DomainError::new(
                    "health.invalid-query-stat",
                    "Los tiempos de una consulta deben ser finitos y no negativos",
                )
                .with_detail("field", name));
            }
        }
        let derived = if calls == 0 {
            0.0
        } else {
            total_ms / calls as f64
        };
        let mean_ms = mean_ms.unwrap_or(derived);
        if !mean_ms.is_finite() || mean_ms < 0.0 {
            return Err(DomainError::new(
                "health.invalid-query-stat",
                "El tiempo medio de una consulta debe ser finito y no negativo",
            )
            .with_detail("field", "mean_ms"));
        }

        Ok(Self {
            fingerprint,
            sql_redacted: sql_redacted.into(),
            calls,
            total_ms,
            mean_ms,
            max_ms,
            rows,
            user,
            database,
            first_seen,
            last_seen,
            source,
        })
    }

    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }
    pub fn sql_redacted(&self) -> &str {
        &self.sql_redacted
    }
    pub fn calls(&self) -> u64 {
        self.calls
    }
    pub fn total_ms(&self) -> f64 {
        self.total_ms
    }
    pub fn mean_ms(&self) -> f64 {
        self.mean_ms
    }
    pub fn max_ms(&self) -> f64 {
        self.max_ms
    }
    pub fn rows(&self) -> u64 {
        self.rows
    }
    pub fn user(&self) -> Option<&str> {
        self.user.as_deref()
    }
    pub fn database(&self) -> Option<&str> {
        self.database.as_deref()
    }
    pub fn first_seen(&self) -> Option<Timestamp> {
        self.first_seen
    }
    pub fn last_seen(&self) -> Option<Timestamp> {
        self.last_seen
    }
    pub fn source(&self) -> QueryStatSource {
        self.source
    }
}

/// Página de consultas del motor.
#[derive(Debug, Clone, PartialEq)]
pub struct QueryStatPage {
    items: Vec<QueryStat>,
    total: u64,
}

impl QueryStatPage {
    pub fn new(items: Vec<QueryStat>, total: u64) -> Self {
        Self { items, total }
    }

    pub fn empty() -> Self {
        Self {
            items: Vec::new(),
            total: 0,
        }
    }

    pub fn items(&self) -> &[QueryStat] {
        &self.items
    }

    pub fn total(&self) -> u64 {
        self.total
    }
}
