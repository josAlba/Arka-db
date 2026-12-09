// SPDX-License-Identifier: GPL-3.0-or-later

//! Listar consultas guardadas (F-11.2).

use std::sync::Arc;

use arka_db_contract::history::{ListSavedQueries, SavedQueryDto};

use crate::history::application::{saved_to_dto, SavedQueryReader};
use crate::history::domain::normalize_connection;
use crate::shared::{AppResult, Ctx, Handler};

pub struct ListSavedQueriesHandler {
    reader: Arc<dyn SavedQueryReader>,
}

impl ListSavedQueriesHandler {
    pub fn new(reader: Arc<dyn SavedQueryReader>) -> Self {
        Self { reader }
    }
}

#[async_trait::async_trait]
impl Handler<ListSavedQueries> for ListSavedQueriesHandler {
    async fn handle(&self, message: ListSavedQueries, _ctx: &Ctx) -> AppResult<Vec<SavedQueryDto>> {
        let connection = normalize_connection(message.connection);
        Ok(self
            .reader
            .list(connection.as_deref())?
            .iter()
            .map(saved_to_dto)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_contract::{Message, MessageKind};

    use crate::history::application::fakes::FakeHistoryStore;
    use crate::history::domain::{SavedQuery, SavedQueryId};
    use crate::shared::Timestamp;

    fn saved(id: &str, name: &str, connection: Option<&str>) -> SavedQuery {
        SavedQuery::new(
            SavedQueryId::new(id).expect("id"),
            name,
            None,
            connection.map(str::to_owned),
            "SELECT 1",
            Vec::new(),
            Timestamp::from_unix_millis(1),
            Timestamp::from_unix_millis(2),
        )
        .expect("consulta")
    }

    #[test]
    fn f_11_2_saved_queries_list_maps_the_domain_and_filters_by_connection() {
        let store = Arc::new(FakeHistoryStore::default());
        store.saved.lock().expect("lock").extend([
            saved("q-1", "Clientes", Some("conn-1")),
            saved("q-2", "Pedidos", Some("conn-2")),
        ]);
        let handler = ListSavedQueriesHandler::new(store);

        let queries = pollster::block_on(handler.handle(
            ListSavedQueries {
                connection: Some("conn-1".to_owned()),
            },
            &Ctx::new(),
        ))
        .expect("consultas guardadas");

        assert_eq!(queries.len(), 1);
        assert_eq!(queries[0].id, "q-1");
        assert_eq!(queries[0].name, "Clientes");
        assert_eq!(queries[0].connection.as_deref(), Some("conn-1"));
        assert_eq!(queries[0].sql, "SELECT 1");
        assert_eq!(queries[0].updated_at_unix_ms, 2);
    }

    #[test]
    fn f_11_2_saved_queries_list_is_a_query_message() {
        assert_eq!(ListSavedQueries::TYPE, "saved.list");
        assert_eq!(ListSavedQueries::KIND, MessageKind::Query);
    }
}
