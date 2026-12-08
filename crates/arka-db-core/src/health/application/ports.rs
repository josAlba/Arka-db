// SPDX-License-Identifier: GPL-3.0-or-later

//! Puertos de salud (ADR-0014): snapshot y página de consultas son responsabilidades distintas.

use crate::connections::domain::{ConnectionProfile, ConnectionSecrets};
use crate::health::domain::{HealthSnapshot, QueryStatPage, QueryStatsFilter};
use crate::shared::{AppResult, Ctx};

/// Lectura de un snapshot de salud. Cada motor implementa el suyo en `arka-db-engines`.
#[async_trait::async_trait]
pub trait HealthReader: Send + Sync {
    async fn snapshot(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        ctx: &Ctx,
    ) -> AppResult<HealthSnapshot>;
}

/// Lectura paginada de las consultas del motor.
#[async_trait::async_trait]
pub trait QueryStatsReader: Send + Sync {
    async fn page(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        filter: &QueryStatsFilter,
        ctx: &Ctx,
    ) -> AppResult<QueryStatPage>;
}
