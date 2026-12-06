// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use arka_db_contract::connection::{ConnectionSummaryDto, ListConnections};

use crate::connections::application::{summary_to_dto, ConnectionRepository};
use crate::shared::{AppResult, Ctx, Handler};

pub struct ListConnectionsHandler {
    repository: Arc<dyn ConnectionRepository>,
}

impl ListConnectionsHandler {
    pub fn new(repository: Arc<dyn ConnectionRepository>) -> Self {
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
