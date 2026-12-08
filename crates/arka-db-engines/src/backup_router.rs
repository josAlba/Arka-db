// SPDX-License-Identifier: GPL-3.0-or-later

//! Routers de copia de seguridad: eligen el adaptador por motor y abren el túnel SSH.

use std::sync::Arc;

use arka_db_core::backup::application::{BackupRunner, RestoreRunner};
use arka_db_core::backup::domain::{BackupArtifact, DumpRequest, RestoreRequest};
use arka_db_core::connections::domain::{ConnectionProfile, EngineKind};
use arka_db_core::connections::{ConnectionSecrets, ServerTarget, TlsMode};
use arka_db_core::shared::{AppResult, Clock, Ctx, DomainError};

use crate::backup::{BackupSettings, MySqlBackup, PostgresBackup, SqliteBackup};
use crate::tunnel::{Tunnel, TunnelSettings};

/// Selecciona el adaptador de dump según el motor.
pub struct DumpRouter {
    sqlite: SqliteBackup,
    mysql: MySqlBackup,
    postgres: PostgresBackup,
    settings: BackupSettings,
}

impl DumpRouter {
    pub fn new(clock: Arc<dyn Clock>, settings: BackupSettings) -> Self {
        Self {
            sqlite: SqliteBackup::new(Arc::clone(&clock), settings.clone()),
            mysql: MySqlBackup::new(Arc::clone(&clock), settings.clone()),
            postgres: PostgresBackup::new(clock, settings.clone()),
            settings,
        }
    }

    pub fn with_tunnel_settings(mut self, tunnels: TunnelSettings) -> Self {
        self.settings.tunnels = tunnels;
        self
    }

    async fn direct(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        request: &DumpRequest,
        ctx: &Ctx,
    ) -> AppResult<BackupArtifact> {
        match profile.engine() {
            EngineKind::Sqlite => self.sqlite.dump(profile, secrets, request, ctx).await,
            EngineKind::MySql | EngineKind::MariaDb => {
                self.mysql.dump(profile, secrets, request, ctx).await
            }
            EngineKind::Postgres => self.postgres.dump(profile, secrets, request, ctx).await,
            engine => Err(unsupported_engine(engine)),
        }
    }
}

#[async_trait::async_trait]
impl BackupRunner for DumpRouter {
    async fn dump(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        request: &DumpRequest,
        ctx: &Ctx,
    ) -> AppResult<BackupArtifact> {
        let (Some(ssh), Some(target)) = (profile.ssh(), profile.location().server_target()) else {
            return self.direct(profile, secrets, request, ctx).await;
        };
        if profile.tls() == TlsMode::VerifyFull {
            return Err(DomainError::new(
                "ssh.tls-verify-unsupported",
                "«Verificar certificado» no funciona aún con túnel SSH: usa «Obligatorio»",
            ));
        }
        let tunnel = Tunnel::open(
            ssh,
            target.host(),
            target.port(),
            secrets,
            &self.settings.tunnels,
        )
        .await?;
        let local = ServerTarget::new(
            "127.0.0.1",
            tunnel.local_port,
            target.database().map(str::to_owned),
            target.username().map(str::to_owned),
        )?;
        self.direct(&profile.clone().redirected(local), secrets, request, ctx)
            .await
    }
}

/// Selecciona el adaptador de restauración según el motor.
pub struct RestoreRouter {
    sqlite: SqliteBackup,
    mysql: MySqlBackup,
    postgres: PostgresBackup,
    settings: BackupSettings,
}

impl RestoreRouter {
    pub fn new(clock: Arc<dyn Clock>, settings: BackupSettings) -> Self {
        Self {
            sqlite: SqliteBackup::new(Arc::clone(&clock), settings.clone()),
            mysql: MySqlBackup::new(Arc::clone(&clock), settings.clone()),
            postgres: PostgresBackup::new(clock, settings.clone()),
            settings,
        }
    }

    pub fn with_tunnel_settings(mut self, tunnels: TunnelSettings) -> Self {
        self.settings.tunnels = tunnels;
        self
    }

    async fn direct(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        request: &RestoreRequest,
        ctx: &Ctx,
    ) -> AppResult<()> {
        match profile.engine() {
            EngineKind::Sqlite => self.sqlite.restore(profile, secrets, request, ctx).await,
            EngineKind::MySql | EngineKind::MariaDb => {
                self.mysql.restore(profile, secrets, request, ctx).await
            }
            EngineKind::Postgres => self.postgres.restore(profile, secrets, request, ctx).await,
            engine => Err(unsupported_engine(engine)),
        }
    }
}

#[async_trait::async_trait]
impl RestoreRunner for RestoreRouter {
    async fn restore(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        request: &RestoreRequest,
        ctx: &Ctx,
    ) -> AppResult<()> {
        let (Some(ssh), Some(target)) = (profile.ssh(), profile.location().server_target()) else {
            return self.direct(profile, secrets, request, ctx).await;
        };
        if profile.tls() == TlsMode::VerifyFull {
            return Err(DomainError::new(
                "ssh.tls-verify-unsupported",
                "«Verificar certificado» no funciona aún con túnel SSH: usa «Obligatorio»",
            ));
        }
        let tunnel = Tunnel::open(
            ssh,
            target.host(),
            target.port(),
            secrets,
            &self.settings.tunnels,
        )
        .await?;
        let local = ServerTarget::new(
            "127.0.0.1",
            tunnel.local_port,
            target.database().map(str::to_owned),
            target.username().map(str::to_owned),
        )?;
        self.direct(&profile.clone().redirected(local), secrets, request, ctx)
            .await
    }
}

fn unsupported_engine(engine: EngineKind) -> DomainError {
    DomainError::new(
        "backup.engine-unsupported",
        "Este motor todavía no tiene adaptador de copia de seguridad",
    )
    .with_detail("engine", engine.display_name())
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_core::backup::domain::{DumpContent, DumpFormat, DumpScope};
    use arka_db_core::connections::{ConnectionId, ConnectionName, Environment};
    use arka_db_core::shared::Timestamp;

    struct FixedClock;

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_unix_millis(1)
        }
    }

    fn redis() -> ConnectionProfile {
        let target = ServerTarget::new("127.0.0.1", 6379, None, None).expect("destino");
        ConnectionProfile::redis(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Cache").expect("nombre"),
            target,
            Environment::Dev,
        )
        .expect("perfil")
    }

    #[tokio::test]
    async fn f_18_1_engines_without_a_backup_adapter_report_a_stable_code() {
        let request = DumpRequest::new(
            ConnectionId::new("conn-1").expect("id"),
            DumpScope::Database,
            None,
            Vec::new(),
            DumpContent::SchemaAndData,
            DumpFormat::Sql,
            "/tmp/cache.sql",
            false,
        )
        .expect("petición");

        let error = DumpRouter::new(Arc::new(FixedClock), BackupSettings::default())
            .dump(
                &redis(),
                &ConnectionSecrets::default(),
                &request,
                &Ctx::new(),
            )
            .await
            .expect_err("Redis no tiene dump");

        assert_eq!(error.code(), "backup.engine-unsupported");
        assert_eq!(
            error.details().get("engine").map(String::as_str),
            Some("Redis")
        );
    }

    #[tokio::test]
    async fn f_18_1_ssh_with_verify_full_is_rejected_before_opening_the_tunnel() {
        use arka_db_core::connections::{SshAuth, SshTunnel};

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
        let request = DumpRequest::new(
            ConnectionId::new("conn-1").expect("id"),
            DumpScope::Database,
            None,
            Vec::new(),
            DumpContent::SchemaAndData,
            DumpFormat::Sql,
            "/tmp/shop.sql",
            false,
        )
        .expect("petición");

        let error = DumpRouter::new(Arc::new(FixedClock), BackupSettings::default())
            .dump(
                &profile,
                &ConnectionSecrets::default(),
                &request,
                &Ctx::new(),
            )
            .await
            .expect_err("verify-full con SSH");

        assert_eq!(error.code(), "ssh.tls-verify-unsupported");
    }
}
