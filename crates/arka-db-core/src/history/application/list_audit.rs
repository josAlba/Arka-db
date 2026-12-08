// SPDX-License-Identifier: GPL-3.0-or-later

//! Listar la auditoría (F-11.3).

use std::sync::Arc;

use arka_db_contract::history::{AuditPageDto, ListAudit};

use crate::history::application::{audit_page_to_dto, AuditReader};
use crate::history::domain::AuditFilter;
use crate::shared::{AppResult, Ctx, Handler};

pub struct ListAuditHandler {
    reader: Arc<dyn AuditReader>,
}

impl ListAuditHandler {
    pub fn new(reader: Arc<dyn AuditReader>) -> Self {
        Self { reader }
    }
}

#[async_trait::async_trait]
impl Handler<ListAudit> for ListAuditHandler {
    async fn handle(&self, message: ListAudit, _ctx: &Ctx) -> AppResult<AuditPageDto> {
        let filter = AuditFilter::new(message.connection, message.limit, message.offset);
        Ok(audit_page_to_dto(&self.reader.page(&filter)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_contract::history::{AuditOutcomeDto, AuditRiskDto};
    use arka_db_contract::{Message, MessageKind};

    use crate::history::application::fakes::FakeHistoryStore;
    use crate::history::domain::{AuditEntry, AuditOutcome, AuditRisk};
    use crate::shared::Timestamp;

    fn entry(id: &str, connection: Option<&str>, started_at: i64) -> AuditEntry {
        AuditEntry::new(
            id,
            connection.map(str::to_owned),
            "query.execute",
            Some("DELETE FROM customers WHERE id = ?".to_owned()),
            AuditRisk::Destructive,
            Timestamp::from_unix_millis(started_at),
            Some(40),
            Some(1),
            AuditOutcome::Success,
            "query",
        )
        .expect("entrada")
    }

    #[test]
    fn f_11_3_audit_list_maps_the_page_and_passes_the_filter() {
        let store = Arc::new(FakeHistoryStore::default());
        store.audit.lock().expect("lock").extend([
            entry("a-1", Some("conn-1"), 1_000),
            entry("a-2", Some("conn-1"), 2_000),
            entry("a-3", Some("conn-2"), 3_000),
        ]);
        let handler = ListAuditHandler::new(store);

        let page = pollster::block_on(handler.handle(
            ListAudit {
                connection: Some("conn-1".to_owned()),
                limit: 10,
                offset: 0,
            },
            &Ctx::new(),
        ))
        .expect("auditoría");

        assert_eq!(page.total, 2);
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.items[0].id, "a-2");
        assert_eq!(page.items[0].risk, AuditRiskDto::Destructive);
        assert_eq!(page.items[0].outcome, AuditOutcomeDto::Success);
        assert_eq!(page.items[0].origin, "query");
        assert_eq!(
            page.items[0].sql_redacted.as_deref(),
            Some("DELETE FROM customers WHERE id = ?")
        );
    }

    #[test]
    fn f_11_3_audit_list_is_a_query_message() {
        assert_eq!(ListAudit::TYPE, "audit.list");
        assert_eq!(ListAudit::KIND, MessageKind::Query);
    }
}
