// SPDX-License-Identifier: GPL-3.0-or-later

use crate::catalog::domain::CatalogSnapshot;
use crate::connections::domain::{ConnectionProfile, ConnectionSecrets};
use crate::shared::AppResult;

/// Puerto de introspección. Cada motor implementa el suyo en `arka-db-engines`.
#[async_trait::async_trait]
pub trait CatalogReader: Send + Sync {
    async fn snapshot(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
    ) -> AppResult<CatalogSnapshot>;
}
