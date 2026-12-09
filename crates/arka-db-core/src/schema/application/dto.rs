// SPDX-License-Identifier: GPL-3.0-or-later

use arka_db_contract::schema::{CardinalityDto, GraphEdgeDto, GraphNodeDto, SchemaGraphDto};

use crate::catalog::application::table_to_dto;
use crate::schema::domain::{Cardinality, GraphLayout, SchemaGraph};

/// Mapea el grafo y su layout al contrato. No hay lógica de negocio en este módulo.
pub fn graph_to_dto(graph: &SchemaGraph, layout: &GraphLayout, connection: &str) -> SchemaGraphDto {
    let nodes = graph
        .nodes()
        .iter()
        .zip(layout.nodes())
        .map(|(node, position)| GraphNodeDto {
            schema: node.schema().to_owned(),
            table: table_to_dto(node.table()),
            x: position.x(),
            y: position.y(),
            width: position.width(),
            height: position.height(),
        })
        .collect();

    SchemaGraphDto {
        connection: connection.to_owned(),
        database: graph.database().to_owned(),
        nodes,
        edges: graph.edges().iter().map(edge_to_dto).collect(),
        width: layout.width(),
        height: layout.height(),
    }
}

fn edge_to_dto(edge: &crate::schema::domain::GraphEdge) -> GraphEdgeDto {
    GraphEdgeDto {
        from: edge.from(),
        to: edge.to(),
        cardinality: match edge.cardinality() {
            Cardinality::OneToOne => CardinalityDto::OneToOne,
            Cardinality::OneToMany => CardinalityDto::OneToMany,
            Cardinality::ManyToMany => CardinalityDto::ManyToMany,
        },
        label: edge.label().to_owned(),
    }
}
