// SPDX-License-Identifier: GPL-3.0-or-later

use arka_db_contract::health::{
    CacheStatsDto, ConnectionStatsDto, HealthSnapshotDto, HealthStatusDto, IndexUsageDto,
    LockInfoDto, MetricGapDto, MetricGapReasonDto, QueryActivityDto, QueryStatDto,
    QueryStatPageDto, QueryStatSourceDto, SizeScopeDto, SizeStatDto, TableUsageDto,
};

use crate::connections::application::engine_to_dto;
use crate::health::domain::{
    CacheStats, ConnectionStats, HealthSnapshot, HealthStatus, IndexUsage, LockInfo, MetricGap,
    MetricGapReason, QueryActivity, QueryStat, QueryStatPage, QueryStatSource, SizeScope, SizeStat,
    TableUsage,
};

pub fn snapshot_to_dto(snapshot: &HealthSnapshot) -> HealthSnapshotDto {
    HealthSnapshotDto {
        connection: snapshot.connection().as_str().to_owned(),
        engine: engine_to_dto(snapshot.engine()),
        captured_at_unix_ms: snapshot.captured_at().as_unix_millis(),
        status: status_to_dto(snapshot.status()),
        latency_ms: snapshot.latency_ms(),
        server_version: snapshot.server_version().to_owned(),
        uptime_seconds: snapshot.uptime_seconds(),
        connections: connections_to_dto(snapshot.connections()),
        activity: activity_to_dto(snapshot.activity()),
        sizes: snapshot.sizes().iter().map(size_to_dto).collect(),
        locks: snapshot.locks().iter().map(lock_to_dto).collect(),
        cache: snapshot.cache().map(cache_to_dto),
        table_usage: snapshot
            .table_usage()
            .iter()
            .map(table_usage_to_dto)
            .collect(),
        unavailable: snapshot.unavailable().iter().map(gap_to_dto).collect(),
    }
}

pub fn page_to_dto(page: &QueryStatPage) -> QueryStatPageDto {
    QueryStatPageDto {
        items: page.items().iter().map(stat_to_dto).collect(),
        total: page.total(),
    }
}

fn status_to_dto(status: HealthStatus) -> HealthStatusDto {
    match status {
        HealthStatus::Online => HealthStatusDto::Online,
        HealthStatus::Error => HealthStatusDto::Error,
    }
}

fn connections_to_dto(stats: &ConnectionStats) -> ConnectionStatsDto {
    ConnectionStatsDto {
        current: stats.current(),
        max: stats.max(),
        active: stats.active(),
        idle: stats.idle(),
        idle_in_transaction: stats.idle_in_transaction(),
        rejected: stats.rejected(),
        aborted: stats.aborted(),
    }
}

fn activity_to_dto(activity: &QueryActivity) -> QueryActivityDto {
    QueryActivityDto {
        active: activity.active(),
        slow: activity.slow(),
        transactions: activity.transactions(),
        commits: activity.commits(),
        rollbacks: activity.rollbacks(),
        deadlocks: activity.deadlocks(),
        rows_read: activity.rows_read(),
        rows_written: activity.rows_written(),
    }
}

fn size_to_dto(size: &SizeStat) -> SizeStatDto {
    SizeStatDto {
        scope: match size.scope() {
            SizeScope::Database => SizeScopeDto::Database,
            SizeScope::Table => SizeScopeDto::Table,
            SizeScope::Index => SizeScopeDto::Index,
            SizeScope::Wal => SizeScopeDto::Wal,
            SizeScope::Temp => SizeScopeDto::Temp,
        },
        name: size.name().to_owned(),
        bytes: size.bytes(),
        growth_bytes: size.growth_bytes(),
    }
}

fn lock_to_dto(lock: &LockInfo) -> LockInfoDto {
    LockInfoDto {
        pid: lock.pid(),
        user: lock.user().map(str::to_owned),
        relation: lock.relation().map(str::to_owned),
        mode: lock.mode().to_owned(),
        granted: lock.granted(),
        blocking_pid: lock.blocking_pid(),
        wait_ms: lock.wait_ms(),
    }
}

fn cache_to_dto(cache: &CacheStats) -> CacheStatsDto {
    CacheStatsDto {
        hit_ratio: cache.hit_ratio(),
        blocks_hit: cache.blocks_hit(),
        blocks_read: cache.blocks_read(),
    }
}

fn index_usage_to_dto(index: &IndexUsage) -> IndexUsageDto {
    IndexUsageDto {
        name: index.name().to_owned(),
        columns: index.columns().to_vec(),
        scans: index.scans(),
        unique: index.unique(),
    }
}

fn table_usage_to_dto(table: &TableUsage) -> TableUsageDto {
    TableUsageDto {
        schema: table.schema().to_owned(),
        table: table.table().to_owned(),
        seq_scans: table.seq_scans(),
        seq_tup_read: table.seq_tup_read(),
        live_rows: table.live_rows(),
        indexes: table.indexes().iter().map(index_usage_to_dto).collect(),
    }
}

pub fn gap_to_dto(gap: &MetricGap) -> MetricGapDto {
    MetricGapDto {
        metric: gap.metric().to_owned(),
        reason: match gap.reason() {
            MetricGapReason::Permission => MetricGapReasonDto::Permission,
            MetricGapReason::Unsupported => MetricGapReasonDto::Unsupported,
            MetricGapReason::Timeout => MetricGapReasonDto::Timeout,
        },
        message: gap.message().to_owned(),
    }
}

fn stat_to_dto(stat: &QueryStat) -> QueryStatDto {
    QueryStatDto {
        fingerprint: stat.fingerprint().to_owned(),
        sql_redacted: stat.sql_redacted().to_owned(),
        calls: stat.calls(),
        total_ms: stat.total_ms(),
        mean_ms: stat.mean_ms(),
        max_ms: stat.max_ms(),
        rows: stat.rows(),
        user: stat.user().map(str::to_owned),
        database: stat.database().map(str::to_owned),
        first_seen: stat
            .first_seen()
            .map(|timestamp| timestamp.as_unix_millis()),
        last_seen: stat.last_seen().map(|timestamp| timestamp.as_unix_millis()),
        source: match stat.source() {
            QueryStatSource::Activity => QueryStatSourceDto::Activity,
            QueryStatSource::Statements => QueryStatSourceDto::Statements,
            QueryStatSource::SlowLog => QueryStatSourceDto::Slowlog,
            QueryStatSource::Local => QueryStatSourceDto::Local,
        },
    }
}
