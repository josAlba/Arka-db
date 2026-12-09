// SPDX-License-Identifier: GPL-3.0-or-later

//! Router de salud: elige el adaptador por motor y abre el túnel SSH si hace falta.
//!
//! Un solo router implementa los dos puertos de ADR-0014 para reutilizar la selección de motor
//! y la lógica de túnel. La aplicación lo proyecta a `HealthReader` y `QueryStatsReader`.

use std::sync::Arc;

use arka_db_core::connections::domain::{ConnectionProfile, EngineKind};
use arka_db_core::connections::{ConnectionSecrets, ServerTarget, TlsMode};
use arka_db_core::health::{
    HealthReader, HealthSnapshot, QueryStatPage, QueryStatsFilter, QueryStatsReader,
};
use arka_db_core::shared::{AppResult, Clock, Ctx, DomainError};

use crate::tunnel::{Tunnel, TunnelSettings};
use crate::{MySqlHealth, PostgresHealth, RedisHealth, SqliteHealth};

pub struct HealthRouter {
    sqlite: SqliteHealth,
    mysql: MySqlHealth,
    postgres: PostgresHealth,
    redis: RedisHealth,
    tunnels: TunnelSettings,
}

/// Nombre explícito del puerto que implementa este router (ADR-0014).
pub type HealthReaderRouter = HealthRouter;
/// Nombre explícito del puerto de consultas que implementa este router.
pub type QueryStatsReaderRouter = HealthRouter;

impl HealthRouter {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            sqlite: SqliteHealth::new(Arc::clone(&clock)),
            mysql: MySqlHealth::new(Arc::clone(&clock)),
            postgres: PostgresHealth::new(Arc::clone(&clock)),
            redis: RedisHealth::new(clock),
            tunnels: TunnelSettings::default(),
        }
    }

    pub fn with_tunnel_settings(mut self, tunnels: TunnelSettings) -> Self {
        self.tunnels = tunnels;
        self
    }

    async fn direct_snapshot(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        ctx: &Ctx,
    ) -> AppResult<HealthSnapshot> {
        match profile.engine() {
            EngineKind::Sqlite => self.sqlite.snapshot(profile, secrets, ctx).await,
            EngineKind::MySql | EngineKind::MariaDb => {
                self.mysql.snapshot(profile, secrets, ctx).await
            }
            EngineKind::Postgres => self.postgres.snapshot(profile, secrets, ctx).await,
            EngineKind::Redis => self.redis.snapshot(profile, secrets, ctx).await,
            engine => Err(unsupported(engine)),
        }
    }

    async fn direct_page(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        filter: &QueryStatsFilter,
        ctx: &Ctx,
    ) -> AppResult<QueryStatPage> {
        match profile.engine() {
            EngineKind::Sqlite => self.sqlite.page(profile, secrets, filter, ctx).await,
            EngineKind::MySql | EngineKind::MariaDb => {
                self.mysql.page(profile, secrets, filter, ctx).await
            }
            EngineKind::Postgres => self.postgres.page(profile, secrets, filter, ctx).await,
            EngineKind::Redis => self.redis.page(profile, secrets, filter, ctx).await,
            engine => Err(unsupported(engine)),
        }
    }
}

fn unsupported(engine: EngineKind) -> DomainError {
    DomainError::new(
        "health.engine-unsupported",
        "Este motor todavía no tiene adaptador de salud",
    )
    .with_detail("engine", engine.display_name())
}

/// Abre el túnel y devuelve **el guard y** el perfil redirigido.
///
/// El `Tunnel` debe vivir hasta que termine la consulta; si se devolviera solo el perfil, el
/// puerto local se cerraría antes de conectar.
async fn tunnel_target(
    profile: &ConnectionProfile,
    secrets: &ConnectionSecrets,
    tunnels: &TunnelSettings,
) -> AppResult<Option<(Tunnel, ConnectionProfile)>> {
    let (Some(ssh), Some(target)) = (profile.ssh(), profile.location().server_target()) else {
        return Ok(None);
    };
    if profile.tls() == TlsMode::VerifyFull {
        return Err(DomainError::new(
            "ssh.tls-verify-unsupported",
            "«Verificar certificado» no funciona aún con túnel SSH: usa «Obligatorio»",
        ));
    }
    let tunnel = Tunnel::open(ssh, target.host(), target.port(), secrets, tunnels).await?;
    let local = ServerTarget::new(
        "127.0.0.1",
        tunnel.local_port,
        target.database().map(str::to_owned),
        target.username().map(str::to_owned),
    )?;
    Ok(Some((tunnel, profile.clone().redirected(local))))
}

#[async_trait::async_trait]
impl HealthReader for HealthRouter {
    async fn snapshot(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        ctx: &Ctx,
    ) -> AppResult<HealthSnapshot> {
        match tunnel_target(profile, secrets, &self.tunnels).await? {
            // `_tunnel` se mantiene vivo hasta que termina el `await`.
            Some((_tunnel, profile)) => self.direct_snapshot(&profile, secrets, ctx).await,
            None => self.direct_snapshot(profile, secrets, ctx).await,
        }
    }
}

#[async_trait::async_trait]
impl QueryStatsReader for HealthRouter {
    async fn page(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        filter: &QueryStatsFilter,
        ctx: &Ctx,
    ) -> AppResult<QueryStatPage> {
        match tunnel_target(profile, secrets, &self.tunnels).await? {
            Some((_tunnel, profile)) => self.direct_page(&profile, secrets, filter, ctx).await,
            None => self.direct_page(profile, secrets, filter, ctx).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_core::connections::{ConnectionId, ConnectionName, Environment};

    #[test]
    fn f_15_1_engines_without_health_adapter_report_a_stable_code() {
        let target = ServerTarget::new("127.0.0.1", 1433, None, None).expect("destino");
        let profile = ConnectionProfile::restore(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("SQL Server").expect("nombre"),
            EngineKind::SqlServer,
            arka_db_core::connections::ConnectionLocation::Postgres { target },
            Environment::Dev,
            arka_db_core::connections::ReadOnlyPolicy::Writable,
        )
        .expect("perfil");
        let router = HealthRouter::new(Arc::new(TestClock));

        let error = pollster::block_on(router.snapshot(
            &profile,
            &ConnectionSecrets::default(),
            &Ctx::new(),
        ))
        .expect_err("motor sin adaptador");

        assert_eq!(error.code(), "health.engine-unsupported");
        assert_eq!(
            error.details().get("engine").map(String::as_str),
            Some("SQL Server")
        );
    }

    struct TestClock;
    impl Clock for TestClock {
        fn now(&self) -> arka_db_core::shared::Timestamp {
            arka_db_core::shared::Timestamp::from_unix_millis(1)
        }
    }
}
