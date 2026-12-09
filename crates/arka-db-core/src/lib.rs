// SPDX-License-Identifier: GPL-3.0-or-later

//! Núcleo de Arka DB: dominio y aplicación.
//!
//! Reglas bloqueantes (ver `tests/architecture.rs`):
//! - el dominio es Rust puro: sin E/S, async, Tauri, drivers, serde ni reloj del sistema;
//! - la aplicación no conoce infraestructura ni motores;
//! - los comandos mutan y devuelven `()`/id; las consultas no mutan y devuelven DTOs.

pub mod advisor;
pub mod assistant;
pub mod backup;
pub mod catalog;
pub mod connections;
pub mod data;
pub mod drivers;
pub mod health;
pub mod history;
pub mod keyvalue;
pub mod map;
pub mod query;
pub mod schema;
pub mod shared;
pub mod system;
