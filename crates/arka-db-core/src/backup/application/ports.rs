// SPDX-License-Identifier: GPL-3.0-or-later

//! Puertos de copias de seguridad.
//!
//! Los adaptadores comprueban la política de solo lectura antes de ejecutar una restauración y
//! usan el mecanismo del motor; nunca reciben secretos serializados ni los imprimen.

use crate::backup::domain::{BackupArtifact, BackupJob, DumpRequest, RestoreRequest};
use crate::connections::domain::{ConnectionId, ConnectionProfile, ConnectionSecrets};
use crate::shared::{AppResult, Ctx};

/// Ejecuta un dump con el mecanismo del motor.
#[async_trait::async_trait]
pub trait BackupRunner: Send + Sync {
    async fn dump(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        request: &DumpRequest,
        ctx: &Ctx,
    ) -> AppResult<BackupArtifact>;
}

/// Ejecuta una restauración con el mecanismo del motor.
#[async_trait::async_trait]
pub trait RestoreRunner: Send + Sync {
    async fn restore(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        request: &RestoreRequest,
        ctx: &Ctx,
    ) -> AppResult<()>;
}

/// Persistencia del estado de los trabajos.
pub trait BackupJobStore: Send + Sync {
    fn create(&self, job: &BackupJob) -> AppResult<()>;

    fn update(&self, job: &BackupJob) -> AppResult<()>;

    fn get(&self, id: &str) -> AppResult<Option<BackupJob>>;
}

/// Historial de artefactos ya escritos.
///
/// `record` lo usan los handlers al completar un dump o una copia previa; `list` alimenta la
/// consulta `backup.list`. La implementación de referencia vive en `app` y es en memoria.
pub trait BackupHistory: Send + Sync {
    fn list(&self, connection: &ConnectionId) -> AppResult<Vec<BackupArtifact>>;

    fn record(&self, connection: &ConnectionId, artifact: &BackupArtifact) -> AppResult<()>;
}
