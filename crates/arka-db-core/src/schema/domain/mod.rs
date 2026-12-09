// SPDX-License-Identifier: GPL-3.0-or-later

//! Dominio del contexto `schema`: grafo ER, layout, DDL, diff y migraciones.
//!
//! Todo es Rust puro: el generador de DDL y el diff no abren conexiones ni ejecutan SQL. El
//! riesgo y los pasos manuales se calculan aquí; la UI no los decide.

mod ddl;
mod diff;
mod graph;
mod layout;
mod plan;

pub use ddl::{DdlGenerator, SqlDialect};
pub use diff::{ChangeDetail, ChangeKind, ObjectChange, RiskLevel, SchemaDiff};
pub use graph::{Cardinality, GraphEdge, GraphNode, SchemaGraph};
pub use layout::{GraphLayout, NodeBox};
pub use plan::{MigrationPlan, MigrationStep};

#[cfg(test)]
pub(crate) use graph::shop_database;
