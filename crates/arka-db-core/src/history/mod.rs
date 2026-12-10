// SPDX-License-Identifier: GPL-3.0-or-later

//! Contexto `history`: historial local, consultas guardadas y auditoría (F-11).

pub mod application;
pub mod domain;

pub use application::{
    AuditReader, AuditWriter, ClearHistoryHandler, DeleteSavedQueryHandler, HistoryReader,
    HistoryWriter, ListAuditHandler, ListHistoryHandler, ListSavedQueriesHandler, SaveQueryHandler,
    SavedQueryReader, SavedQueryWriter,
};
pub use domain::{
    AuditEntry, AuditFilter, AuditOutcome, AuditPage, AuditRetention, AuditRisk, HistoryFilter,
    HistoryPage, HistoryRetention, QueryHistoryEntry, QueryHistoryState, QueryKind, SavedQuery,
    SavedQueryId,
};
