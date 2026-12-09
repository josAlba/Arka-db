// SPDX-License-Identifier: GPL-3.0-or-later

//! Puertos del contexto `history`, separados por lectura y escritura (CQRS + ISP).

use crate::history::domain::{
    AuditEntry, AuditFilter, AuditPage, HistoryFilter, HistoryPage, QueryHistoryEntry, SavedQuery,
};
use crate::shared::AppResult;

/// Lectura paginada del historial local.
pub trait HistoryReader: Send + Sync {
    fn page(&self, filter: &HistoryFilter) -> AppResult<HistoryPage>;
}

/// Registro y borrado del historial local.
pub trait HistoryWriter: Send + Sync {
    fn record(&self, entry: &QueryHistoryEntry) -> AppResult<()>;

    /// Borra todo el historial o solo el de una conexión.
    fn clear(&self, connection: Option<&str>) -> AppResult<()>;
}

/// Lectura de consultas guardadas.
pub trait SavedQueryReader: Send + Sync {
    fn list(&self, connection: Option<&str>) -> AppResult<Vec<SavedQuery>>;
}

/// Escritura de consultas guardadas.
pub trait SavedQueryWriter: Send + Sync {
    fn save(&self, query: &SavedQuery) -> AppResult<()>;

    fn delete(&self, id: &str) -> AppResult<()>;
}

/// Lectura paginada de la auditoría.
pub trait AuditReader: Send + Sync {
    fn page(&self, filter: &AuditFilter) -> AppResult<AuditPage>;
}

/// Registro de auditoría. Queda listo para que otros comandos (F-09) auditen sus mutaciones.
pub trait AuditWriter: Send + Sync {
    fn record(&self, entry: &AuditEntry) -> AppResult<()>;
}
