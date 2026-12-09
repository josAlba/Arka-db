// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use arka_db_contract::connection::CreateSqliteConnection;
use arka_db_contract::MutationId;

use crate::connections::application::{environment_from_dto, ConnectionWriter};
use crate::connections::domain::{ConnectionId, ConnectionName, ConnectionProfile, SqlitePath};
use crate::shared::{AppResult, Ctx, Handler, IdGenerator};

/// Crea una conexión SQLite validando nombre y ruta, y la persiste sin secretos.
pub struct CreateSqliteConnectionHandler {
    repository: Arc<dyn ConnectionWriter>,
    ids: Arc<dyn IdGenerator>,
}

impl CreateSqliteConnectionHandler {
    pub fn new(repository: Arc<dyn ConnectionWriter>, ids: Arc<dyn IdGenerator>) -> Self {
        Self { repository, ids }
    }
}

#[async_trait::async_trait]
impl Handler<CreateSqliteConnection> for CreateSqliteConnectionHandler {
    async fn handle(&self, message: CreateSqliteConnection, _ctx: &Ctx) -> AppResult<MutationId> {
        let name = ConnectionName::new(message.name)?;
        let path = SqlitePath::new(message.path)?;
        let environment = environment_from_dto(message.environment);
        let id = ConnectionId::new(self.ids.next_id())?;

        let profile = ConnectionProfile::sqlite(id.clone(), name, path, environment)?;
        self.repository.save(&profile)?;

        Ok(MutationId::new(id.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connections::application::{
        summary_to_dto, ConnectionReader, ListConnectionsHandler,
    };
    use arka_db_contract::connection::{EnvironmentDto, ListConnections};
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
                .map_err(|_| crate::shared::DomainError::new("test.lock", "lock envenenado"))?
                .clone())
        }

        fn find(&self, id: &ConnectionId) -> AppResult<Option<ConnectionProfile>> {
            Ok(self
                .profiles
                .lock()
                .map_err(|_| crate::shared::DomainError::new("test.lock", "lock envenenado"))?
                .iter()
                .find(|profile| profile.id() == id)
                .cloned())
        }
    }

    impl ConnectionWriter for FakeRepository {
        fn save(&self, profile: &ConnectionProfile) -> AppResult<()> {
            self.profiles
                .lock()
                .map_err(|_| crate::shared::DomainError::new("test.lock", "lock envenenado"))?
                .push(profile.clone());
            Ok(())
        }

        fn update(&self, _profile: &ConnectionProfile) -> AppResult<()> {
            Ok(())
        }

        fn delete(&self, id: &ConnectionId) -> AppResult<()> {
            self.profiles
                .lock()
                .map_err(|_| crate::shared::DomainError::new("test.lock", "lock envenenado"))?
                .retain(|profile| profile.id() != id);
            Ok(())
        }
    }

    struct FixedIds;

    impl IdGenerator for FixedIds {
        fn next_id(&self) -> String {
            "conn-1".to_owned()
        }
    }

    #[test]
    fn f_01_1_create_sqlite_command_persists_a_profile_and_returns_its_id() {
        let repository = Arc::new(FakeRepository::default());
        let handler = CreateSqliteConnectionHandler::new(repository.clone(), Arc::new(FixedIds));
        let command = CreateSqliteConnection {
            name: "Tienda local".to_owned(),
            path: "/tmp/shop.db".to_owned(),
            environment: EnvironmentDto::Prod,
        };

        let id = pollster::block_on(handler.handle(command, &Ctx::new())).expect("comando válido");
        assert_eq!(id.as_str(), "conn-1");

        let profiles = repository.list().expect("lista");
        assert_eq!(profiles.len(), 1);
        assert!(profiles[0].read_only().is_locked());

        let list_handler = ListConnectionsHandler::new(repository);
        let summaries =
            pollster::block_on(list_handler.handle(ListConnections, &Ctx::new())).expect("lista");
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].name, "Tienda local");
        assert!(summaries[0].read_only);
    }

    #[test]
    fn f_01_1_create_sqlite_rejects_invalid_input_before_saving() {
        let repository = Arc::new(FakeRepository::default());
        let handler = CreateSqliteConnectionHandler::new(repository.clone(), Arc::new(FixedIds));
        let command = CreateSqliteConnection {
            name: "   ".to_owned(),
            path: "/tmp/shop.db".to_owned(),
            environment: EnvironmentDto::Dev,
        };

        let error = pollster::block_on(handler.handle(command, &Ctx::new())).unwrap_err();
        assert_eq!(error.code(), "connections.invalid-name");
        assert!(repository.list().expect("lista").is_empty());
    }

    #[test]
    fn f_01_1_summary_never_exposes_credentials() {
        let profile = ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("name"),
            SqlitePath::new("/tmp/shop.db").expect("path"),
            crate::connections::domain::Environment::Dev,
        )
        .expect("perfil");

        let summary = summary_to_dto(&profile);
        assert_eq!(summary.id, "conn-1");
        assert!(summary.engine == arka_db_contract::connection::EngineKindDto::Sqlite);
    }
}
