// SPDX-License-Identifier: GPL-3.0-or-later

//! Adaptadores de dump y restauración (ADR-0012).
//!
//! PostgreSQL y MySQL/MariaDB usan los clientes oficiales del sistema con argumentos en array;
//! SQLite usa `rusqlite`. Las credenciales viajan siempre por archivo temporal `0600`.

mod mysql;
mod postgres;
mod process;
mod secret;
mod settings;
mod sqlite;
mod tool;

pub use mysql::MySqlBackup;
pub use postgres::PostgresBackup;
pub use settings::BackupSettings;
pub use sqlite::SqliteBackup;
