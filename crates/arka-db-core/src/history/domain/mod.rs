// SPDX-License-Identifier: GPL-3.0-or-later

//! Dominio de `history`: historial, consultas guardadas y auditoría.
//!
//! Rust puro: sin E/S, async, serde ni reloj del sistema. Las entradas se construyen con
//! identificadores y marcas de tiempo inyectados por la aplicación.

mod audit;
mod filter;
mod history_entry;
mod saved_query;
mod validation;

pub use audit::{AuditEntry, AuditFilter, AuditOutcome, AuditPage, AuditRetention, AuditRisk};
pub use filter::{normalize_connection, DEFAULT_PAGE_LIMIT, MAX_PAGE_LIMIT};
pub use history_entry::{
    HistoryFilter, HistoryPage, HistoryRetention, QueryHistoryEntry, QueryHistoryState, QueryKind,
};
pub use saved_query::{SavedQuery, SavedQueryId};
