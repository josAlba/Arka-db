// SPDX-License-Identifier: GPL-3.0-or-later

//! Listar el historial local (F-11.1).

use std::sync::Arc;

use arka_db_contract::history::{HistoryPageDto, ListHistory};

use crate::history::application::{history_page_to_dto, HistoryReader};
use crate::history::domain::HistoryFilter;
use crate::shared::{AppResult, Ctx, Handler};

pub struct ListHistoryHandler {
    reader: Arc<dyn HistoryReader>,
}

impl ListHistoryHandler {
    pub fn new(reader: Arc<dyn HistoryReader>) -> Self {
        Self { reader }
    }
}

#[async_trait::async_trait]
impl Handler<ListHistory> for ListHistoryHandler {
    async fn handle(&self, message: ListHistory, _ctx: &Ctx) -> AppResult<HistoryPageDto> {
        let filter = HistoryFilter::new(message.connection, message.limit, message.offset);
        Ok(history_page_to_dto(&self.reader.page(&filter)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_contract::history::QueryHistoryStateDto;
    use arka_db_contract::query::StatementKindDto;
    use arka_db_contract::{Message, MessageKind};

    use crate::history::application::fakes::FakeHistoryStore;
    use crate::history::domain::{QueryHistoryEntry, QueryHistoryState, QueryKind};
    use crate::shared::Timestamp;

    fn entry(id: &str, connection: &str, started_at: i64) -> QueryHistoryEntry {
        QueryHistoryEntry::new(
            id,
            connection,
            "SELECT * FROM customers WHERE id = ?",
            Timestamp::from_unix_millis(started_at),
            12,
            3,
            QueryHistoryState::Ok,
            None,
            QueryKind::Select,
        )
        .expect("entrada")
    }

    #[test]
    fn f_11_1_history_list_maps_the_page_and_passes_the_filter() {
        let store = Arc::new(FakeHistoryStore::default());
        store.history.lock().expect("lock").extend([
            entry("h-1", "conn-1", 1_000),
            entry("h-2", "conn-1", 2_000),
            entry("h-3", "conn-2", 3_000),
        ]);
        let handler = ListHistoryHandler::new(store);

        let page: HistoryPageDto = pollster::block_on(handler.handle(
            ListHistory {
                connection: Some("conn-1".to_owned()),
                limit: 10,
                offset: 0,
            },
            &Ctx::new(),
        ))
        .expect("historial");

        assert_eq!(page.total, 2);
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.items[0].id, "h-2");
        assert_eq!(page.items[0].started_at_unix_ms, 2_000);
        assert_eq!(page.items[0].state, QueryHistoryStateDto::Ok);
        assert_eq!(page.items[0].kind, StatementKindDto::Select);
        assert_eq!(
            page.items[0].sql_redacted,
            "SELECT * FROM customers WHERE id = ?"
        );
    }

    #[test]
    fn f_11_1_history_list_is_a_query_message() {
        assert_eq!(ListHistory::TYPE, "history.list");
        assert_eq!(ListHistory::KIND, MessageKind::Query);
    }
}
