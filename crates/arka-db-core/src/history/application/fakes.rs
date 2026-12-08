// SPDX-License-Identifier: GPL-3.0-or-later

//! Dobles en memoria de los puertos de `history`, solo para tests.

use std::sync::Mutex;

use super::{
    AuditReader, AuditWriter, HistoryReader, HistoryWriter, SavedQueryReader, SavedQueryWriter,
};
use crate::history::domain::{
    AuditEntry, AuditFilter, AuditPage, HistoryFilter, HistoryPage, QueryHistoryEntry, SavedQuery,
};
use crate::shared::AppResult;

#[derive(Default)]
pub(crate) struct FakeHistoryStore {
    pub history: Mutex<Vec<QueryHistoryEntry>>,
    pub saved: Mutex<Vec<SavedQuery>>,
    pub audit: Mutex<Vec<AuditEntry>>,
}

impl HistoryReader for FakeHistoryStore {
    fn page(&self, filter: &HistoryFilter) -> AppResult<HistoryPage> {
        let items = self.history.lock().expect("lock");
        let mut filtered: Vec<QueryHistoryEntry> = items
            .iter()
            .filter(|entry| {
                filter
                    .connection()
                    .is_none_or(|connection| entry.connection() == connection)
            })
            .cloned()
            .collect();
        filtered.sort_by_key(|item| std::cmp::Reverse(item.started_at()));
        let total = u64::try_from(filtered.len()).unwrap_or(u64::MAX);
        let page = filtered
            .into_iter()
            .skip(filter.offset() as usize)
            .take(filter.limit() as usize)
            .collect();
        Ok(HistoryPage::new(page, total))
    }
}

impl HistoryWriter for FakeHistoryStore {
    fn record(&self, entry: &QueryHistoryEntry) -> AppResult<()> {
        self.history.lock().expect("lock").push(entry.clone());
        Ok(())
    }

    fn clear(&self, connection: Option<&str>) -> AppResult<()> {
        let mut items = self.history.lock().expect("lock");
        match connection {
            Some(connection) => items.retain(|entry| entry.connection() != connection),
            None => items.clear(),
        }
        Ok(())
    }
}

impl SavedQueryReader for FakeHistoryStore {
    fn list(&self, connection: Option<&str>) -> AppResult<Vec<SavedQuery>> {
        let items = self.saved.lock().expect("lock");
        Ok(items
            .iter()
            .filter(|query| {
                connection.is_none_or(|connection| query.connection() == Some(connection))
            })
            .cloned()
            .collect())
    }
}

impl SavedQueryWriter for FakeHistoryStore {
    fn save(&self, query: &SavedQuery) -> AppResult<()> {
        let mut items = self.saved.lock().expect("lock");
        items.retain(|stored| stored.id() != query.id());
        items.push(query.clone());
        Ok(())
    }

    fn delete(&self, id: &str) -> AppResult<()> {
        self.saved
            .lock()
            .expect("lock")
            .retain(|query| query.id() != id);
        Ok(())
    }
}

impl AuditReader for FakeHistoryStore {
    fn page(&self, filter: &AuditFilter) -> AppResult<AuditPage> {
        let entries = self.audit.lock().expect("lock");
        let mut filtered: Vec<AuditEntry> = entries
            .iter()
            .filter(|entry| {
                filter
                    .connection()
                    .is_none_or(|connection| entry.connection() == Some(connection))
            })
            .cloned()
            .collect();
        filtered.sort_by_key(|item| std::cmp::Reverse(item.started_at()));
        let total = u64::try_from(filtered.len()).unwrap_or(u64::MAX);
        let page = filtered
            .into_iter()
            .skip(filter.offset() as usize)
            .take(filter.limit() as usize)
            .collect();
        Ok(AuditPage::new(page, total))
    }
}

impl AuditWriter for FakeHistoryStore {
    fn record(&self, entry: &AuditEntry) -> AppResult<()> {
        self.audit.lock().expect("lock").push(entry.clone());
        Ok(())
    }
}
