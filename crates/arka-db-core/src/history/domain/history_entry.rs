// SPDX-License-Identifier: GPL-3.0-or-later

//! Entrada del historial local de consultas (F-11.1).

use super::filter::PageWindow;
use super::validation::required_text;
use crate::shared::{AppResult, DomainError, Timestamp};

/// Estado final de una ejecución registrada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QueryHistoryState {
    Ok,
    Error,
    Cancelled,
}

impl QueryHistoryState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Error => "error",
            Self::Cancelled => "cancelled",
        }
    }

    /// Reconstruye el estado desde el texto persistido.
    pub fn parse(value: &str) -> AppResult<Self> {
        match value {
            "ok" => Ok(Self::Ok),
            "error" => Ok(Self::Error),
            "cancelled" => Ok(Self::Cancelled),
            other => Err(DomainError::new(
                "history.invalid-state",
                "El estado del historial no es válido",
            )
            .with_detail("value", other)),
        }
    }
}

/// Clase de la sentencia ejecutada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QueryKind {
    Select,
    Insert,
    Update,
    Delete,
    Ddl,
    Other,
}

impl QueryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Select => "select",
            Self::Insert => "insert",
            Self::Update => "update",
            Self::Delete => "delete",
            Self::Ddl => "ddl",
            Self::Other => "other",
        }
    }

    pub fn parse(value: &str) -> AppResult<Self> {
        match value {
            "select" => Ok(Self::Select),
            "insert" => Ok(Self::Insert),
            "update" => Ok(Self::Update),
            "delete" => Ok(Self::Delete),
            "ddl" => Ok(Self::Ddl),
            "other" => Ok(Self::Other),
            other => Err(DomainError::new(
                "history.invalid-kind",
                "La clase de la sentencia no es válida",
            )
            .with_detail("value", other)),
        }
    }
}

/// Entrada del historial. Su SQL siempre está redactado antes de construirse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryHistoryEntry {
    id: String,
    connection: String,
    sql_redacted: String,
    started_at: Timestamp,
    duration_ms: u64,
    rows: u64,
    state: QueryHistoryState,
    error: Option<String>,
    kind: QueryKind,
}

impl QueryHistoryEntry {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: impl Into<String>,
        connection: impl Into<String>,
        sql_redacted: impl Into<String>,
        started_at: Timestamp,
        duration_ms: u64,
        rows: u64,
        state: QueryHistoryState,
        error: Option<String>,
        kind: QueryKind,
    ) -> AppResult<Self> {
        let id = required_text(
            &id.into(),
            "history.invalid-entry",
            "La entrada del historial necesita un identificador",
            "id",
        )?;
        let connection = required_text(
            &connection.into(),
            "history.invalid-entry",
            "La entrada del historial necesita una conexión",
            "connection",
        )?;
        let sql_redacted = required_text(
            &sql_redacted.into(),
            "history.invalid-entry",
            "La entrada del historial necesita SQL",
            "sqlRedacted",
        )?;

        Ok(Self {
            id,
            connection,
            sql_redacted,
            started_at,
            duration_ms,
            rows,
            state,
            error,
            kind,
        })
    }

    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn connection(&self) -> &str {
        &self.connection
    }
    pub fn sql_redacted(&self) -> &str {
        &self.sql_redacted
    }
    pub fn started_at(&self) -> Timestamp {
        self.started_at
    }
    pub fn duration_ms(&self) -> u64 {
        self.duration_ms
    }
    pub fn rows(&self) -> u64 {
        self.rows
    }
    pub fn state(&self) -> QueryHistoryState {
        self.state
    }
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    pub fn kind(&self) -> QueryKind {
        self.kind
    }
}

/// Filtro de lectura del historial.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryFilter {
    window: PageWindow,
}

impl HistoryFilter {
    pub fn new(connection: Option<String>, limit: u32, offset: u32) -> Self {
        Self {
            window: PageWindow::new(connection, limit, offset),
        }
    }

    pub fn connection(&self) -> Option<&str> {
        self.window.connection()
    }
    pub fn limit(&self) -> u32 {
        self.window.limit()
    }
    pub fn offset(&self) -> u32 {
        self.window.offset()
    }
}

/// Página del historial.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryPage {
    items: Vec<QueryHistoryEntry>,
    total: u64,
}

impl HistoryPage {
    pub fn new(items: Vec<QueryHistoryEntry>, total: u64) -> Self {
        Self { items, total }
    }

    pub fn empty() -> Self {
        Self {
            items: Vec::new(),
            total: 0,
        }
    }

    pub fn items(&self) -> &[QueryHistoryEntry] {
        &self.items
    }

    pub fn total(&self) -> u64 {
        self.total
    }
}

/// Retención del historial por conexión (F-11.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryRetention {
    max_per_connection: u32,
}

impl HistoryRetention {
    pub const DEFAULT_MAX_PER_CONNECTION: u32 = 1_000;

    pub fn new(max_per_connection: u32) -> AppResult<Self> {
        if max_per_connection == 0 {
            return Err(DomainError::new(
                "history.invalid-retention",
                "La retención del historial debe conservar al menos una entrada",
            ));
        }
        Ok(Self { max_per_connection })
    }

    pub fn max_per_connection(self) -> u32 {
        self.max_per_connection
    }
}

impl Default for HistoryRetention {
    fn default() -> Self {
        Self {
            max_per_connection: Self::DEFAULT_MAX_PER_CONNECTION,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::filter::MAX_PAGE_LIMIT;
    use super::*;

    fn entry() -> QueryHistoryEntry {
        QueryHistoryEntry::new(
            "h-1",
            "conn-1",
            "SELECT * FROM users WHERE id = ?",
            Timestamp::from_unix_millis(1_000),
            12,
            3,
            QueryHistoryState::Ok,
            None,
            QueryKind::Select,
        )
        .expect("entrada válida")
    }

    #[test]
    fn f_11_1_history_entry_rejects_empty_fields_and_parses_persisted_values() {
        assert_eq!(
            QueryHistoryEntry::new(
                "",
                "conn-1",
                "SELECT 1",
                Timestamp::from_unix_millis(1),
                0,
                0,
                QueryHistoryState::Ok,
                None,
                QueryKind::Select,
            )
            .expect_err("id vacío")
            .code(),
            "history.invalid-entry"
        );
        assert_eq!(
            QueryHistoryEntry::new(
                "h-1",
                "conn-1",
                "   ",
                Timestamp::from_unix_millis(1),
                0,
                0,
                QueryHistoryState::Ok,
                None,
                QueryKind::Select,
            )
            .expect_err("sql vacío")
            .code(),
            "history.invalid-entry"
        );

        assert_eq!(
            QueryHistoryState::parse("cancelled").expect("estado"),
            QueryHistoryState::Cancelled
        );
        assert_eq!(
            QueryHistoryState::parse("unknown")
                .expect_err("estado inválido")
                .code(),
            "history.invalid-state"
        );
        assert_eq!(QueryKind::parse("ddl").expect("clase"), QueryKind::Ddl);
        assert_eq!(
            QueryKind::parse("unknown")
                .expect_err("clase inválida")
                .code(),
            "history.invalid-kind"
        );
    }

    #[test]
    fn f_11_1_history_entry_keeps_its_values() {
        let entry = entry();
        assert_eq!(entry.id(), "h-1");
        assert_eq!(entry.connection(), "conn-1");
        assert_eq!(entry.sql_redacted(), "SELECT * FROM users WHERE id = ?");
        assert_eq!(entry.started_at().as_unix_millis(), 1_000);
        assert_eq!(entry.duration_ms(), 12);
        assert_eq!(entry.rows(), 3);
        assert_eq!(entry.state(), QueryHistoryState::Ok);
        assert_eq!(entry.error(), None);
        assert_eq!(entry.kind(), QueryKind::Select);
    }

    #[test]
    fn f_11_1_history_filter_normalizes_empty_connection_and_limits() {
        let filter = HistoryFilter::new(Some("  ".to_owned()), 0, 7);
        assert_eq!(filter.connection(), None);
        assert_eq!(filter.limit(), 100);
        assert_eq!(filter.offset(), 7);

        let filter = HistoryFilter::new(Some(" conn-1 ".to_owned()), 9_999, 0);
        assert_eq!(filter.connection(), Some("conn-1"));
        assert_eq!(filter.limit(), MAX_PAGE_LIMIT);
    }

    #[test]
    fn f_11_1_retention_requires_a_positive_limit() {
        assert_eq!(
            HistoryRetention::new(0).expect_err("retención cero").code(),
            "history.invalid-retention"
        );
        assert_eq!(HistoryRetention::default().max_per_connection(), 1_000);
        assert_eq!(
            HistoryRetention::new(25)
                .expect("retención válida")
                .max_per_connection(),
            25
        );
    }
}
