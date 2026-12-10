// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use arka_db_contract::map::ServerMapDto;

use crate::catalog::application::CatalogReader;
use crate::catalog::domain::{CatalogSnapshot, TableKind};
use crate::connections::application::{ConnectionReader, SecretReader};
use crate::connections::domain::{ConnectionProfile, ConnectionSecrets};
use crate::map::application::map_to_dto;
use crate::map::domain::{DatabaseNode, DatabaseStatus, ServerMap, ServerNode, ServerStatus};
use crate::shared::{AppResult, Clock, Ctx, DomainError, Handler};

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
        let started_at = self.clock.now();

        // Resolver secretos es barato y local; aun así se hace antes del lote para no mezclar
        // errores de llavero con errores de red. Cada petición recuerda su índice original para
        // reconstruir el mapa en el orden de la lista de conexiones.
        let mut requests: Vec<(ConnectionProfile, ConnectionSecrets)> =
            Vec::with_capacity(profiles.len());
        let mut request_positions = Vec::with_capacity(profiles.len());
        let mut secret_errors: Vec<Option<DomainError>> = vec![None; profiles.len()];
        for (index, profile) in profiles.iter().enumerate() {
            match self.secrets.resolve(profile) {
                Ok(secrets) => {
                    requests.push((profile.clone(), secrets));
                    request_positions.push(index);
                }
                Err(error) => secret_errors[index] = Some(error),
            }
        }

        // Un solo lote: el adaptador decide la concurrencia y el timeout. Los resultados vuelven
        // en el orden de `requests`, no en el de finalización.
        let snapshots = self.reader.snapshots(&requests).await;
        let latency_ms = elapsed_ms(started_at, self.clock.now());

        let mut outcomes: Vec<Option<AppResult<CatalogSnapshot>>> = vec![None; profiles.len()];
        for (position, outcome) in request_positions.into_iter().zip(snapshots) {
            outcomes[position] = Some(outcome);
        }

        let mut servers = Vec::with_capacity(profiles.len());
        for (index, profile) in profiles.into_iter().enumerate() {
            let outcome = outcomes[index].take().unwrap_or_else(|| {
                Err(secret_errors[index].take().unwrap_or_else(|| {
                    DomainError::new(
                        "map.incomplete",
                        "No se pudo resolver el estado de este servidor",
                    )
                }))
            });

            let node = match outcome {
                Ok(snapshot) => {
                    let databases = databases_from_snapshot(&snapshot)?;
                    ServerNode::new(
                        profile.id().clone(),
                        profile.name().as_str(),
                        profile.engine(),
                        profile.environment(),
                        ServerStatus::Online,
                        profile.read_only().is_locked(),
                        Some(latency_ms),
                        databases,
                        None,
                    )?
                }
                Err(error) => ServerNode::new(
                    profile.id().clone(),
                    profile.name().as_str(),
                    profile.engine(),
                    profile.environment(),
                    ServerStatus::Error,
                    profile.read_only().is_locked(),
                    Some(latency_ms),
                    Vec::new(),
                    Some(error.message().to_owned()),
                )?,
            };
            servers.push(node);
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
        ConnectionId, ConnectionName, ConnectionProfile, Environment, SecretKind, SqlitePath,
    };
    use crate::shared::{DomainError, Timestamp};
    use arka_db_contract::map::{ServerMapQuery, ServerStatusDto};
    use std::collections::HashMap;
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
            _secrets: &ConnectionSecrets,
            _ctx: &Ctx,
        ) -> AppResult<CatalogSnapshot> {
            self.result.clone()
        }
    }

    /// Devuelve un resultado distinto por conexión y cuenta las llamadas al lote.
    struct PerProfileReader {
        results: HashMap<String, Result<CatalogSnapshot, DomainError>>,
        batch_calls: Mutex<Vec<Vec<String>>>,
    }

    impl PerProfileReader {
        fn new(results: HashMap<String, Result<CatalogSnapshot, DomainError>>) -> Self {
            Self {
                results,
                batch_calls: Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait::async_trait]
    impl CatalogReader for PerProfileReader {
        async fn snapshot(
            &self,
            profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            _ctx: &Ctx,
        ) -> AppResult<CatalogSnapshot> {
            self.results
                .get(profile.id().as_str())
                .cloned()
                .unwrap_or_else(|| {
                    Err(DomainError::new(
                        "test.unknown-profile",
                        "Perfil sin resultado preparado",
                    ))
                })
        }

        async fn snapshots(
            &self,
            requests: &[(ConnectionProfile, ConnectionSecrets)],
        ) -> Vec<AppResult<CatalogSnapshot>> {
            let ids = requests
                .iter()
                .map(|(profile, _)| profile.id().as_str().to_owned())
                .collect();
            self.batch_calls.lock().expect("lock").push(ids);

            // El contrato del puerto obliga a devolver en el orden de las peticiones.
            requests
                .iter()
                .map(|(profile, _)| {
                    self.results
                        .get(profile.id().as_str())
                        .cloned()
                        .unwrap_or_else(|| {
                            Err(DomainError::new(
                                "test.unknown-profile",
                                "Perfil sin resultado preparado",
                            ))
                        })
                })
                .collect()
        }
    }

    /// Llavero que falla siempre, para comprobar que un error de secreto no tumba el mapa.
    struct BrokenSecrets;

    impl SecretReader for BrokenSecrets {
        fn get(&self, _id: &ConnectionId, _kind: SecretKind) -> AppResult<Option<String>> {
            Err(DomainError::new(
                "connections.keyring-locked",
                "El llavero está bloqueado",
            ))
        }

        fn resolve(&self, _profile: &ConnectionProfile) -> AppResult<ConnectionSecrets> {
            Err(DomainError::new(
                "connections.keyring-locked",
                "El llavero está bloqueado",
            ))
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

    #[test]
    fn f_03_7_map_keeps_profile_order_and_per_server_errors_in_one_batch() {
        let repository = Arc::new(FakeRepository::default());
        let uno = profile("Uno");
        let dos = profile("Dos");
        let tres = profile("Tres");
        repository.save(&uno).expect("save");
        repository.save(&dos).expect("save");
        repository.save(&tres).expect("save");

        let mut results = HashMap::new();
        results.insert(uno.id().as_str().to_owned(), Ok(snapshot(&uno)));
        results.insert(
            dos.id().as_str().to_owned(),
            Err(DomainError::new(
                "postgres.auth_failed",
                "Credenciales inválidas",
            )),
        );
        results.insert(tres.id().as_str().to_owned(), Ok(snapshot(&tres)));
        let reader = Arc::new(PerProfileReader::new(results));

        let handler = ServerMapHandler::new(
            repository,
            reader.clone(),
            Arc::new(FixedClock),
            Arc::new(crate::connections::application::fakes::FakeSecrets::default()),
        );

        let map = pollster::block_on(handler.handle(ServerMapQuery, &Ctx::new())).expect("mapa");

        assert_eq!(map.servers.len(), 3);
        assert_eq!(
            map.servers
                .iter()
                .map(|server| server.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Uno", "Dos", "Tres"],
            "el mapa respeta el orden de las conexiones, no el de finalización"
        );
        assert_eq!(map.servers[0].status, ServerStatusDto::Online);
        assert_eq!(map.servers[1].status, ServerStatusDto::Error);
        assert_eq!(
            map.servers[1].last_error.as_deref(),
            Some("Credenciales inválidas")
        );
        assert_eq!(map.servers[2].status, ServerStatusDto::Online);

        let batches = reader.batch_calls.lock().expect("lock");
        assert_eq!(batches.len(), 1, "se usa un único lote para todo el mapa");
        assert_eq!(batches[0], vec!["conn-Uno", "conn-Dos", "conn-Tres"]);
    }

    #[test]
    fn f_03_4_map_turns_a_secret_error_into_a_server_error() {
        let repository = Arc::new(FakeRepository::default());
        repository.save(&profile("Bloqueada")).expect("save");
        let reader = Arc::new(FakeReader {
            result: Ok(snapshot(&profile("Bloqueada"))),
        });
        let handler = ServerMapHandler::new(
            repository,
            reader,
            Arc::new(FixedClock),
            Arc::new(BrokenSecrets),
        );

        let map = pollster::block_on(handler.handle(ServerMapQuery, &Ctx::new())).expect("mapa");

        assert_eq!(map.servers.len(), 1);
        assert_eq!(map.servers[0].status, ServerStatusDto::Error);
        assert_eq!(
            map.servers[0].last_error.as_deref(),
            Some("El llavero está bloqueado")
        );
    }
}
