// SPDX-License-Identifier: GPL-3.0-or-later

//! Contexto `map`: read model del inicio (servidores y bases, sin aristas).

pub mod application;
pub mod domain;

pub use domain::{DatabaseNode, DatabaseStatus, ServerMap, ServerNode, ServerStatus};
