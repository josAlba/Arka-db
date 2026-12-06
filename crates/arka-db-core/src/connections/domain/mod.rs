// SPDX-License-Identifier: GPL-3.0-or-later

//! Dominio de conexiones. Rust puro: sin E/S, async, serde ni reloj del sistema.

mod connection_id;
mod engine_kind;
mod environment;
mod read_only_policy;

pub use connection_id::ConnectionId;
pub use engine_kind::EngineKind;
pub use environment::Environment;
pub use read_only_policy::ReadOnlyPolicy;
