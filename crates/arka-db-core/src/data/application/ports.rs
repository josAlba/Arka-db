// SPDX-License-Identifier: GPL-3.0-or-later

//! Puertos del contexto `data`. Los adaptadores viven en `arka-db-engines`.

use crate::connections::{ConnectionProfile, ConnectionSecrets};
use crate::data::domain::{DataApplyRequest, DataApplyResult, DataPage, PageRequest};
use crate::shared::{AppResult, Ctx};

/// Lectura paginada de filas. Nunca escribe ni abre transacciones de escritura.
#[async_trait::async_trait]
pub trait DataReader: Send + Sync {
    async fn page(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        request: &PageRequest,
        ctx: &Ctx,
    ) -> AppResult<DataPage>;
}

/// Escritura de filas con binding nativo por motor.
///
/// El adaptador vuelve a comprobar la política de solo lectura, la confirmación tipada de
/// producción y la presencia de una PK real en el catálogo: no confía en la UI ni en el handler.
#[async_trait::async_trait]
pub trait DataWriter: Send + Sync {
    async fn apply(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        request: &DataApplyRequest,
        ctx: &Ctx,
    ) -> AppResult<DataApplyResult>;
}
