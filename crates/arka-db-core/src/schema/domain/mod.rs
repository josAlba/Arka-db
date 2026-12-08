// SPDX-License-Identifier: GPL-3.0-or-later

//! Dominio del contexto `schema`: grafo ER y layout.
//!
//! El grafo se deriva del catálogo y no muta. La selección/foco es una proyección de la UI sobre
//! las aristas; el dominio solo publica nodos, aristas, cardinalidades y coordenadas.

mod graph;
mod layout;

pub use graph::{Cardinality, GraphEdge, GraphNode, SchemaGraph};
pub use layout::{GraphLayout, NodeBox};

#[cfg(test)]
pub(crate) use graph::shop_database;
