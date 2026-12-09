// SPDX-License-Identifier: GPL-3.0-or-later

//! Contexto `schema`: grafo ER, cardinalidades y layout derivados del catálogo.

pub mod application;
pub mod domain;

pub use domain::{Cardinality, GraphEdge, GraphLayout, GraphNode, NodeBox, SchemaGraph};
