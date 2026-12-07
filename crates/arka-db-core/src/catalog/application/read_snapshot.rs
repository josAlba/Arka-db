// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use arka_db_contract::catalog::{CatalogSnapshotDto, ReadCatalog};

use crate::catalog::application::{snapshot_to_dto, CatalogReader};
use crate::connections::application::{ConnectionRepository, SecretStore};
use crate::connections::domain::ConnectionId;
use crate::shared::{AppResult, Ctx, DomainError, Handler};

pub struct ReadCatalogHandler {
    repository: Arc<dyn ConnectionRepository>,
    reader: Arc<dyn CatalogReader>,
    secrets: Arc<dyn SecretStore>,
}

impl ReadCatalogHandler {
    pub fn new(
        repository: Arc<dyn ConnectionRepository>,
        reader: Arc<dyn CatalogReader>,
        secrets: Arc<dyn SecretStore>,
    ) -> Self {
        Self {
            repository,
            reader,
            secrets,
        }
    }
}

#[async_trait::async_trait]
impl Handler<ReadCatalog> for ReadCatalogHandler {
    async fn handle(&self, message: ReadCatalog, _ctx: &Ctx) -> AppResult<CatalogSnapshotDto> {
        let id = ConnectionId::new(message.connection)?;
        let profile = self.repository.find(&id)?.ok_or_else(|| {
            DomainError::new(
                "catalog.connection-not-found",
                "La conexión no existe en el espacio de trabajo",
            )
            .with_detail("connection", id.as_str())
        })?;

        let secrets = self.secrets.resolve(&profile)?;
        let snapshot = self.reader.snapshot(&profile, &secrets).await?;
        Ok(snapshot_to_dto(&snapshot))
    }
}
