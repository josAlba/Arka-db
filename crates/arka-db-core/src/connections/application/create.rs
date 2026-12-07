// SPDX-License-Identifier: GPL-3.0-or-later

//! Crear, probar y personalizar conexiones (F-01).

use std::sync::Arc;

use arka_db_contract::connection::{
    ConnectionDraft, ConnectionTestDto, CreateConnection, EngineKindDto, SshAuthDto,
    TestConnection, TlsModeDto, UpdateAppearance,
};
use arka_db_contract::MutationId;

use crate::catalog::application::CatalogReader;
use crate::connections::application::{environment_from_dto, ConnectionRepository, SecretStore};
use crate::connections::domain::{
    Appearance, ConnectionId, ConnectionName, ConnectionProfile, ConnectionSecrets, SecretKind,
    ServerTarget, SqlitePath, SshAuth, SshTunnel, TlsMode,
};
use crate::shared::{AppResult, Clock, Ctx, DomainError, Handler, IdGenerator};

fn filled(value: Option<String>) -> Option<String> {
    value.filter(|text| !text.is_empty())
}

/// Traduce el borrador a perfil (sin secretos) y secretos (solo en memoria).
fn assemble(
    id: ConnectionId,
    draft: ConnectionDraft,
) -> AppResult<(ConnectionProfile, ConnectionSecrets)> {
    let name = ConnectionName::new(draft.name)?;
    let environment = environment_from_dto(draft.environment);
    let appearance = Appearance::new(filled(draft.color), filled(draft.icon))?;
    let mut secrets = ConnectionSecrets::default();

    if draft.engine == EngineKindDto::Sqlite {
        let path = SqlitePath::new(draft.path)?;
        let profile = ConnectionProfile::sqlite(id, name, path, environment)?;
        return Ok((profile.with_appearance(appearance), secrets));
    }

    let target = ServerTarget::new(
        draft.host.trim(),
        draft.port,
        filled(draft.database),
        filled(draft.username),
    )?;
    let build = match draft.engine {
        EngineKindDto::Mysql => ConnectionProfile::mysql,
        EngineKindDto::Mariadb => ConnectionProfile::mariadb,
        EngineKindDto::Postgres => ConnectionProfile::postgres,
        EngineKindDto::Redis => ConnectionProfile::redis,
        EngineKindDto::Influxdb => ConnectionProfile::influxdb,
        _ => {
            return Err(DomainError::new(
                "engine.not-implemented",
                "Este motor todavía no está disponible",
            ))
        }
    };

    secrets.password = filled(draft.password.map(|secret| secret.0));
    let ssh = match draft.ssh {
        None => None,
        Some(tunnel) => {
            let auth = match tunnel.auth {
                SshAuthDto::Agent => SshAuth::Agent,
                SshAuthDto::Key { path, passphrase } => {
                    secrets.ssh_passphrase = filled(passphrase.map(|secret| secret.0));
                    SshAuth::KeyFile(path)
                }
                SshAuthDto::Password { password } => {
                    secrets.ssh_password = filled(Some(password.0));
                    SshAuth::Password
                }
            };
            Some(SshTunnel::new(tunnel.host, tunnel.port, tunnel.user, auth)?)
        }
    };
    let tls = match draft.tls {
        TlsModeDto::Disable => TlsMode::Disable,
        TlsModeDto::Prefer => TlsMode::Prefer,
        TlsModeDto::Require => TlsMode::Require,
        TlsModeDto::VerifyFull => TlsMode::VerifyFull,
    };

    let profile = build(id, name, target, environment)?
        .with_tls(tls)
        .with_ssh(ssh)
        .with_appearance(appearance);
    Ok((profile, secrets))
}

pub struct CreateConnectionHandler {
    repository: Arc<dyn ConnectionRepository>,
    secrets: Arc<dyn SecretStore>,
    ids: Arc<dyn IdGenerator>,
}

impl CreateConnectionHandler {
    pub fn new(
        repository: Arc<dyn ConnectionRepository>,
        secrets: Arc<dyn SecretStore>,
        ids: Arc<dyn IdGenerator>,
    ) -> Self {
        Self {
            repository,
            secrets,
            ids,
        }
    }

    fn store(&self, profile: &ConnectionProfile, secrets: &ConnectionSecrets) -> AppResult<()> {
        for kind in SecretKind::ALL {
            if let Some(value) = secrets.get(kind) {
                self.secrets.set(profile.id(), kind, value)?;
            }
        }
        self.repository.save(profile)
    }
}

#[async_trait::async_trait]
impl Handler<CreateConnection> for CreateConnectionHandler {
    async fn handle(&self, message: CreateConnection, _ctx: &Ctx) -> AppResult<MutationId> {
        let id = ConnectionId::new(self.ids.next_id())?;
        let (profile, secrets) = assemble(id.clone(), message.0)?;

        if let Err(error) = self.store(&profile, &secrets) {
            // Nunca se dejan credenciales sin perfil.
            for kind in SecretKind::ALL {
                if secrets.get(kind).is_some() {
                    let _ = self.secrets.delete(&id, kind);
                }
            }
            return Err(error);
        }
        Ok(MutationId::new(id.as_str()))
    }
}

pub struct TestConnectionHandler {
    reader: Arc<dyn CatalogReader>,
    clock: Arc<dyn Clock>,
}

impl TestConnectionHandler {
    pub fn new(reader: Arc<dyn CatalogReader>, clock: Arc<dyn Clock>) -> Self {
        Self { reader, clock }
    }
}

#[async_trait::async_trait]
impl Handler<TestConnection> for TestConnectionHandler {
    async fn handle(&self, message: TestConnection, _ctx: &Ctx) -> AppResult<ConnectionTestDto> {
        let (profile, secrets) = assemble(ConnectionId::new("prueba")?, message.0)?;
        let started = self.clock.now().as_unix_millis();
        let snapshot = self.reader.snapshot(&profile, &secrets).await?;
        let elapsed = self.clock.now().as_unix_millis().saturating_sub(started);

        Ok(ConnectionTestDto {
            server_version: snapshot.server_version().to_owned(),
            latency_ms: u32::try_from(elapsed).unwrap_or(u32::MAX),
            databases: u32::try_from(snapshot.databases().len()).unwrap_or(u32::MAX),
        })
    }
}

pub struct UpdateAppearanceHandler {
    repository: Arc<dyn ConnectionRepository>,
}

impl UpdateAppearanceHandler {
    pub fn new(repository: Arc<dyn ConnectionRepository>) -> Self {
        Self { repository }
    }
}

#[async_trait::async_trait]
impl Handler<UpdateAppearance> for UpdateAppearanceHandler {
    async fn handle(&self, message: UpdateAppearance, _ctx: &Ctx) -> AppResult<()> {
        let id = ConnectionId::new(message.connection)?;
        let appearance = Appearance::new(filled(message.color), filled(message.icon))?;
        let profile = self
            .repository
            .find(&id)?
            .ok_or_else(|| DomainError::new("connections.not-found", "La conexión no existe"))?;
        self.repository.update(&profile.with_appearance(appearance))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::domain::{CatalogSnapshot, CatalogState, Database};
    use crate::connections::application::fakes::{FakeRepository, FakeSecrets};
    use crate::connections::domain::{ConnectionProfile, ConnectionSecrets};
    use crate::shared::Timestamp;
    use arka_db_contract::connection::{EngineKindDto, EnvironmentDto, Secret, TlsModeDto};
    use std::sync::Mutex;

    struct FixedIds;
    impl IdGenerator for FixedIds {
        fn next_id(&self) -> String {
            "conn-1".to_owned()
        }
    }

    struct FixedClock;
    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_unix_millis(5)
        }
    }

    #[derive(Default)]
    struct SpyReader(Mutex<Option<ConnectionSecrets>>);
    #[async_trait::async_trait]
    impl CatalogReader for SpyReader {
        async fn snapshot(
            &self,
            profile: &ConnectionProfile,
            secrets: &ConnectionSecrets,
        ) -> AppResult<CatalogSnapshot> {
            *self.0.lock().expect("lock") = Some(secrets.clone());
            CatalogSnapshot::new(
                profile.id().clone(),
                profile.engine(),
                "11.4",
                vec![Database::new("app", vec![])?],
                Timestamp::from_unix_millis(1),
                CatalogState::Fresh,
            )
        }
    }

    fn draft() -> ConnectionDraft {
        ConnectionDraft {
            name: "Tienda".to_owned(),
            engine: EngineKindDto::Mariadb,
            environment: EnvironmentDto::Prod,
            path: String::new(),
            host: "db.local".to_owned(),
            port: 3306,
            database: None,
            username: Some("app".to_owned()),
            password: Some(Secret("hunter2".to_owned())),
            tls: TlsModeDto::Require,
            ssh: None,
            color: Some("#FF7A18".to_owned()),
            icon: Some("shop".to_owned()),
        }
    }

    #[test]
    fn f_01_1_create_keeps_the_password_only_in_the_keyring() {
        let repository = Arc::new(FakeRepository::default());
        let secrets = Arc::new(FakeSecrets::default());
        let handler =
            CreateConnectionHandler::new(repository.clone(), secrets.clone(), Arc::new(FixedIds));

        let id = pollster::block_on(handler.handle(CreateConnection(draft()), &Ctx::new()))
            .expect("comando");

        let profile = repository.list().expect("lista").remove(0);
        assert!(profile.read_only().is_locked());
        assert_eq!(profile.appearance().icon(), Some("shop"));
        assert!(!format!("{profile:?}").contains("hunter2"));
        let stored = secrets.get(
            &ConnectionId::new(id.as_str()).expect("id"),
            SecretKind::Password,
        );
        assert_eq!(stored.expect("llavero").as_deref(), Some("hunter2"));
    }

    #[test]
    fn f_01_2_a_failed_save_leaves_no_orphan_credentials() {
        let repository = Arc::new(FakeRepository {
            reject_save: true,
            ..Default::default()
        });
        let secrets = Arc::new(FakeSecrets::default());
        let handler = CreateConnectionHandler::new(repository, secrets.clone(), Arc::new(FixedIds));

        pollster::block_on(handler.handle(CreateConnection(draft()), &Ctx::new())).unwrap_err();

        assert!(secrets.0.lock().expect("lock").is_empty());
    }

    #[test]
    fn f_01_2_test_uses_the_typed_secrets_and_saves_nothing() {
        let reader = Arc::new(SpyReader::default());
        let handler = TestConnectionHandler::new(reader.clone(), Arc::new(FixedClock));

        let result = pollster::block_on(handler.handle(TestConnection(draft()), &Ctx::new()))
            .expect("prueba");

        assert_eq!(
            (result.server_version.as_str(), result.databases),
            ("11.4", 1)
        );
        let seen = reader.0.lock().expect("lock").clone().expect("secretos");
        assert_eq!(seen.password.as_deref(), Some("hunter2"));
    }
}
