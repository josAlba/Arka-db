// SPDX-License-Identifier: GPL-3.0-or-later

//! Historial de trabajos de copia y artefactos en memoria.
//!
//! El backend actual no persiste el historial: los trabajos viven mientras dure el proceso y los
//! archivos de dump permanecen en disco. Persistirlo en SQLite queda para una oleada posterior;
//! se documenta aquí para no prometer continuidad tras reiniciar.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use arka_db_core::backup::application::{BackupHistory, BackupJobStore};
use arka_db_core::backup::domain::{BackupArtifact, BackupJob};
use arka_db_core::connections::domain::ConnectionId;
use arka_db_core::shared::{AppResult, DomainError};

#[derive(Default)]
pub struct InMemoryBackupStore {
    jobs: Mutex<HashMap<String, BackupJob>>,
    history: Mutex<HashMap<String, Vec<BackupArtifact>>>,
}

impl InMemoryBackupStore {
    fn jobs(&self) -> AppResult<MutexGuard<'_, HashMap<String, BackupJob>>> {
        self.jobs.lock().map_err(|_| storage())
    }

    fn history(&self) -> AppResult<MutexGuard<'_, HashMap<String, Vec<BackupArtifact>>>> {
        self.history.lock().map_err(|_| storage())
    }
}

impl BackupJobStore for InMemoryBackupStore {
    fn create(&self, job: &BackupJob) -> AppResult<()> {
        self.jobs()?.insert(job.id().to_owned(), job.clone());
        Ok(())
    }

    fn update(&self, job: &BackupJob) -> AppResult<()> {
        self.jobs()?.insert(job.id().to_owned(), job.clone());
        Ok(())
    }

    fn get(&self, id: &str) -> AppResult<Option<BackupJob>> {
        Ok(self.jobs()?.get(id).cloned())
    }
}

impl BackupHistory for InMemoryBackupStore {
    fn list(&self, connection: &ConnectionId) -> AppResult<Vec<BackupArtifact>> {
        Ok(self
            .history()?
            .get(connection.as_str())
            .cloned()
            .unwrap_or_default())
    }

    fn record(&self, connection: &ConnectionId, artifact: &BackupArtifact) -> AppResult<()> {
        self.history()?
            .entry(connection.as_str().to_owned())
            .or_default()
            .push(artifact.clone());
        Ok(())
    }
}

fn storage() -> DomainError {
    DomainError::new(
        "backup.storage-poisoned",
        "El historial de copias de seguridad no está disponible",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_core::backup::domain::{DumpFormat, JobKind};
    use arka_db_core::shared::Timestamp;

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
    fn f_18_1_in_memory_store_keeps_jobs_and_artifacts_by_connection() {
        let store = InMemoryBackupStore::default();
        let connection = ConnectionId::new("conn-1").expect("id");
        let job = BackupJob::new("job-1", connection.clone(), JobKind::Dump).expect("job");
        store.create(&job).expect("crear");
        assert_eq!(store.get("job-1").expect("get").expect("existe"), job);

        store
            .update(
                &job.clone()
                    .running(Timestamp::from_unix_millis(2))
                    .expect("running"),
            )
            .expect("actualizar");
        store.record(&connection, &artifact()).expect("historial");

        assert_eq!(store.list(&connection).expect("listar").len(), 1);
        assert!(store
            .list(&ConnectionId::new("conn-2").expect("id"))
            .expect("listar")
            .is_empty());
        assert!(store.get("missing").expect("get").is_none());
    }
}
