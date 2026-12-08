// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use arka_db_contract::map::ServerMapDto;

use crate::catalog::application::CatalogReader;
use crate::catalog::domain::{CatalogSnapshot, TableKind};
use crate::connections::application::{ConnectionReader, SecretReader};
use crate::map::application::map_to_dto;
use crate::map::domain::{DatabaseNode, DatabaseStatus, ServerMap, ServerNode, ServerStatus};
use crate::shared::{AppResult, Clock, Ctx, Handler};

pub struct ServerMapHandler {
    repository: Arc<dyn ConnectionReader>,
    reader: Arc<dyn CatalogReader>,
    clock: Arc<dyn Clock>,
    secrets: Arc<dyn SecretReader>,
}

impl ServerMapHandler {
    pub fn new(
        repository: Arc<dyn ConnectionReader>,
        reader: Arc<dyn CatalogReader>,
        clock: Arc<dyn Clock>,
        secrets: Arc<dyn SecretReader>,
    ) -> Self {
        Self {
            repository,
            reader,
            clock,
            secrets,
        }
    }
}

#[async_trait::async_trait]
impl Handler<arka_db_contract::map::ServerMapQuery> for ServerMapHandler {
    async fn handle(
        &self,
        _message: arka_db_contract::map::ServerMapQuery,
        _ctx: &Ctx,
    ) -> AppResult<ServerMapDto> {
        let profiles = self.repository.list()?;
        let generated_at = self.clock.now();
        let mut servers = Vec::with_capacity(profiles.len());

        for profile in profiles {
            let started_at = self.clock.now();
            // Un llavero bloqueado se ve como error de ese servidor, no tumba el mapa.
            let snapshot = match self.secrets.resolve(&profile) {
                Ok(secrets) => self.reader.snapshot(&profile, &secrets).await,
                Err(error) => Err(error),
            };
            match snapshot {
                Ok(snapshot) => {
                    let latency_ms = elapsed_ms(started_at, self.clock.now());
                    let databases = databases_from_snapshot(&snapshot)?;
                    let node = ServerNode::new(
                        profile.id().clone(),
                        profile.name().as_str(),
                        profile.engine(),
                        profile.environment(),
                        ServerStatus::Online,
                        profile.read_only().is_locked(),
                        Some(latency_ms),
                        databases,
                        None,
                    )?;
                    servers.push(node);
                }
                Err(error) => {
                    let latency_ms = elapsed_ms(started_at, self.clock.now());
                    let node = ServerNode::new(
                        profile.id().clone(),
                        profile.name().as_str(),
                        profile.engine(),
                        profile.environment(),
                        ServerStatus::Error,
                        profile.read_only().is_locked(),
                        Some(latency_ms),
                        Vec::new(),
                        Some(error.message().to_owned()),
                    )?;
                    servers.push(node);
                }
            }
        }

        let map = ServerMap::new(servers, generated_at)?;
        Ok(map_to_dto(&map))
    }
}

fn elapsed_ms(start: crate::shared::Timestamp, end: crate::shared::Timestamp) -> u32 {
    let elapsed = end.as_unix_millis().saturating_sub(start.as_unix_millis());
    u32::try_from(elapsed).unwrap_or(u32::MAX)
}

fn databases_from_snapshot(snapshot: &CatalogSnapshot) -> AppResult<Vec<DatabaseNode>> {
    snapshot
        .databases()
        .iter()
        .map(|database| {
            let tables = database
                .schemas()
                .iter()
                .flat_map(|schema| schema.tables())
                .filter(|table| table.kind() == TableKind::Table)
                .count() as u64;
            let views = database
                .schemas()
                .iter()
                .flat_map(|schema| schema.tables())
                .filter(|table| table.kind() == TableKind::View)
                .count() as u64;

            DatabaseNode::new(database.name(), tables, views, DatabaseStatus::Online)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::domain::{CatalogState, Column, Database, Schema, Table};
    use crate::connections::application::ConnectionWriter;
    use crate::connections::domain::{
        ConnectionId, ConnectionName, ConnectionProfile, Environment, SqlitePath,
    };
    use crate::shared::{DomainError, Timestamp};
    use arka_db_contract::map::{ServerMapQuery, ServerStatusDto};
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeRepository {
        profiles: Mutex<Vec<ConnectionProfile>>,
    }

    impl ConnectionReader for FakeRepository {
        fn list(&self) -> AppResult<Vec<ConnectionProfile>> {
            Ok(self
                .profiles
                .lock()
                .map_err(|_| DomainError::new("test.lock", "lock"))?
                .clone())
        }

        fn find(&self, id: &ConnectionId) -> AppResult<Option<ConnectionProfile>> {
            Ok(self
                .profiles
                .lock()
                .map_err(|_| DomainError::new("test.lock", "lock"))?
                .iter()
                .find(|profile| profile.id() == id)
                .cloned())
        }
    }

    impl ConnectionWriter for FakeRepository {
        fn save(&self, profile: &ConnectionProfile) -> AppResult<()> {
            self.profiles
                .lock()
                .map_err(|_| DomainError::new("test.lock", "lock"))?
                .push(profile.clone());
            Ok(())
        }

        fn update(&self, _profile: &ConnectionProfile) -> AppResult<()> {
            Ok(())
        }

        fn delete(&self, id: &ConnectionId) -> AppResult<()> {
            self.profiles
                .lock()
                .map_err(|_| DomainError::new("test.lock", "lock"))?
                .retain(|profile| profile.id() != id);
            Ok(())
        }
    }

    struct FakeReader {
        result: Result<CatalogSnapshot, DomainError>,
    }

    #[async_trait::async_trait]
    impl CatalogReader for FakeReader {
        async fn snapshot(
            &self,
            _profile: &ConnectionProfile,
            _secrets: &crate::connections::domain::ConnectionSecrets,
        ) -> AppResult<CatalogSnapshot> {
            self.result.clone()
        }
    }

    struct FixedClock;

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_unix_millis(1_000)
        }
    }

    fn profile(name: &str) -> ConnectionProfile {
        ConnectionProfile::sqlite(
            ConnectionId::new(format!("conn-{name}")).expect("id"),
            ConnectionName::new(name).expect("name"),
            SqlitePath::new("/tmp/shop.db").expect("path"),
            Environment::Dev,
        )
        .expect("perfil")
    }

    fn snapshot(connection: &ConnectionProfile) -> CatalogSnapshot {
        let column = Column::new("id", 1, "INTEGER", false, true, None).expect("columna");
        let table = Table::new(
            "customers",
            TableKind::Table,
            vec![column],
            vec!["id".to_owned()],
            vec![],
        )
        .expect("tabla");
        let schema = Schema::new("main", vec![table]).expect("esquema");
        let database = Database::new("main", vec![schema]).expect("base");

        CatalogSnapshot::new(
            connection.id().clone(),
            connection.engine(),
            "3.45.0",
            vec![database],
            Timestamp::from_unix_millis(1_000),
            CatalogState::Fresh,
        )
        .expect("snapshot")
    }

    #[test]
    fn f_03_1_map_reports_online_servers_with_their_databases() {
        let repository = Arc::new(FakeRepository::default());
        let connection = profile("Tienda");
        repository.save(&connection).expect("save");
        let reader = Arc::new(FakeReader {
            result: Ok(snapshot(&connection)),
        });
        let handler = ServerMapHandler::new(
            repository,
            reader,
            Arc::new(FixedClock),
            Arc::new(crate::connections::application::fakes::FakeSecrets::default()),
        );

        let map = pollster::block_on(handler.handle(ServerMapQuery, &Ctx::new())).expect("mapa");

        assert_eq!(map.servers.len(), 1);
        assert_eq!(map.servers[0].status, ServerStatusDto::Online);
        assert_eq!(map.servers[0].databases.len(), 1);
        assert_eq!(map.servers[0].databases[0].tables, 1);
    }

    #[test]
    fn f_03_4_map_surfaces_catalog_errors_without_losing_the_server() {
        let repository = Arc::new(FakeRepository::default());
        repository.save(&profile("Rota")).expect("save");
        let reader = Arc::new(FakeReader {
            result: Err(DomainError::new("sqlite.open_failed", "No se pudo abrir")),
        });
        let handler = ServerMapHandler::new(
            repository,
            reader,
            Arc::new(FixedClock),
            Arc::new(crate::connections::application::fakes::FakeSecrets::default()),
        );

        let map = pollster::block_on(handler.handle(ServerMapQuery, &Ctx::new())).expect("mapa");

        assert_eq!(map.servers.len(), 1);
        assert_eq!(map.servers[0].status, ServerStatusDto::Error);
        assert_eq!(
            map.servers[0].last_error.as_deref(),
            Some("No se pudo abrir")
        );
    }
}
