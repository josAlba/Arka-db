// SPDX-License-Identifier: GPL-3.0-or-later

//! Router del keyspace y la consola: elige Redis y abre el túnel SSH si hace falta.
//!
//! Solo Redis implementa `KeyValueReader`/`RedisCommandExecutor` en esta oleada. El router
//! mantiene el túnel vivo durante toda la operación (`RoutedProfile` guarda el proceso) y
//! rechaza motores sin adaptador con un código estable.

use arka_db_core::connections::domain::{ConnectionProfile, EngineKind};
use arka_db_core::connections::{ConnectionSecrets, ServerTarget, TlsMode};
use arka_db_core::keyvalue::application::{KeyValueReader, RedisCommandExecutor};
use arka_db_core::keyvalue::domain::{KeyPage, KeyScan, KeyValueEntry, RedisCommand};
use arka_db_core::shared::{AppResult, Ctx, DomainError};

use crate::redis::{RedisCommandRunner, RedisKeyValueReader};
use crate::tunnel::{Tunnel, TunnelSettings};

pub struct KeyValueRouter {
    redis: RedisKeyValueReader,
    commands: RedisCommandRunner,
    tunnels: TunnelSettings,
}

impl KeyValueRouter {
    pub fn new() -> Self {
        Self {
            redis: RedisKeyValueReader::new(),
            commands: RedisCommandRunner::new(),
            tunnels: TunnelSettings::default(),
        }
    }

    pub fn with_tunnel_settings(mut self, tunnels: TunnelSettings) -> Self {
        self.tunnels = tunnels;
        self
    }

    async fn route(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
    ) -> AppResult<RoutedProfile> {
        if profile.engine() != EngineKind::Redis {
            return Err(DomainError::new(
                "redis.engine-unsupported",
                "Este motor no tiene keyspace ni consola Redis",
            )
            .with_detail("engine", profile.engine().display_name()));
        }

        let (Some(ssh), Some(target)) = (profile.ssh(), profile.location().server_target()) else {
            return Ok(RoutedProfile {
                profile: profile.clone(),
                _tunnel: None,
            });
        };
        if profile.tls() == TlsMode::VerifyFull {
            return Err(DomainError::new(
                "ssh.tls-verify-unsupported",
                "«Verificar certificado» no funciona aún con túnel SSH: usa «Obligatorio»",
            ));
        }
        let tunnel =
            Tunnel::open(ssh, target.host(), target.port(), secrets, &self.tunnels).await?;
        let local = ServerTarget::new(
            "127.0.0.1",
            tunnel.local_port,
            target.database().map(str::to_owned),
            target.username().map(str::to_owned),
        )?;
        Ok(RoutedProfile {
            profile: profile.clone().redirected(local),
            _tunnel: Some(tunnel),
        })
    }
}

impl Default for KeyValueRouter {
    fn default() -> Self {
        Self::new()
    }
}

/// Perfil redirigido y túnel que debe seguir vivo mientras dura la operación.
struct RoutedProfile {
    profile: ConnectionProfile,
    _tunnel: Option<Tunnel>,
}

#[async_trait::async_trait]
impl KeyValueReader for KeyValueRouter {
    async fn scan(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        scan: &KeyScan,
        ctx: &Ctx,
    ) -> AppResult<KeyPage> {
        let routed = self.route(profile, secrets).await?;
        self.redis.scan(&routed.profile, secrets, scan, ctx).await
    }

    async fn key(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        key: &str,
        ctx: &Ctx,
    ) -> AppResult<KeyValueEntry> {
        let routed = self.route(profile, secrets).await?;
        self.redis.key(&routed.profile, secrets, key, ctx).await
    }
}

#[async_trait::async_trait]
impl RedisCommandExecutor for KeyValueRouter {
    async fn run(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        command: &RedisCommand,
        confirm_destructive: bool,
        ctx: &Ctx,
    ) -> AppResult<String> {
        let routed = self.route(profile, secrets).await?;
        self.commands
            .run(&routed.profile, secrets, command, confirm_destructive, ctx)
            .await
    }
}
