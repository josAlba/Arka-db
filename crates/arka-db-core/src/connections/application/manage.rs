// SPDX-License-Identifier: GPL-3.0-or-later

//! Leer, actualizar, borrar, duplicar, marcar favorito y agrupar conexiones (F-01.1, F-01.3).

use std::sync::Arc;

use arka_db_contract::connection::{
    ConnectionDetailDto, ConnectionDraft, DeleteConnection, DuplicateConnection, EngineKindDto,
    ReadConnection, Secret, SetConnectionGroup, SetFavorite, SshAuthDto, SshSummaryDto,
    UpdateConnection,
};
use arka_db_contract::MutationId;

use crate::connections::application::assemble::assemble;
use crate::connections::application::{
    engine_to_dto, environment_to_dto, tls_to_dto, ConnectionReader, ConnectionRepository,
    SecretReader, SecretStore, SessionUnlocks,
};
use crate::connections::domain::{
    ConnectionGroup, ConnectionId, ConnectionName, ConnectionProfile, ConnectionSecrets,
    SecretKind, SshAuth,
};
use crate::history::application::ConnectionHistoryPurger;
use crate::query::application::SessionInvalidator;
use crate::shared::{AppResult, Ctx, DomainError, Handler, IdGenerator};

fn not_found(id: &ConnectionId) -> DomainError {
    DomainError::new("connections.not-found", "La conexión no existe")
        .with_detail("connection", id.as_str())
}

/// Lee el detalle seguro de una conexión. Consulta el llavero, pero no resuelve secretos.
pub struct ReadConnectionHandler {
    repository: Arc<dyn ConnectionReader>,
    secrets: Arc<dyn SecretReader>,
}

impl ReadConnectionHandler {
    pub fn new(repository: Arc<dyn ConnectionReader>, secrets: Arc<dyn SecretReader>) -> Self {
        Self {
            repository,
            secrets,
        }
    }
}

#[async_trait::async_trait]
impl Handler<ReadConnection> for ReadConnectionHandler {
    async fn handle(&self, message: ReadConnection, _ctx: &Ctx) -> AppResult<ConnectionDetailDto> {
        let id = ConnectionId::new(message.connection)?;
        let profile = self.repository.find(&id)?.ok_or_else(|| not_found(&id))?;
        detail_to_dto(&profile, self.secrets.as_ref())
    }
}

fn detail_to_dto(
    profile: &ConnectionProfile,
    secrets: &dyn SecretReader,
) -> AppResult<ConnectionDetailDto> {
    let target = profile.location().server_target();
    let has_password = secrets.exists(profile.id(), SecretKind::Password)?;
    let ssh = match profile.ssh() {
        None => None,
        Some(tunnel) => {
            let (method, key_path, secret_kind) = match tunnel.auth() {
                SshAuth::Agent => ("agent", None, None),
                SshAuth::KeyFile(path) => {
                    ("key", Some(path.clone()), Some(SecretKind::SshPassphrase))
                }
                SshAuth::Password => ("password", None, Some(SecretKind::SshPassword)),
            };
            let has_secret = match secret_kind {
                Some(kind) => secrets.exists(profile.id(), kind)?,
                None => false,
            };
            Some(SshSummaryDto {
                host: tunnel.host().to_owned(),
                port: tunnel.port(),
                user: tunnel.user().to_owned(),
                method: method.to_owned(),
                key_path,
                has_secret,
            })
        }
    };

    Ok(ConnectionDetailDto {
        id: profile.id().as_str().to_owned(),
        name: profile.name().as_str().to_owned(),
        engine: engine_to_dto(profile.engine()),
        environment: environment_to_dto(profile.environment()),
        environment_label: profile
            .environment_label()
            .map(|label| label.as_str().to_owned()),
        read_only: profile.read_only().is_locked(),
        path: profile
            .location()
            .sqlite_path()
            .map(|path| path.as_str().to_owned()),
        host: target.map(|target| target.host().to_owned()),
        port: target.map(|target| target.port()),
        database: target.and_then(|target| target.database().map(str::to_owned)),
        username: target.and_then(|target| target.username().map(str::to_owned)),
        has_password,
        tls: tls_to_dto(profile.tls()),
        ssh,
        color: profile.appearance().color().map(str::to_owned),
        icon: profile.appearance().icon().map(str::to_owned),
        group: profile.group().map(|group| group.as_str().to_owned()),
        favorite: profile.favorite(),
    })
}

enum SecretChange {
    Keep,
    Delete,
    Set(String),
}

fn optional_secret_change(secret: Option<Secret>) -> SecretChange {
    match secret {
        None => SecretChange::Keep,
        Some(secret) if secret.0.is_empty() => SecretChange::Delete,
        Some(secret) => SecretChange::Set(secret.0),
    }
}

/// Actualiza el perfil completo conservando los secretos que no se envían.
///
/// Si el cambio altera el destino, el entorno, el nombre, TLS, el túnel SSH o la política de solo
/// lectura, revoca el desbloqueo de sesión: un desbloqueo no sobrevive a una edición que cambia el
/// riesgo (F-01.3). Esos cambios, y los de credenciales, descartan además las sesiones SQL
/// abiertas, que seguirían hablando con el destino anterior; un cambio cosmético las respeta para
/// no deshacer una transacción en curso.
pub struct UpdateConnectionHandler {
    repository: Arc<dyn ConnectionRepository>,
    secrets: Arc<dyn SecretStore>,
    session: Arc<dyn SessionUnlocks>,
    sql_sessions: Option<Arc<dyn SessionInvalidator>>,
}

impl UpdateConnectionHandler {
    pub fn new(
        repository: Arc<dyn ConnectionRepository>,
        secrets: Arc<dyn SecretStore>,
        session: Arc<dyn SessionUnlocks>,
    ) -> Self {
        Self {
            repository,
            secrets,
            session,
            sql_sessions: None,
        }
    }

    /// Descarta las sesiones SQL reutilizables cuando cambia a dónde o cómo se conecta.
    pub fn with_session_invalidator(mut self, sessions: Arc<dyn SessionInvalidator>) -> Self {
        self.sql_sessions = Some(sessions);
        self
    }
}

#[async_trait::async_trait]
impl Handler<UpdateConnection> for UpdateConnectionHandler {
    async fn handle(&self, message: UpdateConnection, _ctx: &Ctx) -> AppResult<()> {
        let id = ConnectionId::new(message.connection)?;
        let existing = self.repository.find(&id)?.ok_or_else(|| not_found(&id))?;

        let desired_read_only = message.draft.read_only;
        let changes = secret_changes(&message.draft);
        let (mut profile, _) = assemble(id.clone(), message.draft)?;
        // `None` conserva la decisión vigente; un valor explícito manda, salvo que producción
        // normalice `Some(false)` a bloqueado dentro del dominio.
        let override_read_only = match desired_read_only {
            None => Some(existing.read_only().is_locked()),
            Some(value) => Some(value),
        };
        profile = profile.with_read_only_override(override_read_only);

        let mut applied: Vec<(SecretKind, Option<String>)> = Vec::new();
        let mut credentials_changed = false;
        for (kind, change) in changes {
            if matches!(change, SecretChange::Keep) {
                continue;
            }
            let previous = match self.secrets.get(&id, kind) {
                Ok(value) => value,
                Err(error) => {
                    restore_secrets(self.secrets.as_ref(), &id, &applied);
                    return Err(error);
                }
            };
            credentials_changed |= match &change {
                SecretChange::Keep => false,
                SecretChange::Delete => previous.is_some(),
                SecretChange::Set(value) => previous.as_ref() != Some(value),
            };
            let result = match &change {
                SecretChange::Keep => Ok(()),
                SecretChange::Delete => self.secrets.delete(&id, kind),
                SecretChange::Set(value) => self.secrets.set(&id, kind, value),
            };
            match result {
                Ok(()) => applied.push((kind, previous)),
                Err(error) => {
                    restore_secrets(self.secrets.as_ref(), &id, &applied);
                    return Err(error);
                }
            }
        }

        if let Err(error) = self.repository.update(&profile) {
            restore_secrets(self.secrets.as_ref(), &id, &applied);
            return Err(error);
        }

        let risk_changed = existing.requires_unlock_reset(&profile);
        if risk_changed || credentials_changed {
            if let Some(sessions) = &self.sql_sessions {
                sessions.invalidate(&id);
            }
        }
        if risk_changed {
            self.session.clear(&id)?;
        }
        Ok(())
    }
}

fn secret_changes(draft: &ConnectionDraft) -> Vec<(SecretKind, SecretChange)> {
    let mut changes = vec![(
        SecretKind::Password,
        optional_secret_change(draft.password.clone()),
    )];
    match &draft.ssh {
        None => {
            changes.push((SecretKind::SshPassword, SecretChange::Delete));
            changes.push((SecretKind::SshPassphrase, SecretChange::Delete));
        }
        Some(tunnel) => match &tunnel.auth {
            SshAuthDto::Agent => {
                changes.push((SecretKind::SshPassword, SecretChange::Delete));
                changes.push((SecretKind::SshPassphrase, SecretChange::Delete));
            }
            SshAuthDto::Key { passphrase, .. } => {
                changes.push((SecretKind::SshPassword, SecretChange::Delete));
                changes.push((
                    SecretKind::SshPassphrase,
                    optional_secret_change(passphrase.clone()),
                ));
            }
            SshAuthDto::Password { password } => {
                // El formulario de edición no recibe el secreto: vacío conserva el del llavero.
                let change = if password.0.is_empty() {
                    SecretChange::Keep
                } else {
                    SecretChange::Set(password.0.clone())
                };
                changes.push((SecretKind::SshPassword, change));
                changes.push((SecretKind::SshPassphrase, SecretChange::Delete));
            }
        },
    }
    changes
}

/// Completa `secrets` con los del llavero que guardar este borrador conservaría.
pub(super) fn fill_kept_secrets(
    store: &dyn SecretReader,
    id: &ConnectionId,
    draft: &ConnectionDraft,
    secrets: &mut ConnectionSecrets,
) -> AppResult<()> {
    if draft.engine == EngineKindDto::Sqlite {
        return Ok(());
    }
    for (kind, change) in secret_changes(draft) {
        if matches!(change, SecretChange::Keep) {
            secrets.set(kind, store.get(id, kind)?);
        }
    }
    Ok(())
}

fn restore_secrets(
    secrets: &dyn SecretStore,
    id: &ConnectionId,
    applied: &[(SecretKind, Option<String>)],
) {
    for (kind, previous) in applied {
        match previous {
            Some(value) => {
                let _ = secrets.set(id, *kind, value);
            }
            None => {
                let _ = secrets.delete(id, *kind);
            }
        }
    }
}

/// Borra los secretos, el perfil y el desbloqueo de sesión.
///
/// Los secretos se borran antes que el perfil: si el llavero falla, el perfil sigue
/// existiendo y nunca queda una fila viva con secretos huérfanos (F-01.3). Antes de borrar se
/// leen los secretos presentes; si un borrado falla a medias o falla el borrado del perfil, los
/// ya borrados se restauran para que la conexión siga pudiendo abrirse (#58).
pub struct DeleteConnectionHandler {
    repository: Arc<dyn ConnectionRepository>,
    secrets: Arc<dyn SecretStore>,
    session: Arc<dyn crate::connections::application::SessionUnlocks>,
    history: Option<Arc<dyn ConnectionHistoryPurger>>,
    sql_sessions: Option<Arc<dyn SessionInvalidator>>,
}

impl DeleteConnectionHandler {
    pub fn new(
        repository: Arc<dyn ConnectionRepository>,
        secrets: Arc<dyn SecretStore>,
        session: Arc<dyn crate::connections::application::SessionUnlocks>,
    ) -> Self {
        Self {
            repository,
            secrets,
            session,
            history: None,
            sql_sessions: None,
        }
    }

    /// Cierra las sesiones SQL que sigan abiertas contra la conexión borrada.
    pub fn with_session_invalidator(mut self, sessions: Arc<dyn SessionInvalidator>) -> Self {
        self.sql_sessions = Some(sessions);
        self
    }

    /// Al borrar el perfil se eliminan también su historial y su auditoría (#68).
    pub fn with_history_purge(mut self, history: Arc<dyn ConnectionHistoryPurger>) -> Self {
        self.history = Some(history);
        self
    }
}

#[async_trait::async_trait]
impl Handler<DeleteConnection> for DeleteConnectionHandler {
    async fn handle(&self, message: DeleteConnection, _ctx: &Ctx) -> AppResult<()> {
        let id = ConnectionId::new(message.connection)?;

        // Copia en memoria solo durante el borrado; nunca sale del handler.
        let mut saved: Vec<(SecretKind, String)> = Vec::new();
        for kind in SecretKind::ALL {
            if let Some(value) = self.secrets.get(&id, kind)? {
                saved.push((kind, value));
            }
        }

        let mut deleted: Vec<SecretKind> = Vec::new();
        for kind in SecretKind::ALL {
            if let Err(error) = self.secrets.delete(&id, kind) {
                // El perfil queda intacto y con los secretos que tenía.
                self.restore_secrets(&id, &saved, &deleted);
                return Err(error);
            }
            deleted.push(kind);
        }

        if let Err(error) = self.repository.delete(&id) {
            self.restore_secrets(&id, &saved, &deleted);
            return Err(error);
        }
        if let Some(sessions) = &self.sql_sessions {
            sessions.invalidate(&id);
        }
        if let Some(history) = &self.history {
            // Best-effort: el perfil ya no existe y un almacén local caído no debe
            // impedir terminar el borrado; las filas huérfanas no son visibles sin perfil.
            let _ = history.purge_connection(id.as_str());
        }
        self.session.clear(&id)
    }
}

impl DeleteConnectionHandler {
    /// Vuelve a guardar los secretos leídos antes del borrado. Es el mejor esfuerzo posible: si
    /// el llavero también falla al restaurar, se devuelve el error original del borrado.
    fn restore_secrets(
        &self,
        id: &ConnectionId,
        saved: &[(SecretKind, String)],
        deleted: &[SecretKind],
    ) {
        for (kind, value) in saved {
            if deleted.contains(kind) {
                let _ = self.secrets.set(id, *kind, value);
            }
        }
    }
}

/// Duplica un perfil con un nombre nuevo y copia sus secretos.
pub struct DuplicateConnectionHandler {
    repository: Arc<dyn ConnectionRepository>,
    secrets: Arc<dyn SecretStore>,
    ids: Arc<dyn IdGenerator>,
}

impl DuplicateConnectionHandler {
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
}

#[async_trait::async_trait]
impl Handler<DuplicateConnection> for DuplicateConnectionHandler {
    async fn handle(&self, message: DuplicateConnection, _ctx: &Ctx) -> AppResult<MutationId> {
        let source_id = ConnectionId::new(message.connection)?;
        let source = self
            .repository
            .find(&source_id)?
            .ok_or_else(|| not_found(&source_id))?;
        let name = ConnectionName::new(message.name)?;
        let new_id = ConnectionId::new(self.ids.next_id())?;

        let profile = ConnectionProfile::restore(
            new_id.clone(),
            name,
            source.engine(),
            source.location().clone(),
            source.environment(),
            source.read_only(),
        )?
        .with_tls(source.tls())
        .with_ssh(source.ssh().cloned())
        .with_environment_label(source.environment_label().cloned())
        .with_appearance(source.appearance().clone())
        .with_group(source.group().cloned())
        .with_favorite(source.favorite());

        let mut copied: Vec<SecretKind> = Vec::new();
        for kind in SecretKind::ALL {
            match self.secrets.get(&source_id, kind) {
                Ok(Some(value)) => {
                    if let Err(error) = self.secrets.set(&new_id, kind, &value) {
                        delete_copied(self.secrets.as_ref(), &new_id, &copied);
                        return Err(error);
                    }
                    copied.push(kind);
                }
                Ok(None) => {}
                Err(error) => {
                    delete_copied(self.secrets.as_ref(), &new_id, &copied);
                    return Err(error);
                }
            }
        }

        if let Err(error) = self.repository.save(&profile) {
            delete_copied(self.secrets.as_ref(), &new_id, &copied);
            return Err(error);
        }
        Ok(MutationId::new(new_id.as_str()))
    }
}

fn delete_copied(secrets: &dyn SecretStore, id: &ConnectionId, copied: &[SecretKind]) {
    for kind in copied {
        let _ = secrets.delete(id, *kind);
    }
}

/// Marca o desmarca una conexión como favorita.
pub struct SetFavoriteHandler {
    repository: Arc<dyn ConnectionRepository>,
}

impl SetFavoriteHandler {
    pub fn new(repository: Arc<dyn ConnectionRepository>) -> Self {
        Self { repository }
    }
}

#[async_trait::async_trait]
impl Handler<SetFavorite> for SetFavoriteHandler {
    async fn handle(&self, message: SetFavorite, _ctx: &Ctx) -> AppResult<()> {
        let id = ConnectionId::new(message.connection)?;
        let profile = self.repository.find(&id)?.ok_or_else(|| not_found(&id))?;
        self.repository
            .update(&profile.with_favorite(message.favorite))
    }
}

/// Asigna o quita el grupo de una conexión.
pub struct SetConnectionGroupHandler {
    repository: Arc<dyn ConnectionRepository>,
}

impl SetConnectionGroupHandler {
    pub fn new(repository: Arc<dyn ConnectionRepository>) -> Self {
        Self { repository }
    }
}

#[async_trait::async_trait]
impl Handler<SetConnectionGroup> for SetConnectionGroupHandler {
    async fn handle(&self, message: SetConnectionGroup, _ctx: &Ctx) -> AppResult<()> {
        let id = ConnectionId::new(message.connection)?;
        let profile = self.repository.find(&id)?.ok_or_else(|| not_found(&id))?;
        let group = match message.group {
            Some(value) if !value.trim().is_empty() => Some(ConnectionGroup::new(value)?),
            _ => None,
        };
        self.repository.update(&profile.with_group(group))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::connections::application::fakes::{FakeRepository, FakeSecrets, FakeSessionUnlocks};
    use crate::connections::application::{ConnectionWriter, SecretWriter, SessionUnlocks};
    use crate::connections::domain::{
        Environment, EnvironmentLabel, ReadOnlyPolicy, ServerTarget, SshTunnel,
    };
    use arka_db_contract::connection::{EnvironmentDto, SshTunnelDto, TlsModeDto};

    struct FixedIds(&'static str);

    impl IdGenerator for FixedIds {
        fn next_id(&self) -> String {
            self.0.to_owned()
        }
    }

    fn postgres(environment: Environment) -> ConnectionProfile {
        ConnectionProfile::postgres(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            ServerTarget::new(
                "db.local",
                5432,
                Some("app".to_owned()),
                Some("ana".to_owned()),
            )
            .expect("destino"),
            environment,
        )
        .expect("perfil")
    }

    fn draft(name: &str, host: &str) -> ConnectionDraft {
        ConnectionDraft {
            name: name.to_owned(),
            engine: EngineKindDto::Postgres,
            environment: EnvironmentDto::Dev,
            environment_label: None,
            read_only: None,
            path: String::new(),
            host: host.to_owned(),
            port: 5432,
            database: Some("app".to_owned()),
            username: Some("ana".to_owned()),
            password: None,
            tls: TlsModeDto::Disable,
            ssh: None,
            color: None,
            icon: None,
            group: None,
            favorite: false,
        }
    }

    #[test]
    fn f_01_1_update_changes_name_host_group_and_keeps_secrets() {
        let repository = Arc::new(FakeRepository::default());
        let secrets = Arc::new(FakeSecrets::default());
        let existing = postgres(Environment::Dev);
        repository.save(&existing).expect("semilla");
        secrets
            .set(existing.id(), SecretKind::Password, "hunter2")
            .expect("secreto");

        let handler = UpdateConnectionHandler::new(
            repository.clone(),
            secrets.clone(),
            Arc::new(FakeSessionUnlocks::default()),
        );
        let mut draft = draft("Tienda nueva", "db2.local");
        draft.group = Some("Clientes".to_owned());
        draft.favorite = true;

        pollster::block_on(handler.handle(
            UpdateConnection {
                connection: "conn-1".to_owned(),
                draft,
            },
            &Ctx::new(),
        ))
        .expect("update");

        let updated = repository
            .find(existing.id())
            .expect("find")
            .expect("existe");
        assert_eq!(updated.name().as_str(), "Tienda nueva");
        assert_eq!(
            updated.location().server_target().map(ServerTarget::host),
            Some("db2.local")
        );
        assert_eq!(
            updated.group().map(ConnectionGroup::as_str),
            Some("Clientes")
        );
        assert!(updated.favorite());
        assert_eq!(
            secrets
                .get(existing.id(), SecretKind::Password)
                .expect("get")
                .as_deref(),
            Some("hunter2"),
            "un password ausente conserva el secreto anterior"
        );
    }

    #[test]
    fn f_01_1_update_empty_password_deletes_and_value_replaces() {
        let repository = Arc::new(FakeRepository::default());
        let secrets = Arc::new(FakeSecrets::default());
        let existing = postgres(Environment::Dev);
        repository.save(&existing).expect("semilla");
        secrets
            .set(existing.id(), SecretKind::Password, "hunter2")
            .expect("secreto");
        let handler = UpdateConnectionHandler::new(
            repository.clone(),
            secrets.clone(),
            Arc::new(FakeSessionUnlocks::default()),
        );

        let mut clear = draft("Tienda", "db.local");
        clear.password = Some(Secret(String::new()));
        pollster::block_on(handler.handle(
            UpdateConnection {
                connection: "conn-1".to_owned(),
                draft: clear,
            },
            &Ctx::new(),
        ))
        .expect("update");
        assert_eq!(
            secrets
                .get(existing.id(), SecretKind::Password)
                .expect("get"),
            None
        );

        let mut replace = draft("Tienda", "db.local");
        replace.password = Some(Secret("nueva".to_owned()));
        pollster::block_on(handler.handle(
            UpdateConnection {
                connection: "conn-1".to_owned(),
                draft: replace,
            },
            &Ctx::new(),
        ))
        .expect("update");
        assert_eq!(
            secrets
                .get(existing.id(), SecretKind::Password)
                .expect("get")
                .as_deref(),
            Some("nueva")
        );
    }

    /// Editar una conexión con túnel SSH por contraseña sin reescribirla conserva la del llavero:
    /// el formulario de edición nunca recibe el secreto y lo envía vacío.
    #[test]
    fn f_01_1_update_with_blank_ssh_password_keeps_the_stored_one() {
        let repository = Arc::new(FakeRepository::default());
        let secrets = Arc::new(FakeSecrets::default());
        let existing = postgres(Environment::Dev);
        repository.save(&existing).expect("semilla");
        secrets
            .set(existing.id(), SecretKind::SshPassword, "tunel")
            .expect("secreto");
        let handler = UpdateConnectionHandler::new(
            repository.clone(),
            secrets.clone(),
            Arc::new(FakeSessionUnlocks::default()),
        );

        let mut edit = draft("Tienda", "db.local");
        edit.ssh = Some(SshTunnelDto {
            host: "bastion.local".to_owned(),
            port: 22,
            user: "ana".to_owned(),
            auth: SshAuthDto::Password {
                password: Secret(String::new()),
            },
        });
        pollster::block_on(handler.handle(
            UpdateConnection {
                connection: "conn-1".to_owned(),
                draft: edit.clone(),
            },
            &Ctx::new(),
        ))
        .expect("update");
        assert_eq!(
            secrets
                .get(existing.id(), SecretKind::SshPassword)
                .expect("get")
                .as_deref(),
            Some("tunel")
        );

        edit.ssh = Some(SshTunnelDto {
            auth: SshAuthDto::Password {
                password: Secret("nueva".to_owned()),
            },
            ..edit.ssh.clone().expect("túnel")
        });
        pollster::block_on(handler.handle(
            UpdateConnection {
                connection: "conn-1".to_owned(),
                draft: edit,
            },
            &Ctx::new(),
        ))
        .expect("update");
        assert_eq!(
            secrets
                .get(existing.id(), SecretKind::SshPassword)
                .expect("get")
                .as_deref(),
            Some("nueva")
        );
    }

    #[test]
    fn f_01_3_update_does_not_unlock_production() {
        let repository = Arc::new(FakeRepository::default());
        let secrets = Arc::new(FakeSecrets::default());
        let existing = postgres(Environment::Prod);
        repository.save(&existing).expect("semilla");
        let handler = UpdateConnectionHandler::new(
            repository.clone(),
            secrets,
            Arc::new(FakeSessionUnlocks::default()),
        );

        pollster::block_on(handler.handle(
            UpdateConnection {
                connection: "conn-1".to_owned(),
                draft: draft("Tienda", "db.local"),
            },
            &Ctx::new(),
        ))
        .expect("update");

        let updated = repository
            .find(existing.id())
            .expect("find")
            .expect("existe");
        assert_eq!(updated.environment(), Environment::Dev);
        assert!(
            updated.read_only().is_locked(),
            "reclasificar producción no desbloquea la escritura"
        );
    }

    fn update(repository: &Arc<FakeRepository>, changes: ConnectionDraft) -> ConnectionProfile {
        let handler = UpdateConnectionHandler::new(
            repository.clone(),
            Arc::new(FakeSecrets::default()),
            Arc::new(FakeSessionUnlocks::default()),
        );
        pollster::block_on(handler.handle(
            UpdateConnection {
                connection: "conn-1".to_owned(),
                draft: changes,
            },
            &Ctx::new(),
        ))
        .expect("update");
        repository
            .find(&ConnectionId::new("conn-1").expect("id"))
            .expect("find")
            .expect("existe")
    }

    #[test]
    fn f_01_3_update_read_only_none_preserves_the_current_policy() {
        let locked_repository = Arc::new(FakeRepository::default());
        locked_repository
            .save(&postgres(Environment::Dev).with_read_only(ReadOnlyPolicy::Locked))
            .expect("semilla");
        let locked = update(&locked_repository, draft("Tienda", "db.local"));
        assert!(
            locked.read_only().is_locked(),
            "sin decisión explícita se conserva el bloqueo vigente"
        );

        let writable_repository = Arc::new(FakeRepository::default());
        writable_repository
            .save(&postgres(Environment::Dev))
            .expect("semilla");
        let writable = update(&writable_repository, draft("Tienda", "db.local"));
        assert!(
            writable.read_only().is_writable(),
            "sin decisión explícita se conserva la escritura vigente"
        );
    }

    #[test]
    fn f_01_3_update_read_only_true_locks_and_false_unlocks_outside_production() {
        let repository = Arc::new(FakeRepository::default());
        repository
            .save(&postgres(Environment::Dev))
            .expect("semilla");

        let mut lock = draft("Tienda", "db.local");
        lock.read_only = Some(true);
        assert!(update(&repository, lock).read_only().is_locked());

        let mut unlock = draft("Tienda", "db.local");
        unlock.read_only = Some(false);
        assert!(update(&repository, unlock).read_only().is_writable());
    }

    #[test]
    fn f_01_3_update_never_unlocks_production_with_read_only_false() {
        let repository = Arc::new(FakeRepository::default());
        repository
            .save(&postgres(Environment::Prod))
            .expect("semilla");
        let mut changes = draft("Tienda", "db.local");
        changes.environment = EnvironmentDto::Prod;
        changes.read_only = Some(false);

        let updated = update(&repository, changes);

        assert_eq!(updated.environment(), Environment::Prod);
        assert!(
            updated.read_only().is_locked(),
            "producción no se desbloquea desde el formulario"
        );
    }

    #[test]
    fn f_01_3_update_stores_environment_label_and_detail_exposes_it() {
        let repository = Arc::new(FakeRepository::default());
        let secrets = Arc::new(FakeSecrets::default());
        let existing = postgres(Environment::Dev);
        repository.save(&existing).expect("semilla");
        let handler = UpdateConnectionHandler::new(
            repository.clone(),
            secrets.clone(),
            Arc::new(FakeSessionUnlocks::default()),
        );
        let mut changes = draft("Tienda", "db.local");
        changes.environment_label = Some("QA".to_owned());

        pollster::block_on(handler.handle(
            UpdateConnection {
                connection: "conn-1".to_owned(),
                draft: changes,
            },
            &Ctx::new(),
        ))
        .expect("update");

        let updated = repository
            .find(existing.id())
            .expect("find")
            .expect("existe");
        assert_eq!(updated.display_environment(), "QA");
        assert_eq!(
            updated.environment_label().map(EnvironmentLabel::as_str),
            Some("QA")
        );

        let read = ReadConnectionHandler::new(repository, secrets);
        let detail = pollster::block_on(read.handle(
            ReadConnection {
                connection: "conn-1".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect("detalle");
        assert_eq!(detail.environment_label.as_deref(), Some("QA"));
    }

    #[test]
    fn f_01_3_changing_only_the_label_keeps_the_session_unlock() {
        let repository = Arc::new(FakeRepository::default());
        let session = Arc::new(FakeSessionUnlocks::default());
        let existing = postgres(Environment::Prod);
        repository.save(&existing).expect("semilla");
        session.unlock(existing.id()).expect("desbloqueo");

        let handler = UpdateConnectionHandler::new(
            repository,
            Arc::new(FakeSecrets::default()),
            session.clone(),
        );
        let mut changes = draft("Tienda", "db.local");
        changes.environment = EnvironmentDto::Prod;
        changes.environment_label = Some("Producción UE".to_owned());

        pollster::block_on(handler.handle(
            UpdateConnection {
                connection: "conn-1".to_owned(),
                draft: changes,
            },
            &Ctx::new(),
        ))
        .expect("update");

        assert!(
            session.is_unlocked(existing.id()),
            "la etiqueta es cosmética y no revoca el desbloqueo"
        );
    }

    #[test]
    fn f_01_3_editing_a_locked_connection_revokes_session_unlock() {
        let repository = Arc::new(FakeRepository::default());
        let secrets = Arc::new(FakeSecrets::default());
        let session = Arc::new(FakeSessionUnlocks::default());
        let existing = postgres(Environment::Prod);
        repository.save(&existing).expect("semilla");
        session.unlock(existing.id()).expect("desbloqueo");

        let handler = UpdateConnectionHandler::new(repository.clone(), secrets, session.clone());

        pollster::block_on(handler.handle(
            UpdateConnection {
                connection: "conn-1".to_owned(),
                draft: draft("Tienda", "db2.local"),
            },
            &Ctx::new(),
        ))
        .expect("update");

        assert!(
            !session.is_unlocked(existing.id()),
            "editar el destino o el entorno revoca el desbloqueo de la sesión"
        );
    }

    #[test]
    fn f_01_3_editing_only_appearance_keeps_session_unlock() {
        let repository = Arc::new(FakeRepository::default());
        let secrets = Arc::new(FakeSecrets::default());
        let session = Arc::new(FakeSessionUnlocks::default());
        let existing = postgres(Environment::Dev);
        repository.save(&existing).expect("semilla");
        session.unlock(existing.id()).expect("desbloqueo");

        let handler = UpdateConnectionHandler::new(repository.clone(), secrets, session.clone());
        let mut draft = draft("Tienda", "db.local");
        draft.color = Some("#FF7A18".to_owned());

        pollster::block_on(handler.handle(
            UpdateConnection {
                connection: "conn-1".to_owned(),
                draft,
            },
            &Ctx::new(),
        ))
        .expect("update");

        assert!(
            session.is_unlocked(existing.id()),
            "cambiar solo color, icono, grupo o favorito no revoca el desbloqueo"
        );
    }

    #[test]
    fn f_01_3_delete_keeps_the_profile_when_the_keyring_fails() {
        let repository = Arc::new(FakeRepository::default());
        let secrets = Arc::new(FakeSecrets {
            reject_delete: true,
            ..Default::default()
        });
        let session = Arc::new(FakeSessionUnlocks::default());
        let existing = postgres(Environment::Prod);
        repository.save(&existing).expect("semilla");

        let handler = DeleteConnectionHandler::new(repository.clone(), secrets, session.clone());
        let error = pollster::block_on(handler.handle(
            DeleteConnection {
                connection: "conn-1".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect_err("el llavero falla");

        assert_eq!(error.code(), "connections.secret-store-error");
        assert!(
            repository.find(existing.id()).expect("find").is_some(),
            "si el llavero falla, el perfil no se borra con secretos huérfanos"
        );
    }

    /// Conexión con contraseña y frase de la clave SSH en el llavero.
    fn seeded_with_secrets(
        repository: &FakeRepository,
        secrets: &FakeSecrets,
    ) -> ConnectionProfile {
        let existing = postgres(Environment::Dev);
        repository.save(&existing).expect("semilla");
        secrets
            .set(existing.id(), SecretKind::Password, "hunter2")
            .expect("secreto");
        secrets
            .set(existing.id(), SecretKind::SshPassphrase, "frase")
            .expect("secreto");
        existing
    }

    fn assert_secrets_intact(secrets: &FakeSecrets, existing: &ConnectionProfile) {
        assert_eq!(
            secrets
                .get(existing.id(), SecretKind::Password)
                .expect("get")
                .as_deref(),
            Some("hunter2"),
            "la contraseña ya borrada se restaura"
        );
        assert_eq!(
            secrets
                .get(existing.id(), SecretKind::SshPassphrase)
                .expect("get")
                .as_deref(),
            Some("frase")
        );
        assert_eq!(
            secrets
                .get(existing.id(), SecretKind::SshPassword)
                .expect("get"),
            None,
            "no se inventan secretos que no existían"
        );
    }

    /// #58 · Si falla el segundo borrado del llavero, los secretos ya borrados se restauran.
    #[test]
    fn f_01_3_a_partial_keyring_failure_restores_the_deleted_secrets() {
        let repository = Arc::new(FakeRepository::default());
        let secrets = Arc::new(FakeSecrets {
            reject_delete_of: Some(SecretKind::SshPassword),
            ..Default::default()
        });
        let session = Arc::new(FakeSessionUnlocks::default());
        let existing = seeded_with_secrets(&repository, &secrets);

        let handler =
            DeleteConnectionHandler::new(repository.clone(), secrets.clone(), session.clone());
        let error = pollster::block_on(handler.handle(
            DeleteConnection {
                connection: "conn-1".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect_err("el llavero falla a medias");

        assert_eq!(error.code(), "connections.secret-store-error");
        assert!(repository.find(existing.id()).expect("find").is_some());
        assert_secrets_intact(&secrets, &existing);
    }

    /// #58 · Si falla el borrado del perfil, todos sus secretos vuelven al llavero.
    #[test]
    fn f_01_3_a_repository_failure_restores_every_secret() {
        let repository = Arc::new(FakeRepository {
            reject_delete: true,
            ..Default::default()
        });
        let secrets = Arc::new(FakeSecrets::default());
        let session = Arc::new(FakeSessionUnlocks::default());
        let existing = seeded_with_secrets(&repository, &secrets);
        session.unlock(existing.id()).expect("unlock");

        let handler =
            DeleteConnectionHandler::new(repository.clone(), secrets.clone(), session.clone());
        let error = pollster::block_on(handler.handle(
            DeleteConnection {
                connection: "conn-1".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect_err("el almacén falla");

        assert_eq!(error.code(), "connections.storage-error");
        assert!(repository.find(existing.id()).expect("find").is_some());
        assert_secrets_intact(&secrets, &existing);
        assert!(
            session.is_unlocked(existing.id()),
            "la conexión sigue viva y conserva su sesión"
        );
    }

    #[test]
    fn f_01_3_going_back_to_read_only_revokes_the_session_unlock() {
        let repository = Arc::new(FakeRepository::default());
        let session = Arc::new(FakeSessionUnlocks::default());
        let existing = postgres(Environment::Dev);
        repository.save(&existing).expect("semilla");
        session.unlock(existing.id()).expect("desbloqueo");
        let handler = UpdateConnectionHandler::new(
            repository.clone(),
            Arc::new(FakeSecrets::default()),
            session.clone(),
        );
        let mut locked = draft("Tienda", "db.local");
        locked.read_only = Some(true);

        pollster::block_on(handler.handle(
            UpdateConnection {
                connection: "conn-1".to_owned(),
                draft: locked,
            },
            &Ctx::new(),
        ))
        .expect("update");

        let stored = repository.find(existing.id()).expect("find");
        assert!(stored.expect("existe").read_only().is_locked());
        assert!(!session.is_unlocked(existing.id()));
    }

    #[derive(Default)]
    struct RecordingInvalidator(std::sync::Mutex<Vec<String>>);

    impl SessionInvalidator for RecordingInvalidator {
        fn invalidate(&self, connection: &ConnectionId) {
            let mut seen = self.0.lock().expect("lock");
            seen.push(connection.as_str().to_owned());
        }
    }

    #[test]
    fn f_07_1_update_discards_sql_sessions_only_when_the_connection_really_changes() {
        let discarded = |change: &dyn Fn(&mut ConnectionDraft)| {
            let repository = Arc::new(FakeRepository::default());
            let secrets = Arc::new(FakeSecrets::default());
            let existing = postgres(Environment::Dev);
            repository.save(&existing).expect("semilla");
            secrets
                .set(existing.id(), SecretKind::Password, "hunter2")
                .expect("secreto");
            let sessions = Arc::new(RecordingInvalidator::default());
            let handler = UpdateConnectionHandler::new(
                repository,
                secrets,
                Arc::new(FakeSessionUnlocks::default()),
            )
            .with_session_invalidator(sessions.clone());
            let mut draft = draft("Tienda", "db.local");
            change(&mut draft);
            pollster::block_on(handler.handle(
                UpdateConnection {
                    connection: "conn-1".to_owned(),
                    draft,
                },
                &Ctx::new(),
            ))
            .expect("update");
            let seen = sessions.0.lock().expect("lock").clone();
            seen == ["conn-1"]
        };

        assert!(discarded(&|draft| draft.host = "db2.local".to_owned()));
        assert!(discarded(&|draft| draft.read_only = Some(true)));
        assert!(discarded(
            &|draft| draft.password = Some(Secret("nueva".to_owned()))
        ));
        assert!(discarded(
            &|draft| draft.password = Some(Secret(String::new()))
        ));
        assert!(!discarded(
            &|draft| draft.password = Some(Secret("hunter2".to_owned()))
        ));
        assert!(!discarded(&|draft| draft.color = Some("#FF7A18".to_owned())));
    }

    #[test]
    fn f_07_1_delete_discards_the_open_sql_sessions() {
        let repository = Arc::new(FakeRepository::default());
        repository
            .save(&postgres(Environment::Dev))
            .expect("semilla");
        let sessions = Arc::new(RecordingInvalidator::default());
        let handler = DeleteConnectionHandler::new(
            repository,
            Arc::new(FakeSecrets::default()),
            Arc::new(FakeSessionUnlocks::default()),
        )
        .with_session_invalidator(sessions.clone());

        pollster::block_on(handler.handle(
            DeleteConnection {
                connection: "conn-1".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect("delete");

        assert_eq!(*sessions.0.lock().expect("lock"), ["conn-1"]);
    }

    #[test]
    fn f_01_3_delete_removes_profile_and_secrets() {
        let repository = Arc::new(FakeRepository::default());
        let secrets = Arc::new(FakeSecrets::default());
        let session = Arc::new(FakeSessionUnlocks::default());
        let existing = postgres(Environment::Prod);
        repository.save(&existing).expect("semilla");
        secrets
            .set(existing.id(), SecretKind::Password, "hunter2")
            .expect("secreto");
        session.unlock(existing.id()).expect("unlock");

        let handler =
            DeleteConnectionHandler::new(repository.clone(), secrets.clone(), session.clone());
        pollster::block_on(handler.handle(
            DeleteConnection {
                connection: "conn-1".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect("delete");

        assert!(repository.find(existing.id()).expect("find").is_none());
        assert_eq!(
            secrets
                .get(existing.id(), SecretKind::Password)
                .expect("get"),
            None
        );
        assert!(!session.is_unlocked(existing.id()));
    }

    #[derive(Default)]
    struct RecordingPurger(std::sync::Mutex<Vec<String>>);

    impl crate::history::application::ConnectionHistoryPurger for RecordingPurger {
        fn purge_connection(&self, connection: &str) -> AppResult<()> {
            self.0.lock().expect("lock").push(connection.to_owned());
            Ok(())
        }
    }

    #[test]
    fn f_11_3_issue_68_deleting_a_connection_purges_its_history_and_audit() {
        let repository = Arc::new(FakeRepository::default());
        let existing = postgres(Environment::Dev);
        repository.save(&existing).expect("semilla");
        let purger = Arc::new(RecordingPurger::default());

        let handler = DeleteConnectionHandler::new(
            repository.clone(),
            Arc::new(FakeSecrets::default()),
            Arc::new(FakeSessionUnlocks::default()),
        )
        .with_history_purge(purger.clone());
        pollster::block_on(handler.handle(
            DeleteConnection {
                connection: "conn-1".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect("delete");

        assert!(repository.find(existing.id()).expect("find").is_none());
        assert_eq!(
            purger.0.lock().expect("lock").clone(),
            vec!["conn-1".to_owned()]
        );
    }

    #[test]
    fn f_01_3_duplicate_copies_secrets_and_returns_a_new_id() {
        let repository = Arc::new(FakeRepository::default());
        let secrets = Arc::new(FakeSecrets::default());
        let existing = postgres(Environment::Dev);
        repository.save(&existing).expect("semilla");
        secrets
            .set(existing.id(), SecretKind::Password, "hunter2")
            .expect("secreto");

        let handler = DuplicateConnectionHandler::new(
            repository.clone(),
            secrets.clone(),
            Arc::new(FixedIds("conn-2")),
        );
        let id = pollster::block_on(handler.handle(
            DuplicateConnection {
                connection: "conn-1".to_owned(),
                name: "Tienda copia".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect("duplicado");

        assert_eq!(id.as_str(), "conn-2");
        let copy = repository
            .find(&ConnectionId::new("conn-2").expect("id"))
            .expect("find")
            .expect("existe");
        assert_eq!(copy.name().as_str(), "Tienda copia");
        assert_eq!(
            secrets
                .get(copy.id(), SecretKind::Password)
                .expect("get")
                .as_deref(),
            Some("hunter2")
        );
        assert_eq!(
            secrets
                .get(existing.id(), SecretKind::Password)
                .expect("get")
                .as_deref(),
            Some("hunter2"),
            "el original conserva su secreto"
        );
    }

    #[test]
    fn f_01_3_duplicate_fails_clean_when_the_save_is_rejected() {
        let repository = Arc::new(FakeRepository {
            reject_save: true,
            ..Default::default()
        });
        let existing = postgres(Environment::Dev);
        repository
            .profiles
            .lock()
            .expect("lock")
            .push(existing.clone());
        let secrets = Arc::new(FakeSecrets::default());
        secrets
            .set(existing.id(), SecretKind::Password, "hunter2")
            .expect("secreto");

        let handler = DuplicateConnectionHandler::new(
            repository,
            secrets.clone(),
            Arc::new(FixedIds("conn-2")),
        );
        let error = pollster::block_on(handler.handle(
            DuplicateConnection {
                connection: "conn-1".to_owned(),
                name: "Tienda copia".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect_err("nombre duplicado");

        assert_eq!(error.code(), "connections.duplicate-name");
        assert_eq!(
            secrets
                .get(
                    &ConnectionId::new("conn-2").expect("id"),
                    SecretKind::Password
                )
                .expect("get"),
            None,
            "no quedan secretos huérfanos de la copia fallida"
        );
        assert_eq!(
            secrets
                .get(existing.id(), SecretKind::Password)
                .expect("get")
                .as_deref(),
            Some("hunter2")
        );
    }

    #[test]
    fn f_01_3_favorite_and_group_commands_persist() {
        let repository = Arc::new(FakeRepository::default());
        let existing = postgres(Environment::Dev);
        repository.save(&existing).expect("semilla");

        let favorites = SetFavoriteHandler::new(repository.clone());
        pollster::block_on(favorites.handle(
            SetFavorite {
                connection: "conn-1".to_owned(),
                favorite: true,
            },
            &Ctx::new(),
        ))
        .expect("favorito");
        assert!(repository
            .find(existing.id())
            .expect("find")
            .expect("existe")
            .favorite());

        let groups = SetConnectionGroupHandler::new(repository.clone());
        pollster::block_on(groups.handle(
            SetConnectionGroup {
                connection: "conn-1".to_owned(),
                group: Some("Producción".to_owned()),
            },
            &Ctx::new(),
        ))
        .expect("grupo");
        assert_eq!(
            repository
                .find(existing.id())
                .expect("find")
                .expect("existe")
                .group()
                .map(ConnectionGroup::as_str),
            Some("Producción")
        );

        pollster::block_on(groups.handle(
            SetConnectionGroup {
                connection: "conn-1".to_owned(),
                group: None,
            },
            &Ctx::new(),
        ))
        .expect("quitar grupo");
        assert_eq!(
            repository
                .find(existing.id())
                .expect("find")
                .expect("existe")
                .group(),
            None
        );
    }

    #[test]
    fn f_01_6_read_detail_exposes_no_credentials() {
        let repository = Arc::new(FakeRepository::default());
        let secrets = Arc::new(FakeSecrets::default());
        let ssh =
            SshTunnel::new("bastion", 22, "ana", SshAuth::KeyFile("/k".into())).expect("tunel");
        let existing = postgres(Environment::Dev).with_ssh(Some(ssh));
        repository.save(&existing).expect("semilla");
        secrets
            .set(existing.id(), SecretKind::Password, "hunter2")
            .expect("password");
        secrets
            .set(existing.id(), SecretKind::SshPassphrase, "frase")
            .expect("frase");

        let handler = ReadConnectionHandler::new(repository, secrets);
        let detail = pollster::block_on(handler.handle(
            ReadConnection {
                connection: "conn-1".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect("detalle");

        assert_eq!(detail.host.as_deref(), Some("db.local"));
        assert_eq!(detail.username.as_deref(), Some("ana"));
        assert!(detail.has_password);
        let ssh = detail.ssh.as_ref().expect("ssh");
        assert_eq!(ssh.method, "key");
        assert_eq!(ssh.key_path.as_deref(), Some("/k"));
        assert!(ssh.has_secret);
        assert!(!format!("{detail:?}").contains("hunter2"));
    }
}
