// SPDX-License-Identifier: GPL-3.0-or-later

//! Dominio de conexiones. Rust puro: sin E/S, async, serde ni reloj del sistema.

mod connection_group;
mod connection_id;
mod connection_location;
mod connection_name;
mod connection_profile;
mod engine_kind;
mod environment;
mod environment_label;
mod options;
mod read_only_policy;
mod server_target;
mod sqlite_path;

pub use connection_group::ConnectionGroup;
pub use connection_id::ConnectionId;
pub use connection_location::ConnectionLocation;
pub use connection_name::ConnectionName;
pub use connection_profile::ConnectionProfile;
pub use engine_kind::EngineKind;
pub use environment::Environment;
pub use environment_label::EnvironmentLabel;
pub use options::{Appearance, ConnectionSecrets, SecretKind, SshAuth, SshTunnel, TlsMode};
pub use read_only_policy::ReadOnlyPolicy;
pub use server_target::ServerTarget;
pub use sqlite_path::SqlitePath;
