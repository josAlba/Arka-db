// SPDX-License-Identifier: GPL-3.0-or-later

//! Traducción del borrador del wizard a un perfil de dominio y sus secretos en memoria.

use arka_db_contract::connection::{ConnectionDraft, EngineKindDto, SshAuthDto, TlsModeDto};

use crate::connections::application::environment_from_dto;
use crate::connections::domain::{
    Appearance, ConnectionGroup, ConnectionId, ConnectionName, ConnectionProfile,
    ConnectionSecrets, EnvironmentLabel, ServerTarget, SqlitePath, SshAuth, SshTunnel, TlsMode,
};
use crate::shared::{AppResult, DomainError};

pub(super) fn filled(value: Option<String>) -> Option<String> {
    value.filter(|text| !text.is_empty())
}

/// Traduce el borrador a perfil (sin secretos) y secretos (solo en memoria).
pub(super) fn assemble(
    id: ConnectionId,
    draft: ConnectionDraft,
) -> AppResult<(ConnectionProfile, ConnectionSecrets)> {
    let name = ConnectionName::new(draft.name)?;
    let environment = environment_from_dto(draft.environment);
    let environment_label = match filled(draft.environment_label) {
        Some(label) => Some(EnvironmentLabel::new(label)?),
        None => None,
    };
    let read_only = draft.read_only;
    let appearance = Appearance::new(filled(draft.color), filled(draft.icon))?;
    let group = match filled(draft.group) {
        Some(group) => Some(ConnectionGroup::new(group)?),
        None => None,
    };
    let favorite = draft.favorite;
    let mut secrets = ConnectionSecrets::default();

    if draft.engine == EngineKindDto::Sqlite {
        let path = SqlitePath::new(draft.path)?;
        let profile = ConnectionProfile::sqlite(id, name, path, environment)?;
        return Ok((
            profile
                .with_environment_label(environment_label)
                .with_read_only_override(read_only)
                .with_appearance(appearance)
                .with_group(group)
                .with_favorite(favorite),
            secrets,
        ));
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
        .with_environment_label(environment_label)
        .with_read_only_override(read_only)
        .with_appearance(appearance)
        .with_group(group)
        .with_favorite(favorite);
    Ok((profile, secrets))
}
