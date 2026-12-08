// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use arka_db_contract::connection::{ConnectionSummaryDto, ListConnections};

use crate::connections::application::{summary_to_dto, ConnectionReader};
use crate::shared::{AppResult, Ctx, Handler};

pub struct ListConnectionsHandler {
    repository: Arc<dyn ConnectionReader>,
}

impl ListConnectionsHandler {
    pub fn new(repository: Arc<dyn ConnectionReader>) -> Self {
        Self { repository }
    }
}

#[async_trait::async_trait]
impl Handler<ListConnections> for ListConnectionsHandler {
    async fn handle(
        &self,
        _message: ListConnections,
        _ctx: &Ctx,
    ) -> AppResult<Vec<ConnectionSummaryDto>> {
        let profiles = self.repository.list()?;
        Ok(profiles.iter().map(summary_to_dto).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::connections::application::fakes::FakeRepository;
    use crate::connections::application::ConnectionWriter;
    use crate::connections::domain::{
        ConnectionId, ConnectionName, ConnectionProfile, Environment, EnvironmentLabel, SqlitePath,
    };
    use arka_db_contract::connection::EnvironmentDto;

    #[test]
    fn f_01_3_list_exposes_the_environment_label_and_read_only_state() {
        let repository = Arc::new(FakeRepository::default());
        let profile = ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            SqlitePath::new("/tmp/shop.db").expect("ruta"),
            Environment::Test,
        )
        .expect("perfil")
        .with_environment_label(Some(EnvironmentLabel::new("QA").expect("etiqueta")));
        repository.save(&profile).expect("semilla");

        let handler = ListConnectionsHandler::new(repository);
        let summaries =
            pollster::block_on(handler.handle(ListConnections, &Ctx::new())).expect("lista");

        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].environment, EnvironmentDto::Test);
        assert_eq!(summaries[0].environment_label.as_deref(), Some("QA"));
        assert!(!summaries[0].read_only);
    }
}
