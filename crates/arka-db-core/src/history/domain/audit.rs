// SPDX-License-Identifier: GPL-3.0-or-later

//! Auditoría de acciones que mutan (F-11.3).

use super::filter::PageWindow;
use super::validation::{optional_text, required_text};
use crate::shared::{AppResult, DomainError, Timestamp};

/// Riesgo de una acción auditada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuditRisk {
    Read,
    Write,
    Destructive,
}

impl AuditRisk {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Destructive => "destructive",
        }
    }

    pub fn parse(value: &str) -> AppResult<Self> {
        match value {
            "read" => Ok(Self::Read),
            "write" => Ok(Self::Write),
            "destructive" => Ok(Self::Destructive),
            other => Err(DomainError::new(
                "audit.invalid-risk",
                "El riesgo de auditoría no es válido",
            )
            .with_detail("value", other)),
        }
    }
}

/// Resultado de una acción auditada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuditOutcome {
    Success,
    Error,
    Cancelled,
}

impl AuditOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Error => "error",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn parse(value: &str) -> AppResult<Self> {
        match value {
            "success" => Ok(Self::Success),
            "error" => Ok(Self::Error),
            "cancelled" => Ok(Self::Cancelled),
            other => Err(DomainError::new(
                "audit.invalid-outcome",
                "El resultado de auditoría no es válido",
            )
            .with_detail("value", other)),
        }
    }
}

/// Entrada de auditoría. El SQL, si existe, ya viene redactado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    id: String,
    connection: Option<String>,
    action: String,
    sql_redacted: Option<String>,
    risk: AuditRisk,
    started_at: Timestamp,
    duration_ms: Option<u64>,
    rows: Option<u64>,
    outcome: AuditOutcome,
    origin: String,
}

impl AuditEntry {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: impl Into<String>,
        connection: Option<String>,
        action: impl Into<String>,
        sql_redacted: Option<String>,
        risk: AuditRisk,
        started_at: Timestamp,
        duration_ms: Option<u64>,
        rows: Option<u64>,
        outcome: AuditOutcome,
        origin: impl Into<String>,
    ) -> AppResult<Self> {
        let id = required_text(
            &id.into(),
            "audit.invalid-entry",
            "La entrada de auditoría necesita un identificador",
            "id",
        )?;
        let connection = optional_text(
            connection,
            "audit.invalid-entry",
            "La conexión de la auditoría no es válida",
            "connection",
        )?;
        let action = required_text(
            &action.into(),
            "audit.invalid-entry",
            "La entrada de auditoría necesita una acción",
            "action",
        )?;
        let sql_redacted = optional_text(
            sql_redacted,
            "audit.invalid-entry",
            "El SQL de la auditoría no es válido",
            "sqlRedacted",
        )?;
        let origin = required_text(
            &origin.into(),
            "audit.invalid-entry",
            "La entrada de auditoría necesita un origen",
            "origin",
        )?;

        Ok(Self {
            id,
            connection,
            action,
            sql_redacted,
            risk,
            started_at,
            duration_ms,
            rows,
            outcome,
            origin,
        })
    }

    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn connection(&self) -> Option<&str> {
        self.connection.as_deref()
    }
    pub fn action(&self) -> &str {
        &self.action
    }
    pub fn sql_redacted(&self) -> Option<&str> {
        self.sql_redacted.as_deref()
    }
    pub fn risk(&self) -> AuditRisk {
        self.risk
    }
    pub fn started_at(&self) -> Timestamp {
        self.started_at
    }
    pub fn duration_ms(&self) -> Option<u64> {
        self.duration_ms
    }
    pub fn rows(&self) -> Option<u64> {
        self.rows
    }
    pub fn outcome(&self) -> AuditOutcome {
        self.outcome
    }
    pub fn origin(&self) -> &str {
        &self.origin
    }
}

/// Filtro de lectura de la auditoría.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditFilter {
    window: PageWindow,
}

impl AuditFilter {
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

/// Página de auditoría.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditPage {
    items: Vec<AuditEntry>,
    total: u64,
}

impl AuditPage {
    pub fn new(items: Vec<AuditEntry>, total: u64) -> Self {
        Self { items, total }
    }

    pub fn empty() -> Self {
        Self {
            items: Vec::new(),
            total: 0,
        }
    }

    pub fn items(&self) -> &[AuditEntry] {
        &self.items
    }

    pub fn total(&self) -> u64 {
        self.total
    }
}

/// Retención de la auditoría (SDD 07: 90 días por defecto) con un tope de entradas para que
/// el almacén local no crezca sin límite (#68).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditRetention {
    max_age_days: u32,
    max_entries: u32,
}

impl AuditRetention {
    pub const DEFAULT_MAX_AGE_DAYS: u32 = 90;
    pub const DEFAULT_MAX_ENTRIES: u32 = 50_000;
    const DAY_MS: i64 = 86_400_000;

    pub fn new(max_age_days: u32, max_entries: u32) -> AppResult<Self> {
        if max_age_days == 0 || max_entries == 0 {
            return Err(DomainError::new(
                "audit.invalid-retention",
                "La retención de la auditoría debe conservar al menos un día y una entrada",
            ));
        }
        Ok(Self {
            max_age_days,
            max_entries,
        })
    }

    pub fn max_age_days(self) -> u32 {
        self.max_age_days
    }

    pub fn max_entries(self) -> u32 {
        self.max_entries
    }

    /// Las entradas anteriores a este instante se podan.
    pub fn cutoff(self, now: Timestamp) -> Timestamp {
        let age = i64::from(self.max_age_days).saturating_mul(Self::DAY_MS);
        Timestamp::from_unix_millis(now.as_unix_millis().saturating_sub(age))
    }
}

impl Default for AuditRetention {
    fn default() -> Self {
        Self {
            max_age_days: Self::DEFAULT_MAX_AGE_DAYS,
            max_entries: Self::DEFAULT_MAX_ENTRIES,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_11_3_issue_68_audit_retention_defaults_to_ninety_days() {
        let retention = AuditRetention::default();
        assert_eq!(retention.max_age_days(), 90);
        assert!(retention.max_entries() > 0);

        let now = Timestamp::from_unix_millis(100 * 86_400_000);
        assert_eq!(
            retention.cutoff(now),
            Timestamp::from_unix_millis(10 * 86_400_000)
        );
        assert_eq!(
            AuditRetention::default().cutoff(Timestamp::from_unix_millis(0)),
            Timestamp::from_unix_millis(-90 * 86_400_000)
        );
    }

    #[test]
    fn f_11_3_issue_68_audit_retention_must_keep_something() {
        assert_eq!(
            AuditRetention::new(0, 10).expect_err("días").code(),
            "audit.invalid-retention"
        );
        assert_eq!(
            AuditRetention::new(30, 0).expect_err("entradas").code(),
            "audit.invalid-retention"
        );
        let custom = AuditRetention::new(30, 500).expect("retención");
        assert_eq!((custom.max_age_days(), custom.max_entries()), (30, 500));
    }

    #[test]
    fn f_11_3_audit_entry_validates_action_and_origin() {
        assert_eq!(
            AuditEntry::new(
                "a-1",
                None,
                "  ",
                None,
                AuditRisk::Read,
                Timestamp::from_unix_millis(1),
                None,
                None,
                AuditOutcome::Success,
                "query",
            )
            .expect_err("acción vacía")
            .code(),
            "audit.invalid-entry"
        );
        assert_eq!(
            AuditEntry::new(
                "a-1",
                None,
                "query.execute",
                None,
                AuditRisk::Read,
                Timestamp::from_unix_millis(1),
                None,
                None,
                AuditOutcome::Success,
                " ",
            )
            .expect_err("origen vacío")
            .code(),
            "audit.invalid-entry"
        );
    }

    #[test]
    fn f_11_3_audit_entry_keeps_values_and_parses_persisted_enums() {
        let entry = AuditEntry::new(
            "a-1",
            Some(" conn-1 ".to_owned()),
            " query.execute ",
            Some(" DELETE FROM customers WHERE id = ? ".to_owned()),
            AuditRisk::Destructive,
            Timestamp::from_unix_millis(1_000),
            Some(40),
            Some(1),
            AuditOutcome::Success,
            " query ",
        )
        .expect("entrada válida");

        assert_eq!(entry.id(), "a-1");
        assert_eq!(entry.connection(), Some("conn-1"));
        assert_eq!(entry.action(), "query.execute");
        assert_eq!(
            entry.sql_redacted(),
            Some("DELETE FROM customers WHERE id = ?")
        );
        assert_eq!(entry.risk(), AuditRisk::Destructive);
        assert_eq!(entry.started_at().as_unix_millis(), 1_000);
        assert_eq!(entry.duration_ms(), Some(40));
        assert_eq!(entry.rows(), Some(1));
        assert_eq!(entry.outcome(), AuditOutcome::Success);
        assert_eq!(entry.origin(), "query");

        assert_eq!(AuditRisk::parse("write").expect("riesgo"), AuditRisk::Write);
        assert_eq!(
            AuditRisk::parse("unknown")
                .expect_err("riesgo inválido")
                .code(),
            "audit.invalid-risk"
        );
        assert_eq!(
            AuditOutcome::parse("cancelled").expect("resultado"),
            AuditOutcome::Cancelled
        );
        assert_eq!(
            AuditOutcome::parse("unknown")
                .expect_err("resultado inválido")
                .code(),
            "audit.invalid-outcome"
        );
    }

    #[test]
    fn f_11_3_audit_filter_normalizes_the_window() {
        let filter = AuditFilter::new(Some(" ".to_owned()), 0, 3);
        assert_eq!(filter.connection(), None);
        assert_eq!(filter.limit(), 100);
        assert_eq!(filter.offset(), 3);
    }
}
