// SPDX-License-Identifier: GPL-3.0-or-later

//! Contexto `connections`: perfiles, entornos y política de solo lectura.

pub mod application;
pub mod domain;

pub use domain::{
    ConnectionId, ConnectionLocation, ConnectionName, ConnectionProfile, EngineKind, Environment,
    ReadOnlyPolicy, ServerTarget, SqlitePath,
};
