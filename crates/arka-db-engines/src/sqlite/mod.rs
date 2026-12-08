// SPDX-License-Identifier: GPL-3.0-or-later

//! Adaptador SQLite.

mod catalog;
mod health;
mod query;

pub use catalog::SqliteCatalogReader;
pub use health::SqliteHealth;
pub use query::SqliteQueryExecutor;
