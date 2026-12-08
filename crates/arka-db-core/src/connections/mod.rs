// SPDX-License-Identifier: GPL-3.0-or-later

//! Contexto `connections`: perfiles, entornos y política de solo lectura.

pub mod application;
pub mod domain;

pub use domain::{
    Appearance, ConnectionGroup, ConnectionId, ConnectionLocation, ConnectionName,
    ConnectionProfile, ConnectionSecrets, EngineKind, Environment, EnvironmentLabel,
    ReadOnlyPolicy, SecretKind, ServerTarget, SqlitePath, SshAuth, SshTunnel, TlsMode,
};
