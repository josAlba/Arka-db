// SPDX-License-Identifier: GPL-3.0-or-later

//! Crear, probar y personalizar conexiones (F-01).

use std::sync::Arc;

use arka_db_contract::connection::{
    ConnectionTestDto, CreateConnection, TestConnection, UpdateAppearance,
};
use arka_db_contract::MutationId;

use crate::catalog::application::CatalogReader;
use crate::connections::application::assemble::{assemble, filled};
use crate::connections::application::manage::fill_kept_secrets;
use crate::connections::application::{
    ConnectionReader, ConnectionRepository, ConnectionWriter, SecretReader, SecretWriter,
};
use crate::connections::domain::{
    Appearance, ConnectionId, ConnectionProfile, ConnectionSecrets, SecretKind,
};
use crate::shared::{AppResult, Clock, Ctx, DomainError, Handler, IdGenerator};

pub struct CreateConnectionHandler {
    repository: Arc<dyn ConnectionWriter>,
    secrets: Arc<dyn SecretWriter>,
    ids: Arc<dyn IdGenerator>,
}

impl CreateConnectionHandler {
    pub fn new(
        repository: Arc<dyn ConnectionWriter>,
        secrets: Arc<dyn SecretWriter>,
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

/// Prueba un borrador sin guardarlo.
///
/// Al editar una conexión guardada, los secretos que el formulario no envía son los que
/// conservaría el guardado: la prueba usa exactamente las credenciales que quedarían (F-01.2).
pub struct TestConnectionHandler {
    reader: Arc<dyn CatalogReader>,
    clock: Arc<dyn Clock>,
    repository: Arc<dyn ConnectionReader>,
    secrets: Arc<dyn SecretReader>,
}

impl TestConnectionHandler {
    pub fn new(
        reader: Arc<dyn CatalogReader>,
        clock: Arc<dyn Clock>,
        repository: Arc<dyn ConnectionReader>,
        secrets: Arc<dyn SecretReader>,
    ) -> Self {
        Self {
            reader,
            clock,
            repository,
            secrets,
        }
    }
}

#[async_trait::async_trait]
impl Handler<TestConnection> for TestConnectionHandler {
    async fn handle(&self, message: TestConnection, ctx: &Ctx) -> AppResult<ConnectionTestDto> {
        let TestConnection { draft, connection } = message;
        let (profile, mut secrets) = assemble(ConnectionId::new("prueba")?, draft.clone())?;
        if let Some(connection) = connection {
            let saved = ConnectionId::new(connection)?;
            if self.repository.find(&saved)?.is_none() {
                return Err(
                    DomainError::new("connections.not-found", "La conexión no existe")
                        .with_detail("connection", saved.as_str()),
                );
            }
            fill_kept_secrets(self.secrets.as_ref(), &saved, &draft, &mut secrets)?;
        }
        let started = self.clock.now().as_unix_millis();
        let snapshot = self.reader.snapshot(&profile, &secrets, ctx).await?;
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
    use crate::connections::application::summary_to_dto;
    use crate::connections::domain::{
        ConnectionProfile, ConnectionSecrets, Environment, EnvironmentLabel, ReadOnlyPolicy,
    };
    use crate::shared::Timestamp;
    use arka_db_contract::connection::{
        ConnectionDraft, EngineKindDto, EnvironmentDto, Secret, SshAuthDto, SshTunnelDto,
        TlsModeDto,
    };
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
            _ctx: &Ctx,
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
            environment_label: None,
            read_only: None,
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
            group: None,
            favorite: false,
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

        assert!(secrets.entries.lock().expect("lock").is_empty());
    }

    fn create(repository: &Arc<FakeRepository>, draft: ConnectionDraft) -> ConnectionProfile {
        let handler = CreateConnectionHandler::new(
            repository.clone(),
            Arc::new(FakeSecrets::default()),
            Arc::new(FixedIds),
        );
        pollster::block_on(handler.handle(CreateConnection(draft), &Ctx::new()))
            .expect("comando válido");
        repository.list().expect("lista").pop().expect("perfil")
    }

    #[test]
    fn f_01_3_create_applies_the_environment_default_and_the_read_only_override() {
        let writable = create(&Arc::new(FakeRepository::default()), {
            let mut draft = draft();
            draft.environment = EnvironmentDto::Dev;
            draft
        });
        assert_eq!(writable.environment(), Environment::Dev);
        assert_eq!(writable.read_only(), ReadOnlyPolicy::Writable);

        let locked = create(&Arc::new(FakeRepository::default()), {
            let mut draft = draft();
            draft.environment = EnvironmentDto::Dev;
            draft.read_only = Some(true);
            draft
        });
        assert_eq!(locked.read_only(), ReadOnlyPolicy::Locked);
        assert_eq!(locked.read_only_override(), Some(true));

        let production_forced_locked = create(&Arc::new(FakeRepository::default()), {
            let mut draft = draft();
            draft.environment = EnvironmentDto::Prod;
            draft.read_only = Some(false);
            draft
        });
        assert_eq!(
            production_forced_locked.read_only(),
            ReadOnlyPolicy::Locked,
            "producción normaliza cualquier intento de escritura a solo lectura"
        );
    }

    #[test]
    fn f_01_3_create_persists_the_custom_environment_label() {
        let repository = Arc::new(FakeRepository::default());
        let mut draft = draft();
        draft.environment = EnvironmentDto::Dev;
        draft.environment_label = Some("Preproducción".to_owned());

        let profile = create(&repository, draft);

        assert_eq!(profile.display_environment(), "Preproducción");
        assert_eq!(
            profile.environment_label().map(EnvironmentLabel::as_str),
            Some("Preproducción")
        );
        let summary = summary_to_dto(&profile);
        assert_eq!(summary.environment_label.as_deref(), Some("Preproducción"));
        assert_eq!(summary.environment, EnvironmentDto::Dev);
    }

    #[test]
    fn f_01_3_create_rejects_an_invalid_environment_label_before_saving() {
        let repository = Arc::new(FakeRepository::default());
        let handler = CreateConnectionHandler::new(
            repository.clone(),
            Arc::new(FakeSecrets::default()),
            Arc::new(FixedIds),
        );
        let mut draft = draft();
        draft.environment_label = Some("   ".to_owned());

        let error =
            pollster::block_on(handler.handle(CreateConnection(draft), &Ctx::new())).unwrap_err();

        assert_eq!(error.code(), "connections.invalid-environment-label");
        assert!(repository.list().expect("lista").is_empty());
    }

    #[test]
    fn f_01_2_test_uses_the_typed_secrets_and_saves_nothing() {
        let reader = Arc::new(SpyReader::default());
        let handler = TestConnectionHandler::new(
            reader.clone(),
            Arc::new(FixedClock),
            Arc::new(FakeRepository::default()),
            Arc::new(FakeSecrets::default()),
        );

        let result = pollster::block_on(handler.handle(
            TestConnection {
                draft: draft(),
                connection: None,
            },
            &Ctx::new(),
        ))
        .expect("prueba");

        assert_eq!(
            (result.server_version.as_str(), result.databases),
            ("11.4", 1)
        );
        let seen = reader.0.lock().expect("lock").clone().expect("secretos");
        assert_eq!(seen.password.as_deref(), Some("hunter2"));
    }

    /// Secretos con los que se probó `draft` editando la conexión guardada `conn-1`, que tiene
    /// los tres tipos de secreto en el llavero.
    fn tested_while_editing(draft: ConnectionDraft) -> ConnectionSecrets {
        let repository = Arc::new(FakeRepository::default());
        let saved = create(&repository, self::draft());
        let secrets = Arc::new(FakeSecrets::default());
        for kind in SecretKind::ALL {
            secrets
                .set(saved.id(), kind, &format!("guardado-{kind:?}"))
                .expect("llavero");
        }
        let reader = Arc::new(SpyReader::default());
        let handler =
            TestConnectionHandler::new(reader.clone(), Arc::new(FixedClock), repository, secrets);
        pollster::block_on(handler.handle(
            TestConnection {
                draft,
                connection: Some("conn-1".to_owned()),
            },
            &Ctx::new(),
        ))
        .expect("prueba");
        let seen = reader.0.lock().expect("lock").clone();
        seen.expect("secretos")
    }

    #[test]
    fn f_01_2_test_while_editing_completes_the_missing_secrets_as_saving_would() {
        let with_password = |password: Option<&str>| {
            let mut draft = draft();
            draft.password = password.map(|text| Secret(text.to_owned()));
            tested_while_editing(draft)
        };

        let kept = with_password(None);
        assert_eq!(kept.password.as_deref(), Some("guardado-Password"));
        assert_eq!(kept.ssh_password, None, "sin túnel no hay secretos SSH");
        assert_eq!(kept.ssh_passphrase, None);
        assert_eq!(
            with_password(Some("nueva")).password.as_deref(),
            Some("nueva")
        );
        assert_eq!(
            with_password(Some("")).password,
            None,
            "vacía significa borrarla al guardar"
        );
    }

    #[test]
    fn f_01_2_test_while_editing_only_reuses_the_ssh_secret_of_the_chosen_method() {
        let with_auth = |auth: SshAuthDto| {
            let mut draft = draft();
            draft.ssh = Some(SshTunnelDto {
                host: "bastion".to_owned(),
                port: 22,
                user: "ana".to_owned(),
                auth,
            });
            let seen = tested_while_editing(draft);
            (seen.ssh_password, seen.ssh_passphrase)
        };

        assert_eq!(
            with_auth(SshAuthDto::Password {
                password: Secret(String::new())
            }),
            (Some("guardado-SshPassword".to_owned()), None)
        );
        assert_eq!(
            with_auth(SshAuthDto::Key {
                path: "/k".to_owned(),
                passphrase: None
            }),
            (None, Some("guardado-SshPassphrase".to_owned()))
        );
        assert_eq!(with_auth(SshAuthDto::Agent), (None, None));
    }

    #[test]
    fn f_01_2_test_of_an_unknown_saved_connection_fails_without_connecting() {
        let reader = Arc::new(SpyReader::default());
        let handler = TestConnectionHandler::new(
            reader.clone(),
            Arc::new(FixedClock),
            Arc::new(FakeRepository::default()),
            Arc::new(FakeSecrets::default()),
        );

        let error = pollster::block_on(handler.handle(
            TestConnection {
                draft: draft(),
                connection: Some("no-existe".to_owned()),
            },
            &Ctx::new(),
        ))
        .expect_err("conexión inexistente");

        assert_eq!(error.code(), "connections.not-found");
        assert!(reader.0.lock().expect("lock").is_none());
    }
}
