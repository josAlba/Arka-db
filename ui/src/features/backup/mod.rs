// SPDX-License-Identifier: GPL-3.0-or-later

//! Copias de seguridad y restauración (F-18): diálogo por conexión.

pub mod model;
mod view;

pub use model::supports_backup;
pub use view::{BackupDialog, BackupJobs};
