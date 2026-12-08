// SPDX-License-Identifier: GPL-3.0-or-later

//! Dominio de copias de seguridad. Rust puro: sin E/S, procesos ni reloj del sistema.

mod artifact;
mod format;
mod job;
mod path;
mod request;
mod restore_plan;

pub use artifact::BackupArtifact;
pub use format::{DumpContent, DumpFormat, DumpScope};
pub use job::{BackupJob, JobKind, JobState};
pub use request::{DumpRequest, RestoreRequest};
pub use restore_plan::RestorePlan;
