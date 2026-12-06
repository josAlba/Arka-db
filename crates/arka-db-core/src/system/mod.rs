// SPDX-License-Identifier: GPL-3.0-or-later

//! Consultas operativas del motor (no pertenecen a un contexto de negocio).

pub mod application;

pub use application::{PingHandler, PingQuery, PING_TYPE};
