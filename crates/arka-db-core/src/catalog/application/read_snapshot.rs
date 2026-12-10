// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use arka_db_contract::catalog::{CatalogSnapshotDto, ReadCatalog, RefreshCatalog};

use crate::catalog::application::{snapshot_to_dto, CatalogReader};
use crate::connections::application::{ConnectionReader, SecretReader};
use crate::connections::domain::ConnectionId;
use crate::shared::{AppResult, Ctx, DomainError, Handler};

pub struct ReadCatalogHandler {
    repository: Arc<dyn ConnectionReader>,
    reader: Arc<dyn CatalogReader>,
    secrets: Arc<dyn SecretReader>,
}

impl ReadCatalogHandler {
    pub fn new(
        repository: Arc<dyn ConnectionReader>,
        reader: Arc<dyn CatalogReader>,
        secrets: Arc<dyn SecretReader>,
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
    async fn handle(&self, message: ReadCatalog, ctx: &Ctx) -> AppResult<CatalogSnapshotDto> {
        self.load(message.connection, ctx).await
    }
}

#[async_trait::async_trait]
impl Handler<RefreshCatalog> for ReadCatalogHandler {
    async fn handle(&self, message: RefreshCatalog, ctx: &Ctx) -> AppResult<CatalogSnapshotDto> {
        self.load(message.connection, ctx).await
    }
}

impl ReadCatalogHandler {
    /// El motor no cachea: leer y refrescar comparten exactamente la misma introspección.
    async fn load(&self, connection: String, ctx: &Ctx) -> AppResult<CatalogSnapshotDto> {
        let id = ConnectionId::new(connection)?;
        let profile = self.repository.find(&id)?.ok_or_else(|| {
            DomainError::new(
                "catalog.connection-not-found",
                "La conexión no existe en el espacio de trabajo",
            )
            .with_detail("connection", id.as_str())
        })?;

        let secrets = self.secrets.resolve(&profile)?;
        let snapshot = self.reader.snapshot(&profile, &secrets, ctx).await?;
        Ok(snapshot_to_dto(&snapshot))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::atomic::{AtomicU32, Ordering};

    use arka_db_contract::catalog::RefreshCatalog;

    use crate::catalog::domain::{CatalogSnapshot, CatalogState, Database, Schema};
    use crate::connections::application::fakes::{FakeRepository, FakeSecrets};
    use crate::connections::application::ConnectionWriter;
    use crate::connections::domain::{
        ConnectionName, ConnectionProfile, ConnectionSecrets, EngineKind, Environment, SqlitePath,
    };
    use crate::shared::Timestamp;

    struct ChangingReader {
        calls: AtomicU32,
    }

    impl ChangingReader {
        fn new() -> Self {
            Self {
                calls: AtomicU32::new(0),
            }
        }

        fn calls(&self) -> u32 {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait::async_trait]
    impl CatalogReader for ChangingReader {
        async fn snapshot(
            &self,
            profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            ctx: &Ctx,
        ) -> AppResult<CatalogSnapshot> {
            if ctx.is_cancelled() {
                return Err(DomainError::new("catalog.cancelled", "cancelado"));
            }
            let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
            let schema = Schema::new("public", Vec::new())?;
            let database = Database::new(format!("db-{call}"), vec![schema])?;
            CatalogSnapshot::new(
                profile.id().clone(),
                EngineKind::Sqlite,
                format!("v{call}"),
                vec![database],
                Timestamp::from_unix_millis(i64::from(call)),
                CatalogState::Fresh,
            )
        }
    }

    fn handler(reader: Arc<ChangingReader>) -> (ReadCatalogHandler, Arc<FakeRepository>) {
        let repository = Arc::new(FakeRepository::default());
        let profile = ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            SqlitePath::new("/tmp/shop.db").expect("ruta"),
            Environment::Dev,
        )
        .expect("perfil");
        repository.save(&profile).expect("guardar perfil");

        let handler =
            ReadCatalogHandler::new(repository.clone(), reader, Arc::new(FakeSecrets::default()));
        (handler, repository)
    }

    #[test]
    fn f_02_4_refresh_rereads_catalog_and_queries_do_not_mutate() {
        let reader = Arc::new(ChangingReader::new());
        let (handler, repository) = handler(Arc::clone(&reader));
        let ctx = Ctx::new();

        let first = pollster::block_on(handler.handle(
            ReadCatalog {
                connection: "conn-1".to_owned(),
            },
            &ctx,
        ))
        .expect("leer catálogo");
        let second = pollster::block_on(handler.handle(
            RefreshCatalog {
                connection: "conn-1".to_owned(),
            },
            &ctx,
        ))
        .expect("refrescar catálogo");

        // Cada mensaje introspecciona de nuevo: no hay caché en el backend.
        assert_eq!(reader.calls(), 2);
        assert_eq!(first.databases[0].name, "db-1");
        assert_eq!(second.databases[0].name, "db-2");
        assert!(second.refreshed_at_unix_ms > first.refreshed_at_unix_ms);

        // Ambas son queries: el repositorio sigue con el mismo perfil.
        assert_eq!(repository.list().expect("listar").len(), 1);
    }

    #[test]
    fn f_02_4_issue_64_the_handler_forwards_cancellation_to_the_reader() {
        let reader = Arc::new(ChangingReader::new());
        let (handler, _) = handler(Arc::clone(&reader));
        let ctx = Ctx::new();
        ctx.cancel();

        let error = pollster::block_on(handler.handle(
            RefreshCatalog {
                connection: "conn-1".to_owned(),
            },
            &ctx,
        ))
        .expect_err("cancelado");

        assert_eq!(error.code(), "catalog.cancelled");
        assert_eq!(reader.calls(), 0);
    }
}
