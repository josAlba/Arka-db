// SPDX-License-Identifier: GPL-3.0-or-later

use super::{
    Appearance, ConnectionGroup, ConnectionId, ConnectionLocation, ConnectionName, Environment,
    EnvironmentLabel, ReadOnlyPolicy, SqlitePath, SshTunnel, TlsMode,
};
use crate::connections::domain::EngineKind;
use crate::shared::AppResult;

/// Perfil de conexión. Los secretos nunca viven aquí: solo referencias al llavero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionProfile {
    id: ConnectionId,
    name: ConnectionName,
    engine: EngineKind,
    location: ConnectionLocation,
    environment: Environment,
    /// Etiqueta personalizada que se muestra como insignia (F-01.3).
    environment_label: Option<EnvironmentLabel>,
    read_only: ReadOnlyPolicy,
    /// Decisión explícita del usuario; `None` hereda la política del entorno.
    read_only_override: Option<bool>,
    tls: TlsMode,
    ssh: Option<SshTunnel>,
    appearance: Appearance,
    group: Option<ConnectionGroup>,
    favorite: bool,
}

impl ConnectionProfile {
    /// Crea un perfil SQLite. La ruta y el nombre ya vienen validados por sus VOs.
    pub fn sqlite(
        id: ConnectionId,
        name: ConnectionName,
        path: SqlitePath,
        environment: Environment,
    ) -> AppResult<Self> {
        let read_only = environment.default_read_only_policy();
        Ok(Self {
            id,
            name,
            engine: EngineKind::Sqlite,
            location: ConnectionLocation::Sqlite { path },
            environment,
            environment_label: None,
            read_only,
            read_only_override: read_only.is_locked().then_some(true),
            tls: TlsMode::default(),
            ssh: None,
            appearance: Appearance::default(),
            group: None,
            favorite: false,
        })
    }

    pub fn mysql(
        id: ConnectionId,
        name: ConnectionName,
        target: super::ServerTarget,
        environment: Environment,
    ) -> AppResult<Self> {
        Self::network(
            id,
            name,
            EngineKind::MySql,
            ConnectionLocation::MySql { target },
            environment,
        )
    }

    pub fn postgres(
        id: ConnectionId,
        name: ConnectionName,
        target: super::ServerTarget,
        environment: Environment,
    ) -> AppResult<Self> {
        Self::network(
            id,
            name,
            EngineKind::Postgres,
            ConnectionLocation::Postgres { target },
            environment,
        )
    }

    pub fn influxdb(
        id: ConnectionId,
        name: ConnectionName,
        target: super::ServerTarget,
        environment: Environment,
    ) -> AppResult<Self> {
        Self::network(
            id,
            name,
            EngineKind::InfluxDb,
            ConnectionLocation::InfluxDb { target },
            environment,
        )
    }

    pub fn mariadb(
        id: ConnectionId,
        name: ConnectionName,
        target: super::ServerTarget,
        environment: Environment,
    ) -> AppResult<Self> {
        Self::network(
            id,
            name,
            EngineKind::MariaDb,
            ConnectionLocation::MariaDb { target },
            environment,
        )
    }

    pub fn redis(
        id: ConnectionId,
        name: ConnectionName,
        target: super::ServerTarget,
        environment: Environment,
    ) -> AppResult<Self> {
        Self::network(
            id,
            name,
            EngineKind::Redis,
            ConnectionLocation::Redis { target },
            environment,
        )
    }

    fn network(
        id: ConnectionId,
        name: ConnectionName,
        engine: EngineKind,
        location: ConnectionLocation,
        environment: Environment,
    ) -> AppResult<Self> {
        let read_only = environment.default_read_only_policy();
        Ok(Self {
            id,
            name,
            engine,
            location,
            environment,
            environment_label: None,
            read_only,
            read_only_override: read_only.is_locked().then_some(true),
            tls: TlsMode::default(),
            ssh: None,
            appearance: Appearance::default(),
            group: None,
            favorite: false,
        })
    }

    /// Reconstruye un perfil desde persistencia.
    ///
    /// Falla cerrado: una fila corrupta que marque producción como escribible se carga
    /// bloqueada. El invariante `Prod ⇒ Locked` vive aquí y no depende del adaptador.
    pub fn restore(
        id: ConnectionId,
        name: ConnectionName,
        engine: EngineKind,
        location: ConnectionLocation,
        environment: Environment,
        read_only: ReadOnlyPolicy,
    ) -> AppResult<Self> {
        let read_only = if environment.is_production() {
            ReadOnlyPolicy::Locked
        } else {
            read_only
        };
        // La persistencia guarda la política efectiva; el override explícito se reconstruye
        // como bloqueado cuando la fila estaba bloqueada y como herencia cuando era escribible.
        let read_only_override = read_only.is_locked().then_some(true);
        Ok(Self {
            id,
            name,
            engine,
            location,
            environment,
            environment_label: None,
            read_only,
            read_only_override,
            tls: TlsMode::default(),
            ssh: None,
            appearance: Appearance::default(),
            group: None,
            favorite: false,
        })
    }

    pub fn with_tls(mut self, tls: TlsMode) -> Self {
        self.tls = tls;
        self
    }

    pub fn with_ssh(mut self, ssh: Option<SshTunnel>) -> Self {
        self.ssh = ssh;
        self
    }

    pub fn with_appearance(mut self, appearance: Appearance) -> Self {
        self.appearance = appearance;
        self
    }

    pub fn with_group(mut self, group: Option<ConnectionGroup>) -> Self {
        self.group = group;
        self
    }

    pub fn with_favorite(mut self, favorite: bool) -> Self {
        self.favorite = favorite;
        self
    }

    /// Etiqueta personalizada que se muestra como insignia. No altera el entorno semántico.
    pub fn with_environment_label(mut self, label: Option<EnvironmentLabel>) -> Self {
        self.environment_label = label;
        self
    }

    /// Aplica la decisión explícita del wizard sobre el modo de escritura (F-01.3).
    ///
    /// - `None`: hereda la política por defecto del entorno.
    /// - `Some(true)`: solo lectura.
    /// - `Some(false)`: escritura, salvo en producción, donde se normaliza a bloqueado.
    pub fn with_read_only_override(mut self, value: Option<bool>) -> Self {
        self.read_only_override = value;
        self.read_only = match value {
            None => self.environment.default_read_only_policy(),
            Some(true) => ReadOnlyPolicy::Locked,
            Some(false) if self.environment.is_production() => {
                // Producción nunca se desbloquea desde la configuración del perfil.
                self.read_only_override = Some(true);
                ReadOnlyPolicy::Locked
            }
            Some(false) => ReadOnlyPolicy::Writable,
        };
        self
    }

    /// Cambia la política de escritura sin conceder nunca acceso a producción.
    ///
    /// Un perfil de producción solo se desbloquea para la sesión actual a través de
    /// `ConnectionProfile::with_session_unlock`, que el núcleo reserva a
    /// `ExecuteQueryHandler` tras comprobar `SessionUnlocks` (F-01.3, F-07.1).
    pub fn with_read_only(mut self, read_only: ReadOnlyPolicy) -> Self {
        let read_only = if self.environment.is_production() && read_only.is_writable() {
            ReadOnlyPolicy::Locked
        } else {
            read_only
        };
        self.read_only = read_only;
        self.read_only_override = read_only.is_locked().then_some(true);
        self
    }

    /// Concede escritura solo para la sesión actual tras un desbloqueo autorizado.
    ///
    /// Uso reservado al núcleo: `ExecuteQueryHandler` lo llama únicamente después de que
    /// `SessionUnlocks::is_unlocked` confirme el desbloqueo. No persiste en el repositorio.
    pub(crate) fn with_session_unlock(mut self) -> Self {
        self.read_only = ReadOnlyPolicy::Writable;
        self
    }

    /// Cambia el entorno sin tocar la política de escritura.
    ///
    /// Un perfil de producción bloqueado sigue bloqueado aunque se reclasifique como `dev`;
    /// desbloquear exige una acción explícita. Promocionar a producción bloquea siempre.
    pub fn with_environment(mut self, environment: Environment) -> Self {
        self.environment = environment;
        if environment.is_production() {
            self.read_only = ReadOnlyPolicy::Locked;
            self.read_only_override = Some(true);
        }
        self
    }

    /// Indica si editar el perfil debe revocar el desbloqueo de la sesión actual.
    ///
    /// Cambiar destino, entorno, nombre, TLS, túnel SSH o la política de solo lectura cambia el
    /// riesgo de la conexión: volver a bloquearla tiene que bloquearla de verdad.
    /// Cambiar solo color, icono, grupo o favorito no la revoca (F-01.3).
    pub fn requires_unlock_reset(&self, updated: &Self) -> bool {
        self.location != updated.location
            || self.environment != updated.environment
            || self.name != updated.name
            || self.tls != updated.tls
            || self.ssh != updated.ssh
            || self.read_only != updated.read_only
    }

    /// Mismo perfil visto desde el extremo local de su túnel ya abierto: se llega sin SSH.
    ///
    /// No es [`Self::redirected`]: cambiar de base en el mismo servidor sigue necesitando el túnel.
    pub fn through_open_tunnel(self, local: super::ServerTarget) -> Self {
        let mut profile = self.redirected(local);
        profile.ssh = None;
        profile
    }

    /// Mismo perfil apuntando a otro destino de red (el extremo local de un túnel).
    pub fn redirected(mut self, target: super::ServerTarget) -> Self {
        self.location = match self.location {
            ConnectionLocation::Sqlite { path } => ConnectionLocation::Sqlite { path },
            ConnectionLocation::MySql { .. } => ConnectionLocation::MySql { target },
            ConnectionLocation::MariaDb { .. } => ConnectionLocation::MariaDb { target },
            ConnectionLocation::Redis { .. } => ConnectionLocation::Redis { target },
            ConnectionLocation::Postgres { .. } => ConnectionLocation::Postgres { target },
            ConnectionLocation::InfluxDb { .. } => ConnectionLocation::InfluxDb { target },
        };
        self
    }

    /// Mismo perfil apuntando a otra base del mismo servidor (F-06/F-07).
    ///
    /// La base llega del espacio de trabajo y puede no coincidir con la del perfil. No toca
    /// secretos ni otros ajustes; los motores sin destino de red (SQLite) no cambian.
    pub fn with_database(self, database: &str) -> AppResult<Self> {
        let Some(target) = self.location().server_target() else {
            return Ok(self);
        };
        let target = super::ServerTarget::new(
            target.host(),
            target.port(),
            Some(database.to_owned()),
            target.username().map(str::to_owned),
        )?;
        Ok(self.redirected(target))
    }

    pub fn tls(&self) -> TlsMode {
        self.tls
    }

    pub fn ssh(&self) -> Option<&SshTunnel> {
        self.ssh.as_ref()
    }

    pub fn appearance(&self) -> &Appearance {
        &self.appearance
    }

    pub fn group(&self) -> Option<&ConnectionGroup> {
        self.group.as_ref()
    }

    pub fn favorite(&self) -> bool {
        self.favorite
    }

    pub fn id(&self) -> &ConnectionId {
        &self.id
    }

    pub fn name(&self) -> &ConnectionName {
        &self.name
    }

    pub fn engine(&self) -> EngineKind {
        self.engine
    }

    pub fn location(&self) -> &ConnectionLocation {
        &self.location
    }

    pub fn environment(&self) -> Environment {
        self.environment
    }

    pub fn environment_label(&self) -> Option<&EnvironmentLabel> {
        self.environment_label.as_ref()
    }

    /// Etiqueta personalizada si existe; si no, la insignia por defecto del entorno.
    pub fn display_environment(&self) -> &str {
        self.environment_label
            .as_ref()
            .map_or(self.environment.badge_label(), EnvironmentLabel::as_str)
    }

    pub fn read_only(&self) -> ReadOnlyPolicy {
        self.read_only
    }

    pub fn read_only_override(&self) -> Option<bool> {
        self.read_only_override
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connections::domain::{ServerTarget, SshAuth};

    fn sqlite_profile(environment: Environment) -> ConnectionProfile {
        sqlite_named("Tienda local", environment)
    }

    fn sqlite_named(name: &str, environment: Environment) -> ConnectionProfile {
        ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new(name).expect("name"),
            SqlitePath::new("/tmp/shop.db").expect("path"),
            environment,
        )
        .expect("perfil")
    }

    fn postgres_profile(host: &str, environment: Environment) -> ConnectionProfile {
        ConnectionProfile::postgres(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("name"),
            ServerTarget::new(host, 5432, Some("app".to_owned()), Some("ana".to_owned()))
                .expect("destino"),
            environment,
        )
        .expect("perfil")
    }

    #[test]
    fn f_07_execute_can_target_the_open_database() {
        let profile = postgres_profile("db.local", Environment::Dev)
            .with_database("otra")
            .expect("base válida");

        let target = profile.location().server_target().expect("destino");
        assert_eq!(target.database(), Some("otra"));
        assert_eq!(target.host(), "db.local");
        assert_eq!(target.username(), Some("ana"));
        assert_eq!(profile.engine(), EngineKind::Postgres);
    }

    #[test]
    fn f_01_3_sqlite_profile_inherits_read_only_from_production() {
        let prod = sqlite_profile(Environment::Prod);
        assert_eq!(prod.engine(), EngineKind::Sqlite);
        assert_eq!(prod.read_only(), ReadOnlyPolicy::Locked);
        assert_eq!(prod.location().display_target(), "/tmp/shop.db");

        let dev = sqlite_profile(Environment::Dev);
        assert_eq!(dev.read_only(), ReadOnlyPolicy::Writable);
    }

    #[test]
    fn f_01_1_restore_preserves_a_validated_profile() {
        let restored = ConnectionProfile::restore(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("name"),
            EngineKind::Sqlite,
            ConnectionLocation::Sqlite {
                path: SqlitePath::new("/tmp/shop.db").expect("path"),
            },
            Environment::Dev,
            ReadOnlyPolicy::Writable,
        )
        .expect("perfil coherente");

        assert_eq!(restored.name().as_str(), "Tienda");
        assert_eq!(restored.engine(), EngineKind::Sqlite);
        assert_eq!(restored.read_only(), ReadOnlyPolicy::Writable);
        assert_eq!(restored.group(), None);
        assert!(!restored.favorite());
    }

    #[test]
    fn f_01_3_profile_keeps_group_and_favorite() {
        let group = ConnectionGroup::new("Clientes").expect("grupo");

        let profile = sqlite_profile(Environment::Dev)
            .with_group(Some(group.clone()))
            .with_favorite(true);

        assert_eq!(profile.group(), Some(&group));
        assert!(profile.favorite());
    }

    #[test]
    fn f_01_3_with_environment_does_not_unlock_production() {
        let prod = sqlite_profile(Environment::Prod);
        assert!(prod.read_only().is_locked());

        let demoted = prod.with_environment(Environment::Dev);

        assert_eq!(demoted.environment(), Environment::Dev);
        assert!(
            demoted.read_only().is_locked(),
            "reclasificar el entorno no desbloquea la escritura"
        );
    }

    #[test]
    fn f_01_3_promoting_to_production_locks_the_profile() {
        let dev = sqlite_profile(Environment::Dev);
        assert!(dev.read_only().is_writable());

        let promoted = dev.with_environment(Environment::Prod);

        assert_eq!(promoted.environment(), Environment::Prod);
        assert!(
            promoted.read_only().is_locked(),
            "promocionar a producción bloquea aunque el perfil viniera escribible"
        );
    }

    #[test]
    fn f_01_3_restore_never_loads_production_as_writable() {
        let restored = ConnectionProfile::restore(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("name"),
            EngineKind::Postgres,
            ConnectionLocation::Postgres {
                target: ServerTarget::new(
                    "db.local",
                    5432,
                    Some("app".to_owned()),
                    Some("ana".to_owned()),
                )
                .expect("destino"),
            },
            Environment::Prod,
            ReadOnlyPolicy::Writable,
        )
        .expect("perfil coherente");

        assert!(
            restored.read_only().is_locked(),
            "una fila corrupta que marca producción como escribible se carga bloqueada"
        );
    }

    #[test]
    fn f_01_3_with_read_only_never_unlocks_production() {
        let prod = sqlite_profile(Environment::Prod);

        let attacked = prod.clone().with_read_only(ReadOnlyPolicy::Writable);

        assert!(
            attacked.read_only().is_locked(),
            "el override público no puede desbloquear producción fuera de una sesión autorizada"
        );
        assert!(prod.clone().with_session_unlock().read_only().is_writable());
    }

    #[test]
    fn f_01_3_display_environment_prefers_the_custom_label() {
        let dev = sqlite_profile(Environment::Dev);
        assert_eq!(dev.display_environment(), "DEVELOPMENT");

        let labelled = dev.with_environment_label(Some(
            EnvironmentLabel::new("Preproducción").expect("etiqueta válida"),
        ));

        assert_eq!(labelled.display_environment(), "Preproducción");
        assert_eq!(
            labelled.environment(),
            Environment::Dev,
            "la etiqueta no cambia la semántica del entorno"
        );
    }

    #[test]
    fn f_01_3_read_only_override_locks_and_unlocks_except_production() {
        let dev = sqlite_profile(Environment::Dev);

        let locked = dev.clone().with_read_only_override(Some(true));
        assert_eq!(locked.read_only(), ReadOnlyPolicy::Locked);
        assert_eq!(locked.read_only_override(), Some(true));

        let writable = locked.clone().with_read_only_override(Some(false));
        assert_eq!(writable.read_only(), ReadOnlyPolicy::Writable);
        assert_eq!(writable.read_only_override(), Some(false));

        let inherited = writable.with_read_only_override(None);
        assert_eq!(inherited.read_only(), ReadOnlyPolicy::Writable);
        assert_eq!(inherited.read_only_override(), None);

        let prod = sqlite_profile(Environment::Prod).with_read_only_override(Some(false));
        assert_eq!(
            prod.read_only(),
            ReadOnlyPolicy::Locked,
            "un override de escritura en producción se normaliza a bloqueado"
        );
        assert_eq!(prod.read_only_override(), Some(true));
    }

    #[test]
    fn f_01_3_restore_keeps_the_environment_label_applied_by_the_adapter() {
        let label = EnvironmentLabel::new("QA").expect("etiqueta válida");
        let restored = ConnectionProfile::restore(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("name"),
            EngineKind::Sqlite,
            ConnectionLocation::Sqlite {
                path: SqlitePath::new("/tmp/shop.db").expect("path"),
            },
            Environment::Test,
            ReadOnlyPolicy::Writable,
        )
        .expect("perfil coherente")
        .with_environment_label(Some(label.clone()));

        assert_eq!(restored.environment(), Environment::Test);
        assert_eq!(restored.environment_label(), Some(&label));
        assert_eq!(restored.display_environment(), "QA");
    }

    #[test]
    fn f_01_3_requires_unlock_reset_only_for_risk_changes() {
        let base = sqlite_profile(Environment::Dev);
        let appearance = Appearance::new(Some("#FF7A18".to_owned()), None).expect("aspecto válido");
        let group = ConnectionGroup::new("Clientes").expect("grupo");
        let tunnel = SshTunnel::new("bastion", 22, "ana", SshAuth::Agent).expect("túnel");

        assert!(!base.requires_unlock_reset(&base.clone().with_appearance(appearance)));
        assert!(!base.requires_unlock_reset(&base.clone().with_group(Some(group))));
        assert!(!base.requires_unlock_reset(&base.clone().with_favorite(true)));

        assert!(base.requires_unlock_reset(&base.clone().with_environment(Environment::Staging)));
        assert!(base.requires_unlock_reset(&base.clone().with_tls(TlsMode::Require)));
        assert!(base.requires_unlock_reset(&base.clone().with_ssh(Some(tunnel))));
        assert!(base.requires_unlock_reset(&sqlite_named("Tienda renombrada", Environment::Dev)));
        assert!(postgres_profile("db.local", Environment::Dev)
            .requires_unlock_reset(&postgres_profile("db2.local", Environment::Dev)));
    }

    /// ADR-0019 · Solo el extremo local del túnel prescinde de SSH; otra base del servidor, no.
    #[test]
    fn f_01_6_only_the_open_tunnel_endpoint_drops_ssh() {
        let tunnel = SshTunnel::new("bastion", 22, "ana", SshAuth::Agent).expect("túnel");
        let profile = postgres_profile("db.local", Environment::Dev).with_ssh(Some(tunnel));
        let local = ServerTarget::new("127.0.0.1", 40000, None, None).expect("destino");

        assert!(profile.clone().redirected(local.clone()).ssh().is_some());
        assert!(profile
            .clone()
            .with_database("otra")
            .expect("base")
            .ssh()
            .is_some());
        assert!(profile.through_open_tunnel(local).ssh().is_none());
    }
}
