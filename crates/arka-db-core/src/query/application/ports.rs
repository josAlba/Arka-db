// SPDX-License-Identifier: GPL-3.0-or-later

use crate::connections::domain::{ConnectionProfile, ConnectionSecrets};
use crate::query::domain::{QueryOptions, QueryOutcome, SqlStatement};
use crate::shared::{AppResult, Ctx};

/// Puerto de ejecución SQL. Cada motor implementa el suyo en `arka-db-engines`.
///
/// El adaptador emite `query.started` y `query.rows` por `ctx`; este puerto devuelve el
/// resumen final para que la aplicación emita `query.finished`.
#[async_trait::async_trait]
pub trait QueryExecutor: Send + Sync {
    async fn execute(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        statement: &SqlStatement,
        options: QueryOptions,
        ctx: &Ctx,
    ) -> AppResult<QueryOutcome>;
}
