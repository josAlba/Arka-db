// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use arka_db_core::catalog::application::CatalogReader;
use arka_db_core::catalog::domain::CatalogSnapshot;
use arka_db_core::connections::domain::{ConnectionProfile, EngineKind};
use arka_db_core::shared::{AppResult, Clock, DomainError};

use crate::{
    InfluxDbCatalogReader, MysqlCatalogReader, PostgresCatalogReader, RedisCatalogReader,
    SqliteCatalogReader,
};

/// Selecciona el adaptador de catálogo según el motor del perfil.
pub struct CatalogReaderRouter {
    sqlite: SqliteCatalogReader,
    mysql: MysqlCatalogReader,
    postgres: PostgresCatalogReader,
    influxdb: InfluxDbCatalogReader,
    redis: RedisCatalogReader,
}

impl CatalogReaderRouter {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            sqlite: SqliteCatalogReader::new(Arc::clone(&clock)),
            mysql: MysqlCatalogReader::new(Arc::clone(&clock)),
            postgres: PostgresCatalogReader::new(Arc::clone(&clock)),
            influxdb: InfluxDbCatalogReader::new(Arc::clone(&clock)),
            redis: RedisCatalogReader::new(clock),
        }
    }
}

#[async_trait::async_trait]
impl CatalogReader for CatalogReaderRouter {
    async fn snapshot(&self, profile: &ConnectionProfile) -> AppResult<CatalogSnapshot> {
        match profile.engine() {
            EngineKind::Sqlite => self.sqlite.snapshot(profile).await,
            EngineKind::MySql | EngineKind::MariaDb => self.mysql.snapshot(profile).await,
            EngineKind::Postgres => self.postgres.snapshot(profile).await,
            EngineKind::InfluxDb => self.influxdb.snapshot(profile).await,
            EngineKind::Redis => self.redis.snapshot(profile).await,
            engine => Err(DomainError::new(
                "engine.not-implemented",
                "Este motor todavía no tiene adaptador de catálogo",
            )
            .with_detail("engine", engine.display_name())),
        }
    }
}
