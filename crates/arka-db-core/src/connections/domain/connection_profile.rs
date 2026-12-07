// SPDX-License-Identifier: GPL-3.0-or-later

use super::{
    Appearance, ConnectionId, ConnectionLocation, ConnectionName, Environment, ReadOnlyPolicy,
    SqlitePath, SshTunnel, TlsMode,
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
        })
    }

    /// Reconstruye un perfil desde persistencia.
    pub fn restore(
        id: ConnectionId,
        name: ConnectionName,
        engine: EngineKind,
        location: ConnectionLocation,
        environment: Environment,
        read_only: ReadOnlyPolicy,
    ) -> AppResult<Self> {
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

    fn sqlite_profile(environment: Environment) -> ConnectionProfile {
        ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda local").expect("name"),
            SqlitePath::new("/tmp/shop.db").expect("path"),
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
    }
}
