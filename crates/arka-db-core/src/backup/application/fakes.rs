// SPDX-License-Identifier: GPL-3.0-or-later

//! Dobles en memoria de los puertos de copias de seguridad, solo para tests.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use crate::backup::application::{BackupHistory, BackupJobStore, BackupRunner, RestoreRunner};
use crate::backup::domain::{BackupArtifact, BackupJob, DumpFormat, DumpRequest, RestoreRequest};
use crate::connections::domain::{ConnectionId, ConnectionProfile, ConnectionSecrets};
use crate::shared::{AppResult, Clock, Ctx, DomainError, IdGenerator, Timestamp};

pub struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(1_000)
    }
}

pub struct FixedIds(pub &'static str);

impl IdGenerator for FixedIds {
    fn next_id(&self) -> String {
        self.0.to_owned()
    }
}

pub fn sample_artifact() -> BackupArtifact {
    BackupArtifact::new(
        "/tmp/shop.sqlite",
        DumpFormat::SqliteFile,
        128,
        "a".repeat(64),
        Timestamp::from_unix_millis(1_000),
    )
    .expect("artefacto")
}

#[derive(Clone)]
enum DumpReply {
    Ok(BackupArtifact),
    Err(DomainError),
}

pub struct FakeBackupRunner {
    reply: Mutex<DumpReply>,
    calls: AtomicU32,
    requests: Mutex<Vec<DumpRequest>>,
}

impl FakeBackupRunner {
    pub fn returning_ok() -> Self {
        Self {
            reply: Mutex::new(DumpReply::Ok(sample_artifact())),
            calls: AtomicU32::new(0),
            requests: Mutex::new(Vec::new()),
        }
    }

    pub fn returning_error(error: DomainError) -> Self {
        Self {
            reply: Mutex::new(DumpReply::Err(error)),
            calls: AtomicU32::new(0),
            requests: Mutex::new(Vec::new()),
        }
    }

    pub fn calls(&self) -> u32 {
        self.calls.load(Ordering::SeqCst)
    }

    pub fn requests(&self) -> Vec<DumpRequest> {
        self.requests.lock().expect("lock").clone()
    }
}

#[async_trait::async_trait]
impl BackupRunner for FakeBackupRunner {
    async fn dump(
        &self,
        _profile: &ConnectionProfile,
        _secrets: &ConnectionSecrets,
        request: &DumpRequest,
        _ctx: &Ctx,
    ) -> AppResult<BackupArtifact> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.requests.lock().expect("lock").push(request.clone());
        match &*self.reply.lock().expect("lock") {
            DumpReply::Ok(artifact) => Ok(artifact.clone()),
            DumpReply::Err(error) => Err(error.clone()),
        }
    }
}

#[derive(Clone)]
enum RestoreReply {
    Ok,
    Err(DomainError),
}

pub struct FakeRestoreRunner {
    reply: Mutex<RestoreReply>,
    calls: AtomicU32,
}

impl FakeRestoreRunner {
    pub fn returning_ok() -> Self {
        Self {
            reply: Mutex::new(RestoreReply::Ok),
            calls: AtomicU32::new(0),
        }
    }

    pub fn returning_error(error: DomainError) -> Self {
        Self {
            reply: Mutex::new(RestoreReply::Err(error)),
            calls: AtomicU32::new(0),
        }
    }

    pub fn calls(&self) -> u32 {
        self.calls.load(Ordering::SeqCst)
    }
}

#[async_trait::async_trait]
impl RestoreRunner for FakeRestoreRunner {
    async fn restore(
        &self,
        _profile: &ConnectionProfile,
        _secrets: &ConnectionSecrets,
        _request: &RestoreRequest,
        _ctx: &Ctx,
    ) -> AppResult<()> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        match &*self.reply.lock().expect("lock") {
            RestoreReply::Ok => Ok(()),
            RestoreReply::Err(error) => Err(error.clone()),
        }
    }
}

#[derive(Default)]
pub struct FakeJobs {
    jobs: Mutex<HashMap<String, BackupJob>>,
    history: Mutex<HashMap<String, Vec<BackupArtifact>>>,
}

impl BackupJobStore for FakeJobs {
    fn create(&self, job: &BackupJob) -> AppResult<()> {
        self.jobs
            .lock()
            .expect("lock")
            .insert(job.id().to_owned(), job.clone());
        Ok(())
    }

    fn update(&self, job: &BackupJob) -> AppResult<()> {
        self.jobs
            .lock()
            .expect("lock")
            .insert(job.id().to_owned(), job.clone());
        Ok(())
    }

    fn get(&self, id: &str) -> AppResult<Option<BackupJob>> {
        Ok(self.jobs.lock().expect("lock").get(id).cloned())
    }
}

impl BackupHistory for FakeJobs {
    fn list(&self, connection: &ConnectionId) -> AppResult<Vec<BackupArtifact>> {
        Ok(self
            .history
            .lock()
            .expect("lock")
            .get(connection.as_str())
            .cloned()
            .unwrap_or_default())
    }

    fn record(&self, connection: &ConnectionId, artifact: &BackupArtifact) -> AppResult<()> {
        self.history
            .lock()
            .expect("lock")
            .entry(connection.as_str().to_owned())
            .or_default()
            .push(artifact.clone());
        Ok(())
    }
}
