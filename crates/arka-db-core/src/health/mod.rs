// SPDX-License-Identifier: GPL-3.0-or-later

//! Contexto `health`: salud de una conexión y consultas del motor (F-15).

pub mod application;
pub mod domain;

pub use application::{HealthReader, QueryStatsReader};
pub use domain::{
    redact_sql, CacheStats, ConnectionStats, HealthSnapshot, HealthStatus, IndexUsage, LockInfo,
    MetricGap, MetricGapReason, QueryActivity, QueryStat, QueryStatOrder, QueryStatPage,
    QueryStatSource, QueryStatsFilter, SizeScope, SizeStat, TableUsage,
};
