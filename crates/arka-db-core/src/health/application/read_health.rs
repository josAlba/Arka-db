// SPDX-License-Identifier: GPL-3.0-or-later

//! Leer el snapshot de salud de una conexión (F-15.1).

use std::sync::Arc;

use arka_db_contract::health::{HealthSnapshotDto, ReadHealth};

use crate::connections::application::{ConnectionReader, SecretReader};
use crate::connections::domain::ConnectionId;
use crate::health::application::{snapshot_to_dto, HealthReader};
use crate::shared::{AppResult, Ctx, DomainError, Handler};

pub struct ReadHealthHandler {
    repository: Arc<dyn ConnectionReader>,
    secrets: Arc<dyn SecretReader>,
    reader: Arc<dyn HealthReader>,
}

impl ReadHealthHandler {
    pub fn new(
        repository: Arc<dyn ConnectionReader>,
        secrets: Arc<dyn SecretReader>,
        reader: Arc<dyn HealthReader>,
    ) -> Self {
        Self {
            repository,
            secrets,
            reader,
        }
    }
}

#[async_trait::async_trait]
impl Handler<ReadHealth> for ReadHealthHandler {
    async fn handle(&self, message: ReadHealth, ctx: &Ctx) -> AppResult<HealthSnapshotDto> {
        let connection = ConnectionId::new(message.connection)?;
        let profile = self.repository.find(&connection)?.ok_or_else(|| {
            DomainError::new(
                "health.connection-not-found",
                "La conexión no existe en el espacio de trabajo",
            )
            .with_detail("connection", connection.as_str())
        })?;

        let secrets = self.secrets.resolve(&profile)?;
        let snapshot = self.reader.snapshot(&profile, &secrets, ctx).await?;
        Ok(snapshot_to_dto(&snapshot))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_contract::health::MetricGapReasonDto;

    use crate::connections::application::fakes::{FakeRepository, FakeSecrets};
    use crate::connections::application::ConnectionWriter;
    use crate::connections::domain::{
        ConnectionName, ConnectionProfile, ConnectionSecrets, Environment, SqlitePath,
    };
    use crate::health::domain::{
        CacheStats, ConnectionStats, HealthSnapshot, HealthStatus, LockInfo, MetricGap,
        MetricGapReason, QueryActivity, SizeScope, SizeStat,
    };
    use crate::shared::Timestamp;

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

    fn snapshot() -> HealthSnapshot {
        HealthSnapshot::new(
            ConnectionId::new("conn-1").expect("id"),
            crate::connections::domain::EngineKind::Sqlite,
            Timestamp::from_unix_millis(1_700_000_000_000),
            HealthStatus::Online,
            7,
            "3.45.0",
            Some(120),
            ConnectionStats::new(3, 10, 1, 2, 0, 4, 5),
            QueryActivity::new(1, 0, 8, 6, 2, 1, 900, 300),
            vec![SizeStat::new(SizeScope::Database, "shop", 4096, None).expect("tamaño")],
            vec![LockInfo::new(
                9,
                Some("arka".to_owned()),
                Some("orders".to_owned()),
                "RowLock",
                true,
                None,
                None,
            )
            .expect("bloqueo")],
            Some(CacheStats::new(0.75, 3, 1).expect("caché")),
            vec![
                MetricGap::new(
                    "locks",
                    MetricGapReason::Unsupported,
                    "SQLite no expone bloqueos de servidor",
                ),
                MetricGap::new(
                    "sizes.tables",
                    MetricGapReason::Permission,
                    "El usuario no puede leer el catálogo de tamaños",
                ),
            ],
        )
        .expect("snapshot")
    }

    fn handler(reader: Arc<dyn HealthReader>) -> ReadHealthHandler {
        let repository = Arc::new(FakeRepository::default());
        let profile = ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            SqlitePath::new("/tmp/shop.db").expect("ruta"),
            Environment::Dev,
        )
        .expect("perfil");
        repository.save(&profile).expect("guardar perfil");
        ReadHealthHandler::new(repository, Arc::new(FakeSecrets::default()), reader)
    }

    #[test]
    fn f_15_1_snapshot_maps_every_section_and_gap() {
        let handler = handler(Arc::new(FixedHealth(snapshot())));

        let dto = pollster::block_on(handler.handle(
            ReadHealth {
                connection: "conn-1".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect("snapshot válido");

        assert_eq!(dto.connection, "conn-1");
        assert_eq!(
            dto.engine,
            arka_db_contract::connection::EngineKindDto::Sqlite
        );
        assert_eq!(dto.captured_at_unix_ms, 1_700_000_000_000);
        assert_eq!(
            dto.status,
            arka_db_contract::health::HealthStatusDto::Online
        );
        assert_eq!(dto.latency_ms, 7);
        assert_eq!(dto.server_version, "3.45.0");
        assert_eq!(dto.uptime_seconds, Some(120));
        assert_eq!(dto.connections.current, 3);
        assert_eq!(dto.connections.max, 10);
        assert_eq!(dto.connections.rejected, 4);
        assert_eq!(dto.activity.transactions, 8);
        assert_eq!(dto.activity.rows_read, 900);
        assert_eq!(
            dto.sizes[0].scope,
            arka_db_contract::health::SizeScopeDto::Database
        );
        assert_eq!(dto.locks[0].mode, "RowLock");
        assert_eq!(dto.cache.expect("caché").hit_ratio, 0.75);
        assert_eq!(dto.unavailable.len(), 2);
        assert_eq!(dto.unavailable[0].metric, "locks");
        assert_eq!(dto.unavailable[0].reason, MetricGapReasonDto::Unsupported);
        assert_eq!(dto.unavailable[1].metric, "sizes.tables");
        assert_eq!(dto.unavailable[1].reason, MetricGapReasonDto::Permission);
    }

    #[test]
    fn f_15_1_unknown_connection_fails_with_a_stable_code() {
        let handler = handler(Arc::new(FixedHealth(snapshot())));

        let error = pollster::block_on(handler.handle(
            ReadHealth {
                connection: "conn-404".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect_err("la conexión no existe");

        assert_eq!(error.code(), "health.connection-not-found");
        assert_eq!(
            error.details().get("connection").map(String::as_str),
            Some("conn-404")
        );
    }
}
