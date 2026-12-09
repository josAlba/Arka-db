// SPDX-License-Identifier: GPL-3.0-or-later

use crate::backup::domain::BackupArtifact;
use crate::connections::domain::ConnectionId;
use crate::shared::{AppResult, DomainError, Timestamp};

/// Tipo de trabajo de copia.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JobKind {
    Dump,
    Restore,
}

impl JobKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dump => "dump",
            Self::Restore => "restore",
        }
    }
}

/// Estado de un trabajo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JobState {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl JobState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

/// Trabajo de copia o restauración.
///
/// La máquina de estados vive aquí: solo se pasa de `Queued` a `Running` y de `Running` a un
/// estado terminal. Un trabajo terminado no se reabre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupJob {
    id: String,
    connection: ConnectionId,
    kind: JobKind,
    state: JobState,
    started_at: Option<Timestamp>,
    duration_ms: Option<u64>,
    artifact: Option<BackupArtifact>,
    error: Option<String>,
}

impl BackupJob {
    pub fn new(id: impl Into<String>, connection: ConnectionId, kind: JobKind) -> AppResult<Self> {
        let id = id.into();
        if id.trim().is_empty() || id.contains('\0') || id.chars().any(char::is_control) {
            return Err(DomainError::new(
                "backup.invalid-job",
                "El identificador del trabajo no es válido",
            ));
        }

        Ok(Self {
            id,
            connection,
            kind,
            state: JobState::Queued,
            started_at: None,
            duration_ms: None,
            artifact: None,
            error: None,
        })
    }

    pub fn running(mut self, now: Timestamp) -> AppResult<Self> {
        self.expect_state(JobState::Queued)?;
        self.state = JobState::Running;
        self.started_at = Some(now);
        Ok(self)
    }

    /// Finaliza un dump con su artefacto.
    pub fn completed(mut self, artifact: BackupArtifact, duration_ms: u64) -> AppResult<Self> {
        self.expect_state(JobState::Running)?;
        self.state = JobState::Done;
        self.duration_ms = Some(duration_ms);
        self.artifact = Some(artifact);
        self.error = None;
        Ok(self)
    }

    /// Finaliza una restauración, que no produce artefacto.
    pub fn succeeded(mut self, duration_ms: u64) -> AppResult<Self> {
        self.expect_state(JobState::Running)?;
        self.state = JobState::Done;
        self.duration_ms = Some(duration_ms);
        self.artifact = None;
        self.error = None;
        Ok(self)
    }

    pub fn failed(mut self, error: impl Into<String>, duration_ms: u64) -> AppResult<Self> {
        self.expect_state(JobState::Running)?;
        let error = error.into();
        if error.trim().is_empty() {
            return Err(DomainError::new(
                "backup.invalid-job",
                "Un trabajo fallido necesita un motivo",
            ));
        }
        self.state = JobState::Failed;
        self.duration_ms = Some(duration_ms);
        self.artifact = None;
        self.error = Some(error);
        Ok(self)
    }

    pub fn cancelled(mut self, duration_ms: u64) -> AppResult<Self> {
        self.expect_state(JobState::Running)?;
        self.state = JobState::Cancelled;
        self.duration_ms = Some(duration_ms);
        self.artifact = None;
        self.error = Some("La operación se canceló".to_owned());
        Ok(self)
    }

    fn expect_state(&self, expected: JobState) -> AppResult<()> {
        if self.state == expected {
            return Ok(());
        }
        Err(DomainError::new(
            "backup.invalid-transition",
            "El trabajo no puede cambiar de estado en ese orden",
        )
        .with_detail("from", self.state.as_str())
        .with_detail("expected", expected.as_str()))
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn connection(&self) -> &ConnectionId {
        &self.connection
    }

    pub fn kind(&self) -> JobKind {
        self.kind
    }

    pub fn state(&self) -> JobState {
        self.state
    }

    pub fn started_at(&self) -> Option<Timestamp> {
        self.started_at
    }

    pub fn duration_ms(&self) -> Option<u64> {
        self.duration_ms
    }

    pub fn artifact(&self) -> Option<&BackupArtifact> {
        self.artifact.as_ref()
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::domain::DumpFormat;

    fn id() -> ConnectionId {
        ConnectionId::new("conn-1").expect("id")
    }

    fn artifact() -> BackupArtifact {
        BackupArtifact::new(
            "/tmp/shop.sql",
            DumpFormat::Sql,
            1,
            "a".repeat(64),
            Timestamp::from_unix_millis(1),
        )
        .expect("artefacto")
    }

    #[test]
    fn f_18_1_job_goes_from_queued_to_running_to_done() {
        let job = BackupJob::new("job-1", id(), JobKind::Dump)
            .expect("job")
            .running(Timestamp::from_unix_millis(10))
            .expect("running")
            .completed(artifact(), 20)
            .expect("done");

        assert_eq!(job.state(), JobState::Done);
        assert_eq!(job.kind(), JobKind::Dump);
        assert_eq!(job.started_at().map(Timestamp::as_unix_millis), Some(10));
        assert_eq!(job.duration_ms(), Some(20));
        assert_eq!(
            job.artifact().map(BackupArtifact::path),
            Some("/tmp/shop.sql")
        );
        assert!(job.artifact().is_some());
        assert!(job.error().is_none());
    }

    #[test]
    fn f_18_1_job_can_fail_or_be_cancelled_only_while_running() {
        let running = BackupJob::new("job-1", id(), JobKind::Restore)
            .expect("job")
            .running(Timestamp::from_unix_millis(10))
            .expect("running");
        let failed = running.clone().failed("no hay binario", 5).expect("failed");
        assert_eq!(failed.state(), JobState::Failed);
        assert_eq!(failed.error(), Some("no hay binario"));

        let cancelled = running.cancelled(5).expect("cancelled");
        assert_eq!(cancelled.state(), JobState::Cancelled);

        let queued = BackupJob::new("job-2", id(), JobKind::Dump).expect("job");
        assert_eq!(
            queued.failed("x", 1).unwrap_err().code(),
            "backup.invalid-transition"
        );
    }

    #[test]
    fn f_18_1_job_rejects_invalid_ids() {
        assert_eq!(
            BackupJob::new("  ", id(), JobKind::Dump)
                .unwrap_err()
                .code(),
            "backup.invalid-job"
        );
    }
}
