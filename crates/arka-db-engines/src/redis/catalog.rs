// SPDX-License-Identifier: GPL-3.0-or-later

use arka_db_core::catalog::application::CatalogReader;
use arka_db_core::catalog::{
    CatalogSnapshot, CatalogState, Column, Database, Schema, Table, TableKind,
};
use arka_db_core::connections::ConnectionProfile;
use arka_db_core::shared::{AppResult, Clock, DomainError};
use std::sync::Arc;

pub struct RedisCatalogReader {
    clock: Arc<dyn Clock>,
}
impl RedisCatalogReader {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self { clock }
    }
}

#[async_trait::async_trait]
impl CatalogReader for RedisCatalogReader {
    async fn snapshot(&self, profile: &ConnectionProfile) -> AppResult<CatalogSnapshot> {
        let target = profile.location().server_target().ok_or_else(|| {
            DomainError::new(
                "redis.invalid-location",
                "La conexión Redis no tiene destino de red",
            )
        })?;
        let client = redis::Client::open(format!("redis://{}:{}/", target.host(), target.port()))
            .map_err(redis_error)?;
        let mut connection = client
            .get_multiplexed_async_connection()
            .await
            .map_err(redis_error)?;
        let _: String = redis::cmd("PING")
            .query_async(&mut connection)
            .await
            .map_err(redis_error)?;
        let info: String = redis::cmd("INFO")
            .arg("server")
            .query_async(&mut connection)
            .await
            .map_err(redis_error)?;
        let version = info
            .lines()
            .find_map(|line| line.strip_prefix("redis_version:"))
            .unwrap_or("unknown")
            .trim()
            .to_owned();
        let keys: i64 = redis::cmd("DBSIZE")
            .query_async(&mut connection)
            .await
            .map_err(redis_error)?;
        let columns = vec![
            Column::new("key", 1, "REDIS_KEY", false, true, None)?,
            Column::new("value", 2, "REDIS_VALUE", true, false, None)?,
            Column::new("ttl", 3, "MILLISECONDS", true, false, None)?,
        ];
        let table = Table::new(
            "keys",
            TableKind::Table,
            columns,
            vec!["key".to_owned()],
            vec![],
        )?;
        let schema = Schema::new("db0", vec![table])?;
        let database = Database::new(format!("db0 ({keys} keys)"), vec![schema])?;
        Ok(CatalogSnapshot::new(
            profile.id().clone(),
            profile.engine(),
            version,
            vec![database],
            self.clock.now(),
            CatalogState::Fresh,
        )?)
    }
}

fn redis_error(error: redis::RedisError) -> DomainError {
    DomainError::new("redis.connection-failed", "No se pudo consultar Redis")
        .with_detail("cause", error.to_string())
}
