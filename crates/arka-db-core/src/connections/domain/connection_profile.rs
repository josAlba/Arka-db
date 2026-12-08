// SPDX-License-Identifier: GPL-3.0-or-later

use super::{
    Appearance, ConnectionGroup, ConnectionId, ConnectionLocation, ConnectionName, Environment,
    ReadOnlyPolicy, SqlitePath, SshTunnel, TlsMode,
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
    read_only: ReadOnlyPolicy,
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
        Ok(Self {
            id,
            name,
            engine: EngineKind::Sqlite,
            location: ConnectionLocation::Sqlite { path },
            environment,
            read_only: environment.default_read_only_policy(),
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
        Ok(Self {
            id,
            name,
            engine,
            location,
            environment,
            read_only: environment.default_read_only_policy(),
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
        Ok(Self {
            id,
            name,
            engine,
            location,
            environment,
            read_only,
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

    /// Cambia la política de escritura sin conceder nunca acceso a producción.
    ///
    /// Un perfil de producción solo se desbloquea para la sesión actual a través de
    /// `ConnectionProfile::with_session_unlock`, que el núcleo reserva a
    /// `ExecuteQueryHandler` tras comprobar `SessionUnlocks` (F-01.3, F-07.1).
    pub fn with_read_only(mut self, read_only: ReadOnlyPolicy) -> Self {
        self.read_only = if self.environment.is_production() && read_only.is_writable() {
            ReadOnlyPolicy::Locked
        } else {
            read_only
        };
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
        }
        self
    }

    /// Indica si editar el perfil debe revocar el desbloqueo de la sesión actual.
    ///
    /// Cambiar destino, entorno, nombre, TLS o túnel SSH cambia el riesgo de la conexión.
    /// Cambiar solo color, icono, grupo o favorito no la revoca (F-01.3).
    pub fn requires_unlock_reset(&self, updated: &Self) -> bool {
        self.location != updated.location
            || self.environment != updated.environment
            || self.name != updated.name
            || self.tls != updated.tls
            || self.ssh != updated.ssh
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

    pub fn read_only(&self) -> ReadOnlyPolicy {
        self.read_only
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
}
