// SPDX-License-Identifier: GPL-3.0-or-later

//! DTOs y mensajes del grafo ER del contexto `schema`.
//!
//! El layout es determinista y lo calcula el núcleo; la UI solo pinta las posiciones recibidas.
//! El foco visual (seleccionada, relacionadas, resto) se deriva de `edges` en la UI.

use serde::{Deserialize, Serialize};

use crate::catalog::TableDto;
use crate::{Message, MessageKind, QueryMessage};

/// Cardinalidad de una arista del grafo ER.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CardinalityDto {
    OneToOne,
    OneToMany,
    ManyToMany,
}

impl CardinalityDto {
    /// Etiqueta estable para la UI (`1:1`, `1:N`, `N:M`).
    pub fn label(self) -> &'static str {
        match self {
            Self::OneToOne => "1:1",
            Self::OneToMany => "1:N",
            Self::ManyToMany => "N:M",
        }
    }
}

/// Nodo del grafo: una tabla o vista con su posición ya calculada.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphNodeDto {
    pub schema: String,
    pub table: TableDto,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Arista del padre (`from`, referenciado) al hijo (`to`, con la clave foránea).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphEdgeDto {
    pub from: usize,
    pub to: usize,
    pub cardinality: CardinalityDto,
    pub label: String,
}

/// Grafo ER de una base de datos, con posiciones deterministas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaGraphDto {
    pub connection: String,
    pub database: String,
    pub nodes: Vec<GraphNodeDto>,
    pub edges: Vec<GraphEdgeDto>,
    pub width: f64,
    pub height: f64,
}

/// Construye el grafo ER de una base de datos de una conexión.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadSchemaGraph {
    pub connection: String,
    pub database: String,
}

impl Message for ReadSchemaGraph {
    const TYPE: &'static str = "schema.graph";
    const KIND: MessageKind = MessageKind::Query;
    type Output = SchemaGraphDto;
}

impl QueryMessage for ReadSchemaGraph {}
