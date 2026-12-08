// SPDX-License-Identifier: GPL-3.0-or-later

//! Borrar el historial local (F-11.1).

use std::sync::Arc;

use arka_db_contract::history::ClearHistory;

use crate::history::application::HistoryWriter;
use crate::history::domain::normalize_connection;
use crate::shared::{AppResult, Ctx, Handler};

pub struct ClearHistoryHandler {
    writer: Arc<dyn HistoryWriter>,
}

impl ClearHistoryHandler {
    pub fn new(writer: Arc<dyn HistoryWriter>) -> Self {
        Self { writer }
    }
}

#[async_trait::async_trait]
impl Handler<ClearHistory> for ClearHistoryHandler {
    async fn handle(&self, message: ClearHistory, _ctx: &Ctx) -> AppResult<()> {
        let connection = normalize_connection(message.connection);
        self.writer.clear(connection.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_contract::{Message, MessageKind};

    use crate::history::application::fakes::FakeHistoryStore;
    use crate::history::domain::{QueryHistoryEntry, QueryHistoryState, QueryKind};
    use crate::shared::Timestamp;

    fn entry(id: &str, connection: &str) -> QueryHistoryEntry {
        QueryHistoryEntry::new(
            id,
            connection,
            "SELECT 1",
            Timestamp::from_unix_millis(1),
            1,
            1,
            QueryHistoryState::Ok,
            None,
            QueryKind::Select,
        )
        .expect("entrada")
    }

    #[test]
    fn f_11_1_clear_history_can_target_one_connection_or_everything() {
        let store = Arc::new(FakeHistoryStore::default());
        store
            .history
            .lock()
            .expect("lock")
            .extend([entry("h-1", "conn-1"), entry("h-2", "conn-2")]);
        let handler = ClearHistoryHandler::new(store.clone());

        pollster::block_on(handler.handle(
            ClearHistory {
                connection: Some(" conn-1 ".to_owned()),
            },
            &Ctx::new(),
        ))
        .expect("borrado por conexión");
        let remaining = store.history.lock().expect("lock").clone();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].connection(), "conn-2");

        pollster::block_on(handler.handle(ClearHistory { connection: None }, &Ctx::new()))
            .expect("borrado total");
        assert!(store.history.lock().expect("lock").is_empty());
    }

    #[test]
    fn f_11_1_clear_history_is_a_command_message() {
        assert_eq!(ClearHistory::TYPE, "history.clear");
        assert_eq!(ClearHistory::KIND, MessageKind::Command);
    }
}
