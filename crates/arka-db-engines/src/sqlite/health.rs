// SPDX-License-Identifier: GPL-3.0-or-later

//! Salud para SQLite (F-15.1).
//!
//! SQLite es un archivo local: no hay sesiones remotas, actividad de servidor ni bloqueos de
//! servidor. Se miden versión, tamaño y tablas principales; el resto queda como `unavailable`.
//! Las consultas del motor tampoco existen: F-15.2 usará el historial local en el futuro.

use std::sync::Arc;
use std::time::Instant;

use arka_db_core::connections::{ConnectionProfile, ConnectionSecrets};
use arka_db_core::health::{
    ConnectionStats, HealthReader, HealthSnapshot, HealthStatus, MetricGap, MetricGapReason,
    QueryActivity, QueryStatPage, QueryStatsFilter, QueryStatsReader, SizeScope, SizeStat,
};
use arka_db_core::shared::{AppResult, Clock, Ctx, DomainError};
use rusqlite::{Connection, OpenFlags};

use crate::health_util::{elapsed_ms, ensure_active};

pub struct SqliteHealth {
    clock: Arc<dyn Clock>,
}

impl SqliteHealth {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self { clock }
    }
}

#[async_trait::async_trait]
impl HealthReader for SqliteHealth {
    async fn snapshot(
        &self,
        profile: &ConnectionProfile,
        _secrets: &ConnectionSecrets,
        ctx: &Ctx,
    ) -> AppResult<HealthSnapshot> {
        ensure_active(ctx)?;
        let path = profile
            .location()
            .sqlite_path()
            .ok_or_else(|| {
                DomainError::new(
                    "sqlite.invalid-location",
                    "La conexión no apunta a un archivo SQLite",
                )
            })?
            .as_str()
            .to_owned();
        let connection_id = profile.id().clone();
        let engine = profile.engine();
        let clock = Arc::clone(&self.clock);
        let started = Instant::now();

        let snapshot = tokio::time::timeout(
            crate::health_util::HEALTH_TIMEOUT,
            tokio::task::spawn_blocking(move || {
                read_snapshot(&connection_id, engine, &path, clock.as_ref(), started)
            }),
        )
        .await
        .map_err(|_| {
            DomainError::new(
                "health.timeout",
                "La lectura de salud de SQLite tardó más de cinco segundos",
            )
        })?
        .map_err(|error| {
            DomainError::new(
                "health.join-failed",
                "La lectura de salud de SQLite se interrumpió",
            )
            .with_detail("cause", error.to_string())
        })??;

        ensure_active(ctx)?;
        Ok(snapshot)
    }
}

#[async_trait::async_trait]
impl QueryStatsReader for SqliteHealth {
    async fn page(
        &self,
        _profile: &ConnectionProfile,
        _secrets: &ConnectionSecrets,
        _filter: &QueryStatsFilter,
        _ctx: &Ctx,
    ) -> AppResult<QueryStatPage> {
        Err(DomainError::new(
            "health.unavailable",
            "SQLite no guarda estadísticas de consultas del motor; usa el historial local cuando esté disponible",
        )
        .with_detail("metric", "queries")
        .with_detail("reason", "unsupported"))
    }
}

fn read_snapshot(
    connection_id: &arka_db_core::connections::ConnectionId,
    engine: arka_db_core::connections::EngineKind,
    path: &str,
    clock: &dyn Clock,
    started: Instant,
) -> AppResult<HealthSnapshot> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| {
        sqlite_error(
            "sqlite.open_failed",
            "No se pudo abrir el archivo SQLite en solo lectura",
            error,
        )
    })?;

    let server_version: String = connection
        .query_row("SELECT sqlite_version()", [], |row| row.get(0))
        .map_err(|error| {
            sqlite_error(
                "sqlite.health_failed",
                "No se pudo leer la versión de SQLite",
                error,
            )
        })?;

    let mut gaps = vec![
        MetricGap::new(
            "connections.sessions",
            MetricGapReason::Unsupported,
            "SQLite no tiene sesiones remotas",
        ),
        MetricGap::new(
            "activity",
            MetricGapReason::Unsupported,
            "SQLite no expone actividad acumulada del servidor",
        ),
        MetricGap::new(
            "locks",
            MetricGapReason::Unsupported,
            "SQLite no expone bloqueos de servidor; hay bloqueo de archivo",
        ),
        MetricGap::new(
            "cache",
            MetricGapReason::Unsupported,
            "SQLite no publica una tasa de acierto de caché",
        ),
        MetricGap::new(
            "server.uptime",
            MetricGapReason::Unsupported,
            "SQLite es un archivo local, sin uptime de servidor",
        ),
    ];

    let mut sizes = Vec::new();
    let page_count = connection
        .query_row("PRAGMA page_count", [], |row| row.get::<_, i64>(0))
        .ok();
    let page_size = connection
        .query_row("PRAGMA page_size", [], |row| row.get::<_, i64>(0))
        .ok();
    match (page_count, page_size) {
        (Some(pages), Some(size)) => {
            let bytes = u64::try_from(pages)
                .unwrap_or(0)
                .saturating_mul(u64::try_from(size).unwrap_or(0));
            sizes.push(SizeStat::new(SizeScope::Database, "main", bytes, None)?);
        }
        _ => gaps.push(MetricGap::new(
            "sizes.database",
            MetricGapReason::Unsupported,
            "SQLite no devolvió page_count/page_size",
        )),
    }

    if let Ok(rows) = read_databases(&connection) {
        for (name, file) in rows {
            if name == "main" {
                continue;
            }
            if let Ok(metadata) = std::fs::metadata(&file) {
                sizes.push(SizeStat::new(
                    SizeScope::Database,
                    name,
                    metadata.len(),
                    None,
                )?);
            }
        }
    }

    match read_table_sizes(&connection) {
        Ok(tables) => {
            for (name, bytes) in tables {
                sizes.push(SizeStat::new(
                    SizeScope::Table,
                    name,
                    u64::try_from(bytes).unwrap_or(0),
                    None,
                )?);
            }
        }
        Err(_) => gaps.push(MetricGap::new(
            "sizes.tables",
            MetricGapReason::Unsupported,
            "Esta compilación de SQLite no ofrece dbstat",
        )),
    }

    if let Ok(wal) = std::fs::metadata(format!("{path}-wal")) {
        sizes.push(SizeStat::new(SizeScope::Wal, "wal", wal.len(), None)?);
    }

    HealthSnapshot::new(
        connection_id.clone(),
        engine,
        clock.now(),
        HealthStatus::Online,
        elapsed_ms(started),
        server_version,
        None,
        ConnectionStats::new(0, 1, 0, 0, 0, 0, 0),
        QueryActivity::new(0, 0, 0, 0, 0, 0, 0, 0),
        sizes,
        Vec::new(),
        None,
        gaps,
    )
}

fn read_databases(connection: &Connection) -> AppResult<Vec<(String, String)>> {
    let mut statement = connection
        .prepare("PRAGMA database_list")
        .map_err(|error| {
            sqlite_error(
                "sqlite.health_failed",
                "No se pudieron listar las bases SQLite",
                error,
            )
        })?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(1)?, row.get::<_, String>(2)?))
        })
        .map_err(|error| {
            sqlite_error(
                "sqlite.health_failed",
                "No se pudieron listar las bases SQLite",
                error,
            )
        })?;
    let mut databases = Vec::new();
    for row in rows {
        databases.push(row.map_err(|error| {
            sqlite_error(
                "sqlite.health_failed",
                "No se pudieron listar las bases SQLite",
                error,
            )
        })?);
    }
    Ok(databases)
}

fn read_table_sizes(connection: &Connection) -> AppResult<Vec<(String, i64)>> {
    let mut statement = connection
        .prepare(
            "SELECT name, SUM(pgsize) AS bytes
             FROM dbstat
             WHERE name IN (
                 SELECT name FROM sqlite_master
                 WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
             )
             GROUP BY name
             ORDER BY bytes DESC
             LIMIT 5",
        )
        .map_err(|error| sqlite_error("sqlite.health_failed", "No se pudo leer dbstat", error))?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })
        .map_err(|error| sqlite_error("sqlite.health_failed", "No se pudo leer dbstat", error))?;
    let mut sizes = Vec::new();
    for row in rows {
        sizes.push(row.map_err(|error| {
            sqlite_error("sqlite.health_failed", "No se pudo leer dbstat", error)
        })?);
    }
    Ok(sizes)
}

fn sqlite_error(code: &'static str, message: &'static str, error: rusqlite::Error) -> DomainError {
    DomainError::new(code, message).with_detail("cause", error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use arka_db_core::connections::{ConnectionId, ConnectionName, Environment, SqlitePath};
    use arka_db_core::shared::Timestamp;

    struct FixedClock;
    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_unix_millis(42)
        }
    }

    fn profile(path: &str) -> ConnectionProfile {
        ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            SqlitePath::new(path).expect("ruta"),
            Environment::Dev,
        )
        .expect("perfil")
    }

    #[tokio::test]
    async fn f_15_1_sqlite_snapshot_reads_version_and_size_and_declares_gaps() {
        let directory = tempfile::tempdir().expect("dir");
        let path = directory.path().join("shop.db");
        let connection = Connection::open(&path).expect("abrir");
        connection
            .execute_batch("CREATE TABLE orders (id INTEGER PRIMARY KEY, total INTEGER); INSERT INTO orders VALUES (1, 10);")
            .expect("crear");

        let health = SqliteHealth::new(Arc::new(FixedClock));
        let snapshot = health
            .snapshot(
                &profile(path.to_str().expect("ruta")),
                &ConnectionSecrets::default(),
                &Ctx::new(),
            )
            .await
            .expect("snapshot SQLite");

        assert!(!snapshot.server_version().is_empty());
        assert_eq!(snapshot.status(), HealthStatus::Online);
        assert_eq!(snapshot.connections().max(), 1);
        assert_eq!(snapshot.captured_at().as_unix_millis(), 42);
        assert!(snapshot
            .sizes()
            .iter()
            .any(|size| size.scope() == SizeScope::Database));
        assert!(snapshot
            .unavailable()
            .iter()
            .any(|gap| gap.metric() == "locks"));
    }

    #[tokio::test]
    async fn f_15_2_sqlite_does_not_invent_query_stats() {
        let directory = tempfile::tempdir().expect("dir");
        let path = directory.path().join("shop.db");
        Connection::open(&path).expect("abrir");
        let health = SqliteHealth::new(Arc::new(FixedClock));

        let error = health
            .page(
                &profile(path.to_str().expect("ruta")),
                &ConnectionSecrets::default(),
                &QueryStatsFilter::new(0, arka_db_core::health::QueryStatOrder::Recent, 10, 0),
                &Ctx::new(),
            )
            .await
            .expect_err("SQLite no tiene estadísticas del motor");

        assert_eq!(error.code(), "health.unavailable");
        assert_eq!(
            error.details().get("reason").map(String::as_str),
            Some("unsupported")
        );
    }
}
