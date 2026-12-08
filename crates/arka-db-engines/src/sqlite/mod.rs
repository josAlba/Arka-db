// SPDX-License-Identifier: GPL-3.0-or-later

//! Adaptador SQLite.

mod catalog;
mod query;

pub use catalog::SqliteCatalogReader;
pub use query::SqliteQueryExecutor;
