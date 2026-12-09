// SPDX-License-Identifier: GPL-3.0-or-later

//! Guardar una consulta (F-11.2).

use std::sync::Arc;

use arka_db_contract::history::SaveQuery;
use arka_db_contract::MutationId;

use crate::history::application::SavedQueryWriter;
use crate::history::domain::{SavedQuery, SavedQueryId};
use crate::shared::{AppResult, Clock, Ctx, Handler, IdGenerator};

pub struct SaveQueryHandler {
    writer: Arc<dyn SavedQueryWriter>,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn IdGenerator>,
}

impl SaveQueryHandler {
    pub fn new(
        writer: Arc<dyn SavedQueryWriter>,
        clock: Arc<dyn Clock>,
        ids: Arc<dyn IdGenerator>,
    ) -> Self {
        Self { writer, clock, ids }
    }
}

#[async_trait::async_trait]
impl Handler<SaveQuery> for SaveQueryHandler {
    async fn handle(&self, message: SaveQuery, _ctx: &Ctx) -> AppResult<MutationId> {
        let now = self.clock.now();
        let id = SavedQueryId::new(self.ids.next_id())?;
        let query = SavedQuery::new(
            id,
            message.name,
            message.folder,
            message.connection,
            message.sql,
            message.tags,
            now,
            now,
        )?;
        self.writer.save(&query)?;
        Ok(MutationId::new(query.id().to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_contract::{Message, MessageKind};

    use crate::history::application::fakes::FakeHistoryStore;
    use crate::shared::Timestamp;

    struct FixedClock(i64);

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_unix_millis(self.0)
        }
    }

    struct FixedIds(&'static str);

    impl IdGenerator for FixedIds {
        fn next_id(&self) -> String {
            self.0.to_owned()
        }
    }

    fn handler(store: Arc<FakeHistoryStore>) -> SaveQueryHandler {
        SaveQueryHandler::new(
            store,
            Arc::new(FixedClock(1_700)),
            Arc::new(FixedIds("q-1")),
        )
    }

    fn message(name: &str, tags: Vec<&str>) -> SaveQuery {
        SaveQuery {
            name: name.to_owned(),
            folder: Some("Ventas".to_owned()),
            connection: Some("conn-1".to_owned()),
            sql: " SELECT * FROM customers ".to_owned(),
            tags: tags.into_iter().map(str::to_owned).collect(),
        }
    }

    #[test]
    fn f_11_2_save_query_builds_validates_and_persists_the_aggregate() {
        let store = Arc::new(FakeHistoryStore::default());
        let handler = handler(store.clone());

        let id = pollster::block_on(handler.handle(message("Clientes", vec!["crm"]), &Ctx::new()))
            .expect("consulta guardada");

        assert_eq!(id.as_str(), "q-1");
        let saved = store.saved.lock().expect("lock");
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].id(), "q-1");
        assert_eq!(saved[0].name(), "Clientes");
        assert_eq!(saved[0].folder(), Some("Ventas"));
        assert_eq!(saved[0].connection(), Some("conn-1"));
        assert_eq!(saved[0].sql(), "SELECT * FROM customers");
        assert_eq!(saved[0].tags(), ["crm"]);
        assert_eq!(saved[0].created_at().as_unix_millis(), 1_700);
        assert_eq!(saved[0].updated_at().as_unix_millis(), 1_700);
    }

    #[test]
    fn f_11_2_save_query_rejects_invalid_messages_without_persisting() {
        let store = Arc::new(FakeHistoryStore::default());
        let handler = handler(store.clone());

        let error = pollster::block_on(handler.handle(message("  ", Vec::new()), &Ctx::new()))
            .expect_err("nombre vacío");
        assert_eq!(error.code(), "history.invalid-saved-query");

        let error = pollster::block_on(
            handler.handle(message("Clientes", vec!["crm", "crm"]), &Ctx::new()),
        )
        .expect_err("etiquetas duplicadas");
        assert_eq!(error.code(), "history.invalid-saved-query");

        assert!(store.saved.lock().expect("lock").is_empty());
    }

    #[test]
    fn f_11_2_save_query_is_a_command_message() {
        assert_eq!(SaveQuery::TYPE, "saved.save");
        assert_eq!(SaveQuery::KIND, MessageKind::Command);
    }
}
