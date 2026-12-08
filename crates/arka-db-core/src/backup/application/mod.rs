// SPDX-License-Identifier: GPL-3.0-or-later

//! Aplicación del contexto `backup`: handlers y puertos.

mod dto;
#[cfg(test)]
pub(crate) mod fakes;
mod list;
mod ports;
mod read_job;
mod start_dump;
mod start_restore;
mod support;

pub use dto::{
    artifact_to_dto, content_from_dto, dump_request_from_dto, format_from_dto, format_to_dto,
    job_to_dto, kind_to_dto, restore_request_from_dto, scope_from_dto, state_to_dto,
};
pub use list::ListBackupsHandler;
pub use ports::{BackupHistory, BackupJobStore, BackupRunner, RestoreRunner};
pub use read_job::ReadBackupJobHandler;
pub use start_dump::StartDumpHandler;
pub use start_restore::StartRestoreHandler;
