// SPDX-License-Identifier: GPL-3.0-or-later

//! Router de ejecución SQL: elige el adaptador por motor y abre el túnel SSH si hace falta.

use std::sync::Arc;

use arka_db_core::connections::domain::{ConnectionProfile, EngineKind};
use arka_db_core::connections::{ConnectionSecrets, ServerTarget, TlsMode};
use arka_db_core::query::{QueryExecutor, QueryOptions, QueryOutcome, SqlStatement};
use arka_db_core::shared::{AppResult, Ctx, DomainError};

use crate::session_cache::{tunnel_key, SessionCache};
use crate::tunnel::{Tunnel, TunnelSettings};
use crate::{MySqlQueryExecutor, PostgresQueryExecutor, SqliteQueryExecutor};

/// Plazo para abrir el túnel: `ssh` negocia y se autentica antes de reenviar.
const TUNNEL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(25);

/// Selecciona el adaptador de ejecución según el motor y redirige por el túnel SSH.
pub struct QueryExecutorRouter {
    sqlite: SqliteQueryExecutor,
    mysql: MySqlQueryExecutor,
    postgres: PostgresQueryExecutor,
    tunnels: TunnelSettings,
    /// Túnel vivo por conexión: lo comparten todas las sentencias de su sesión (ADR-0019).
    open_tunnels: SessionCache<Arc<Tunnel>>,
    /// Serializa la apertura para no abrir dos túneles a la vez.
    opening: tokio::sync::Mutex<()>,
}

impl QueryExecutorRouter {
    pub fn new() -> Self {
        Self {
            sqlite: SqliteQueryExecutor::new(),
            mysql: MySqlQueryExecutor::new(),
            postgres: PostgresQueryExecutor::new(),
            tunnels: TunnelSettings::default(),
            open_tunnels: SessionCache::new(),
            opening: tokio::sync::Mutex::new(()),
        }
    }

    pub fn with_tunnel_settings(mut self, tunnels: TunnelSettings) -> Self {
        self.tunnels = tunnels;
        self
    }

    async fn direct(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        statement: &SqlStatement,
        options: QueryOptions,
        ctx: &Ctx,
    ) -> AppResult<QueryOutcome> {
        match profile.engine() {
            EngineKind::Sqlite => {
                self.sqlite
                    .execute(profile, secrets, statement, options, ctx)
                    .await
            }
            EngineKind::MySql | EngineKind::MariaDb => {
                self.mysql
                    .execute(profile, secrets, statement, options, ctx)
                    .await
            }
            EngineKind::Postgres => {
                self.postgres
                    .execute(profile, secrets, statement, options, ctx)
                    .await
            }
            engine => Err(DomainError::new(
                "query.engine-unsupported",
                "Este motor todavía no tiene adaptador de ejecución SQL",
            )
            .with_detail("engine", engine.display_name())),
        }
    }
}

/// Tras un restore, ningún motor reutiliza sesiones abiertas antes (#69).
impl arka_db_core::query::application::SessionInvalidator for QueryExecutorRouter {
    fn invalidate(&self, connection: &arka_db_core::connections::ConnectionId) {
        self.sqlite.invalidate(connection);
        self.mysql.invalidate(connection);
        self.postgres.invalidate(connection);
        self.open_tunnels.remove_connection(connection.as_str());
    }
}

impl Default for QueryExecutorRouter {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl QueryExecutor for QueryExecutorRouter {
    async fn execute(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        statement: &SqlStatement,
        options: QueryOptions,
        ctx: &Ctx,
    ) -> AppResult<QueryOutcome> {
        let (Some(ssh), Some(target)) = (profile.ssh(), profile.location().server_target()) else {
            return self.direct(profile, secrets, statement, options, ctx).await;
        };
        if profile.tls() == TlsMode::VerifyFull {
            return Err(DomainError::new(
                "ssh.tls-verify-unsupported",
                "«Verificar certificado» no funciona aún con túnel SSH: usa «Obligatorio»",
            ));
        }
        let tunnel = {
            let _opening = crate::lock_session(&self.opening, ctx).await?;
            let key = tunnel_key(profile);
            let open = key.as_deref().and_then(|key| self.open_tunnels.get(key));
            if open.as_ref().is_some_and(|tunnel| !tunnel.is_alive()) {
                // Con el túnel caen sus sesiones y las transacciones que tuvieran abiertas.
                let connection = profile.id().as_str();
                self.open_tunnels.remove_connection(connection);
                let lost_mysql = self.mysql.close_sessions(connection);
                let lost_postgres = self.postgres.close_sessions(connection);
                if lost_mysql || lost_postgres {
                    return Err(crate::transaction_lost());
                }
            }
            match open.filter(|tunnel| tunnel.is_alive()) {
                Some(tunnel) => tunnel,
                None => {
                    let tunnel = Arc::new(
                        crate::connect_guard::bounded_connect(
                            "ssh",
                            Tunnel::open(ssh, target.host(), target.port(), secrets, &self.tunnels),
                            ctx,
                            TUNNEL_TIMEOUT,
                        )
                        .await?,
                    );
                    if let Some(key) = key {
                        self.open_tunnels.insert(key, Arc::clone(&tunnel));
                    }
                    tunnel
                }
            }
        };
        let local = ServerTarget::new(
            "127.0.0.1",
            tunnel.local_port,
            target.database().map(str::to_owned),
            target.username().map(str::to_owned),
        )?;
        self.direct(
            &profile.clone().through_open_tunnel(local),
            secrets,
            statement,
            options,
            ctx,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_core::connections::{
        ConnectionId, ConnectionName, Environment, SshAuth, SshTunnel, TlsMode,
    };

    #[tokio::test]
    async fn f_07_1_engines_without_executor_report_a_stable_code() {
        let target = ServerTarget::new("127.0.0.1", 6379, None, None).expect("destino");
        let profile = ConnectionProfile::redis(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Cache").expect("nombre"),
            target,
            Environment::Dev,
        )
        .expect("perfil");
        let statement = SqlStatement::new("SELECT 1").expect("SQL");

        let error = QueryExecutorRouter::new()
            .execute(
                &profile,
                &ConnectionSecrets::default(),
                &statement,
                QueryOptions::default(),
                &Ctx::new(),
            )
            .await
            .expect_err("Redis no ejecuta SQL");

        assert_eq!(error.code(), "query.engine-unsupported");
        assert_eq!(
            error.details().get("engine").map(String::as_str),
            Some("Redis")
        );
    }

    #[tokio::test]
    async fn f_01_6_ssh_with_verify_full_is_rejected_before_opening_the_tunnel() {
        let target =
            ServerTarget::new("db.internal", 5432, Some("shop".to_owned()), None).expect("destino");
        let ssh = SshTunnel::new("bastion.internal", 22, "arka", SshAuth::Agent).expect("ssh");
        let profile = ConnectionProfile::postgres(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Producción").expect("nombre"),
            target,
            Environment::Dev,
        )
        .expect("perfil")
        .with_ssh(Some(ssh))
        .with_tls(TlsMode::VerifyFull);
        let statement = SqlStatement::new("SELECT 1").expect("SQL");

        let error = QueryExecutorRouter::new()
            .execute(
                &profile,
                &ConnectionSecrets::default(),
                &statement,
                QueryOptions::default(),
                &Ctx::new(),
            )
            .await
            .expect_err("verify-full con SSH");

        assert_eq!(error.code(), "ssh.tls-verify-unsupported");
    }
}
