// SPDX-License-Identifier: GPL-3.0-or-later

//! Adaptador SQLite.

mod catalog;
mod data;
mod errors;
mod health;
mod query;

pub use catalog::SqliteCatalogReader;
pub use data::SqliteData;
pub use health::SqliteHealth;
pub use query::SqliteQueryExecutor;
