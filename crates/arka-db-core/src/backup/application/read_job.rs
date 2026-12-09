// SPDX-License-Identifier: GPL-3.0-or-later

//! `backup.job.read`: estado de un trabajo (F-18.1, F-18.2).

use std::sync::Arc;

use arka_db_contract::backup::{BackupJobDto, ReadBackupJob};

use crate::backup::application::dto::job_to_dto;
use crate::backup::application::BackupJobStore;
use crate::shared::{AppResult, Ctx, DomainError, Handler};

pub struct ReadBackupJobHandler {
    jobs: Arc<dyn BackupJobStore>,
}

impl ReadBackupJobHandler {
    pub fn new(jobs: Arc<dyn BackupJobStore>) -> Self {
        Self { jobs }
    }
}

#[async_trait::async_trait]
impl Handler<ReadBackupJob> for ReadBackupJobHandler {
    async fn handle(&self, message: ReadBackupJob, _ctx: &Ctx) -> AppResult<BackupJobDto> {
        let id = message.id.trim();
        if id.is_empty() {
            return Err(DomainError::new(
                "backup.invalid-job",
                "El identificador del trabajo no es válido",
            ));
        }

        self.jobs
            .get(id)?
            .map(|job| job_to_dto(&job))
            .ok_or_else(|| {
                DomainError::new("backup.job-not-found", "El trabajo no existe")
                    .with_detail("job", id)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_contract::backup::JobStateDto;

    use crate::backup::application::fakes::FakeJobs;
    use crate::backup::domain::{BackupJob, JobKind};
    use crate::connections::domain::ConnectionId;

    #[test]
    fn f_18_1_read_returns_the_job_state() {
        let jobs = Arc::new(FakeJobs::default());
        jobs.create(
            &BackupJob::new(
                "job-1",
                ConnectionId::new("conn-1").expect("id"),
                JobKind::Dump,
            )
            .expect("job"),
        )
        .expect("crear");
        let handler = ReadBackupJobHandler::new(jobs);

        let dto = pollster::block_on(handler.handle(
            ReadBackupJob {
                id: "job-1".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect("leer");

        assert_eq!(dto.id, "job-1");
        assert_eq!(dto.state, JobStateDto::Queued);
    }

    #[test]
    fn f_18_1_read_rejects_an_unknown_job() {
        let handler = ReadBackupJobHandler::new(Arc::new(FakeJobs::default()));

        let error = pollster::block_on(handler.handle(
            ReadBackupJob {
                id: "job-404".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect_err("no existe");

        assert_eq!(error.code(), "backup.job-not-found");
    }
}
