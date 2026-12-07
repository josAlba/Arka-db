// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use arka_db_core::catalog::application::CatalogReader;
use arka_db_core::catalog::domain::CatalogSnapshot;
use arka_db_core::connections::domain::{ConnectionProfile, EngineKind};
use arka_db_core::connections::{ConnectionSecrets, ServerTarget, TlsMode};
use arka_db_core::shared::{AppResult, Clock, DomainError};

use crate::tunnel::{Tunnel, TunnelSettings};
use crate::{
    InfluxDbCatalogReader, MysqlCatalogReader, PostgresCatalogReader, RedisCatalogReader,
    SqliteCatalogReader,
};

/// Selecciona el adaptador de catálogo según el motor y abre el túnel SSH si hace falta.
pub struct CatalogReaderRouter {
    sqlite: SqliteCatalogReader,
    mysql: MysqlCatalogReader,
    postgres: PostgresCatalogReader,
    influxdb: InfluxDbCatalogReader,
    redis: RedisCatalogReader,
    tunnels: TunnelSettings,
}

impl CatalogReaderRouter {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            sqlite: SqliteCatalogReader::new(Arc::clone(&clock)),
            mysql: MysqlCatalogReader::new(Arc::clone(&clock)),
            postgres: PostgresCatalogReader::new(Arc::clone(&clock)),
            influxdb: InfluxDbCatalogReader::new(Arc::clone(&clock)),
            redis: RedisCatalogReader::new(clock),
            tunnels: TunnelSettings::default(),
        }
    }

    pub fn with_tunnel_settings(mut self, tunnels: TunnelSettings) -> Self {
        self.tunnels = tunnels;
        self
    }

    async fn direct(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
    ) -> AppResult<CatalogSnapshot> {
        match profile.engine() {
            EngineKind::Sqlite => self.sqlite.snapshot(profile, secrets).await,
            EngineKind::MySql | EngineKind::MariaDb => self.mysql.snapshot(profile, secrets).await,
            EngineKind::Postgres => self.postgres.snapshot(profile, secrets).await,
            EngineKind::InfluxDb => self.influxdb.snapshot(profile, secrets).await,
            EngineKind::Redis => self.redis.snapshot(profile, secrets).await,
            engine => Err(DomainError::new(
                "engine.not-implemented",
                "Este motor todavía no tiene adaptador de catálogo",
            )
            .with_detail("engine", engine.display_name())),
        }
    }
}

#[async_trait::async_trait]
impl CatalogReader for CatalogReaderRouter {
    async fn snapshot(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
    ) -> AppResult<CatalogSnapshot> {
        let (Some(ssh), Some(target)) = (profile.ssh(), profile.location().server_target()) else {
            return self.direct(profile, secrets).await;
        };
        if profile.tls() == TlsMode::VerifyFull {
            return Err(DomainError::new(
                "ssh.tls-verify-unsupported",
                "«Verificar certificado» no funciona aún con túnel SSH: usa «Obligatorio»",
            ));
        }
        let tunnel =
            Tunnel::open(ssh, target.host(), target.port(), secrets, &self.tunnels).await?;
        let local = ServerTarget::new(
            "127.0.0.1",
            tunnel.local_port,
            target.database().map(str::to_owned),
            target.username().map(str::to_owned),
        )?;
        self.direct(&profile.clone().redirected(local), secrets)
            .await
    }
}
