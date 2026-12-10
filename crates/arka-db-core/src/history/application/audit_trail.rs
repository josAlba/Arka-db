// SPDX-License-Identifier: GPL-3.0-or-later

//! Rastro de auditoría para los comandos que mutan (F-11.3, #68).
//!
//! `data.apply` y `redis.command` lo reciben inyectado. El registro es best-effort: el
//! resultado del comando ya está decidido y un fallo del almacén local no debe cambiarlo.

use std::sync::Arc;

use crate::history::application::AuditWriter;
use crate::history::domain::{AuditEntry, AuditOutcome, AuditRisk};
use crate::shared::{Clock, IdGenerator, Timestamp};

/// Qué se audita. El texto ya debe venir redactado: nunca valores ni secretos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEvent {
    pub connection: String,
    pub action: &'static str,
    pub sql_redacted: Option<String>,
    pub risk: AuditRisk,
    pub rows: Option<u64>,
    pub outcome: AuditOutcome,
    pub origin: &'static str,
}

#[derive(Clone)]
pub struct AuditTrail {
    writer: Arc<dyn AuditWriter>,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn IdGenerator>,
}

impl AuditTrail {
    pub fn new(
        writer: Arc<dyn AuditWriter>,
        clock: Arc<dyn Clock>,
        ids: Arc<dyn IdGenerator>,
    ) -> Self {
        Self { writer, clock, ids }
    }

    /// Instante de inicio de la acción, con el reloj inyectado.
    pub fn now(&self) -> Timestamp {
        self.clock.now()
    }

    /// Registra la acción iniciada en `started`. Ignora los errores del almacén.
    pub fn record(&self, started: Timestamp, event: AuditEvent) {
        let elapsed = self
            .clock
            .now()
            .as_unix_millis()
            .saturating_sub(started.as_unix_millis());
        let duration = u64::try_from(elapsed.max(0)).unwrap_or(u64::MAX);
        let entry = AuditEntry::new(
            self.ids.next_id(),
            Some(event.connection),
            event.action,
            event.sql_redacted,
            event.risk,
            started,
            Some(duration),
            event.rows,
            event.outcome,
            event.origin,
        );
        if let Ok(entry) = entry {
            let _ = self.writer.record(&entry);
        }
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::atomic::{AtomicI64, Ordering};

    use super::*;
    use crate::history::application::fakes::FakeHistoryStore;

    /// Reloj que avanza 5 ms en cada lectura.
    #[derive(Default)]
    pub(crate) struct SteppingClock(AtomicI64);

    impl Clock for SteppingClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_unix_millis(1_000 + self.0.fetch_add(5, Ordering::SeqCst))
        }
    }

    pub(crate) struct FixedIds;

    impl IdGenerator for FixedIds {
        fn next_id(&self) -> String {
            "audit-1".to_owned()
        }
    }

    pub(crate) fn trail() -> (AuditTrail, Arc<FakeHistoryStore>) {
        let store = Arc::new(FakeHistoryStore::default());
        let trail = AuditTrail::new(
            store.clone(),
            Arc::new(SteppingClock::default()),
            Arc::new(FixedIds),
        );
        (trail, store)
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::trail;
    use super::*;

    #[test]
    fn f_11_3_issue_68_the_trail_records_a_timed_redacted_entry() {
        let (trail, store) = trail();
        let started = trail.now();

        trail.record(
            started,
            AuditEvent {
                connection: "conn-1".to_owned(),
                action: "data.apply",
                sql_redacted: Some("UPDATE t SET a = ? WHERE id = ?".to_owned()),
                risk: AuditRisk::Write,
                rows: Some(1),
                outcome: AuditOutcome::Success,
                origin: "data",
            },
        );

        let entries = store.audit.lock().expect("lock").clone();
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry.id(), "audit-1");
        assert_eq!(entry.connection(), Some("conn-1"));
        assert_eq!(entry.action(), "data.apply");
        assert_eq!(entry.started_at(), started);
        assert_eq!(entry.duration_ms(), Some(5));
        assert_eq!(entry.rows(), Some(1));
        assert_eq!(entry.origin(), "data");
    }
}
