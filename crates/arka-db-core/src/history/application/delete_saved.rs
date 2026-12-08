// SPDX-License-Identifier: GPL-3.0-or-later

//! Eliminar una consulta guardada (F-11.2).

use std::sync::Arc;

use arka_db_contract::history::DeleteSavedQuery;

use crate::history::application::SavedQueryWriter;
use crate::history::domain::SavedQueryId;
use crate::shared::{AppResult, Ctx, Handler};

pub struct DeleteSavedQueryHandler {
    writer: Arc<dyn SavedQueryWriter>,
}

impl DeleteSavedQueryHandler {
    pub fn new(writer: Arc<dyn SavedQueryWriter>) -> Self {
        Self { writer }
    }
}

#[async_trait::async_trait]
impl Handler<DeleteSavedQuery> for DeleteSavedQueryHandler {
    async fn handle(&self, message: DeleteSavedQuery, _ctx: &Ctx) -> AppResult<()> {
        let id = SavedQueryId::new(message.id)?;
        self.writer.delete(id.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_contract::{Message, MessageKind};

    use crate::history::application::fakes::FakeHistoryStore;
    use crate::history::domain::SavedQuery;
    use crate::shared::Timestamp;

    fn saved(id: &str) -> SavedQuery {
        SavedQuery::new(
            SavedQueryId::new(id).expect("id"),
            "Clientes",
            None,
            None,
            "SELECT 1",
            Vec::new(),
            Timestamp::from_unix_millis(1),
            Timestamp::from_unix_millis(1),
        )
        .expect("consulta")
    }

    #[test]
    fn f_11_2_delete_saved_query_removes_only_the_requested_id() {
        let store = Arc::new(FakeHistoryStore::default());
        store
            .saved
            .lock()
            .expect("lock")
            .extend([saved("q-1"), saved("q-2")]);
        let handler = DeleteSavedQueryHandler::new(store.clone());

        pollster::block_on(handler.handle(
            DeleteSavedQuery {
                id: " q-1 ".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect("borrado");

        let remaining = store.saved.lock().expect("lock").clone();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id(), "q-2");
    }

    #[test]
    fn f_11_2_delete_saved_query_rejects_an_empty_id() {
        let store = Arc::new(FakeHistoryStore::default());
        let handler = DeleteSavedQueryHandler::new(store);

        let error = pollster::block_on(handler.handle(
            DeleteSavedQuery {
                id: "  ".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect_err("id vacío");

        assert_eq!(error.code(), "history.invalid-saved-query-id");
    }

    #[test]
    fn f_11_2_delete_saved_query_is_a_command_message() {
        assert_eq!(DeleteSavedQuery::TYPE, "saved.delete");
        assert_eq!(DeleteSavedQuery::KIND, MessageKind::Command);
    }
}
