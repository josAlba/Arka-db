// SPDX-License-Identifier: GPL-3.0-or-later

use arka_db_core::catalog::application::CatalogReader;
use arka_db_core::catalog::{
    CatalogSnapshot, CatalogState, Column, Database, Schema, Table, TableKind,
};
use arka_db_core::connections::ConnectionProfile;
use arka_db_core::connections::ConnectionSecrets;
use arka_db_core::shared::{AppResult, Clock, Ctx};
use std::sync::Arc;

use super::connect::{connect, redis_error};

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
    async fn snapshot(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        _ctx: &Ctx,
    ) -> AppResult<CatalogSnapshot> {
        let (mut connection, index) = connect(profile, secrets).await?;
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
        let schema = Schema::new(format!("db{index}"), vec![table])?;
        let database = Database::new(format!("db{index} ({keys} keys)"), vec![schema])?;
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
