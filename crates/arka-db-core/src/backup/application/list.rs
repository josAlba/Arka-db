// SPDX-License-Identifier: GPL-3.0-or-later

//! `backup.list`: artefactos guardados de una conexión (F-18.1).

use std::sync::Arc;

use arka_db_contract::backup::{BackupArtifactDto, ListBackups};

use crate::backup::application::dto::artifact_to_dto;
use crate::backup::application::BackupHistory;
use crate::connections::domain::ConnectionId;
use crate::shared::{AppResult, Ctx, Handler};

pub struct ListBackupsHandler {
    history: Arc<dyn BackupHistory>,
}

impl ListBackupsHandler {
    pub fn new(history: Arc<dyn BackupHistory>) -> Self {
        Self { history }
    }
}

#[async_trait::async_trait]
impl Handler<ListBackups> for ListBackupsHandler {
    async fn handle(&self, message: ListBackups, _ctx: &Ctx) -> AppResult<Vec<BackupArtifactDto>> {
        let connection = ConnectionId::new(message.connection)?;
        Ok(self
            .history
            .list(&connection)?
            .iter()
            .map(artifact_to_dto)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::backup::application::fakes::FakeJobs;
    use crate::backup::domain::{BackupArtifact, DumpFormat};
    use crate::shared::Timestamp;

    #[test]
    fn f_18_1_list_returns_only_the_requested_connection() {
        let jobs = Arc::new(FakeJobs::default());
        let artifact = BackupArtifact::new(
            "/tmp/shop.sql",
            DumpFormat::Sql,
            1,
            "a".repeat(64),
            Timestamp::from_unix_millis(10),
        )
        .expect("artefacto");
        jobs.record(&ConnectionId::new("conn-1").expect("id"), &artifact)
            .expect("registrar");
        let handler = ListBackupsHandler::new(jobs);

        let listed = pollster::block_on(handler.handle(
            ListBackups {
                connection: "conn-1".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect("listar");
        let empty = pollster::block_on(handler.handle(
            ListBackups {
                connection: "conn-2".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect("listar");

        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].path, "/tmp/shop.sql");
        assert_eq!(listed[0].sha256, "a".repeat(64));
        assert!(empty.is_empty());
    }
}
