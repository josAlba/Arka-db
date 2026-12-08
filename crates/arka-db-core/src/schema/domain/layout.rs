// SPDX-License-Identifier: GPL-3.0-or-later

//! Layout determinista del grafo ER.
//!
//! Política: los padres (referenciados) quedan a la izquierda, las tablas aisladas van en una
//! rejilla debajo y dos nodos nunca se solapan. Los ciclos se acotan con un número máximo de
//! pasadas. El mismo grafo produce siempre las mismas coordenadas.
//!
//! Los tamaños replican los del ERD de la UI (`220x?`, cabecera fija, filas visibles acotadas).

use super::{Cardinality, SchemaGraph};

pub const NODE_WIDTH: f64 = 220.0;
pub const HEADER_HEIGHT: f64 = 34.0;
pub const ROW_HEIGHT: f64 = 20.0;
pub const VISIBLE_COLUMNS: usize = 7;

const GAP_X: f64 = 110.0;
const GAP_Y: f64 = 34.0;
const MAX_ROWS: usize = 6;
const MAX_LAYER_PASSES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodeBox {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl NodeBox {
    pub fn x(&self) -> f64 {
        self.x
    }

    pub fn y(&self) -> f64 {
        self.y
    }

    pub fn width(&self) -> f64 {
        self.width
    }

    pub fn height(&self) -> f64 {
        self.height
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GraphLayout {
    nodes: Vec<NodeBox>,
    width: f64,
    height: f64,
}

impl GraphLayout {
    /// Calcula una posición por nodo y el tamaño total del lienzo.
    pub fn compute(graph: &SchemaGraph) -> Self {
        let count = graph.nodes().len();
        let edges: Vec<(usize, usize)> = graph
            .edges()
            .iter()
            .filter(|edge| {
                edge.cardinality() != Cardinality::ManyToMany && edge.from() != edge.to()
            })
            .map(|edge| (edge.from(), edge.to()))
            .collect();

        let group = connected_components(count, &edges);
        let layer = layers(count, &edges);

        let mut nodes = vec![
            NodeBox {
                x: 0.0,
                y: 0.0,
                width: NODE_WIDTH,
                height: 0.0,
            };
            count
        ];
        for (index, node) in nodes.iter_mut().enumerate() {
            node.height = node_height(graph.nodes()[index].table().columns().len());
        }

        let linked: Vec<bool> = (0..count)
            .map(|index| edges.iter().any(|&(from, to)| from == index || to == index))
            .collect();
        let (mut top, mut width) = (0.0_f64, 0.0_f64);

        let mut roots: Vec<usize> = (0..count)
            .filter(|&index| linked[index] && group[index] == index)
            .collect();
        roots.sort_by_key(|&root| std::cmp::Reverse(group.iter().filter(|&&g| g == root).count()));

        for root in roots {
            let members: Vec<usize> = (0..count).filter(|&index| group[index] == root).collect();
            let deepest = members.iter().map(|&index| layer[index]).max().unwrap_or(0);
            let (mut x, mut bottom) = (0.0_f64, top);

            for depth in 0..=deepest {
                let column: Vec<usize> = members
                    .iter()
                    .copied()
                    .filter(|&index| layer[index] == depth)
                    .collect();
                for chunk in column.chunks(MAX_ROWS) {
                    let mut y = top;
                    for &index in chunk {
                        nodes[index].x = x;
                        nodes[index].y = y;
                        y += nodes[index].height + GAP_Y;
                    }
                    bottom = bottom.max(y);
                    x += NODE_WIDTH + GAP_X;
                }
            }
            width = width.max(x - GAP_X);
            top = bottom + GAP_Y;
        }

        let isolated: Vec<usize> = (0..count).filter(|&index| !linked[index]).collect();
        let step = NODE_WIDTH + GAP_Y;
        let per_row = ((isolated.len() as f64 * 1.6).sqrt().ceil() as usize)
            .max((width / step) as usize)
            .max(1);
        for row in isolated.chunks(per_row) {
            let mut tallest = 0.0_f64;
            for (position, &index) in row.iter().enumerate() {
                nodes[index].x = position as f64 * step;
                nodes[index].y = top;
                tallest = tallest.max(nodes[index].height);
                width = width.max(nodes[index].x + NODE_WIDTH);
            }
            top += tallest + GAP_Y;
        }

        Self {
            nodes,
            width,
            height: (top - GAP_Y).max(0.0),
        }
    }

    pub fn nodes(&self) -> &[NodeBox] {
        &self.nodes
    }

    pub fn node(&self, index: usize) -> Option<&NodeBox> {
        self.nodes.get(index)
    }

    pub fn width(&self) -> f64 {
        self.width
    }

    pub fn height(&self) -> f64 {
        self.height
    }
}

fn node_height(columns: usize) -> f64 {
    let rows = columns.min(VISIBLE_COLUMNS) + usize::from(columns > VISIBLE_COLUMNS);
    HEADER_HEIGHT + rows as f64 * ROW_HEIGHT + 10.0
}

fn connected_components(count: usize, edges: &[(usize, usize)]) -> Vec<usize> {
    let mut group: Vec<usize> = (0..count).collect();
    let mut changed = true;
    while changed {
        changed = false;
        for &(from, to) in edges {
            let low = group[from].min(group[to]);
            if group[from] != low || group[to] != low {
                group[from] = low;
                group[to] = low;
                changed = true;
            }
        }
    }
    group
}

fn layers(count: usize, edges: &[(usize, usize)]) -> Vec<usize> {
    let mut layer = vec![0_usize; count];
    let passes = count.min(MAX_LAYER_PASSES);
    for _ in 0..passes {
        let mut moved = false;
        for &(parent, child) in edges {
            if layer[child] <= layer[parent] && layer[parent] + 1 < passes {
                layer[child] = layer[parent] + 1;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    layer
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::catalog::domain::{Column, Database, ForeignKey, Schema, Table, TableKind};
    use crate::schema::domain::graph::shop_database;
    fn column(name: &str, ordinal: u32, primary: bool) -> Column {
        Column::new(name, ordinal, "int", false, primary, None).expect("columna")
    }

    fn table(name: &str, columns: &[&str], primary: &[&str], fks: &[(&str, &str)]) -> Table {
        let columns = columns
            .iter()
            .enumerate()
            .map(|(index, column_name)| {
                column(
                    column_name,
                    u32::try_from(index + 1).expect("ordinal"),
                    primary.contains(column_name),
                )
            })
            .collect();
        let primary = primary.iter().map(|name| (*name).to_owned()).collect();
        let foreign_keys = fks
            .iter()
            .map(|(column, referenced)| {
                ForeignKey::new(
                    None,
                    vec![(*column).to_owned()],
                    *referenced,
                    vec!["id".to_owned()],
                    None,
                    None,
                )
                .expect("clave foránea")
            })
            .collect();
        Table::new(name, TableKind::Table, columns, primary, foreign_keys).expect("tabla")
    }

    fn database(tables: Vec<Table>) -> Database {
        Database::new("db", vec![Schema::new("main", tables).expect("esquema")]).expect("base")
    }

    fn assert_no_overlap(boxes: &[NodeBox]) {
        for (index, first) in boxes.iter().enumerate() {
            for second in &boxes[index + 1..] {
                let apart = first.x + first.width <= second.x
                    || second.x + second.width <= first.x
                    || first.y + first.height <= second.y
                    || second.y + second.height <= first.y;
                assert!(apart, "{first:?} se solapa con {second:?}");
            }
        }
    }

    #[test]
    fn f_04_1_every_table_gets_its_own_space() {
        let graph = SchemaGraph::from_database(&shop_database()).expect("grafo");
        let layout = GraphLayout::compute(&graph);

        assert_eq!(layout.nodes().len(), graph.nodes().len());
        assert_no_overlap(layout.nodes());
        // customers es padre de orders: queda a su izquierda.
        let customers = graph.find("main", "customers").expect("customers");
        let orders = graph.find("main", "orders").expect("orders");
        assert!(
            layout.node(customers).expect("customers").x()
                < layout.node(orders).expect("orders").x()
        );
    }

    #[test]
    fn f_04_1_layout_is_deterministic() {
        let graph = SchemaGraph::from_database(&shop_database()).expect("grafo");

        assert_eq!(GraphLayout::compute(&graph), GraphLayout::compute(&graph));
    }

    #[test]
    fn f_04_3_cycles_and_large_isolated_schemas_stay_bounded() {
        let mut tables = vec![
            table("a", &["id", "b_id"], &["id"], &[("b_id", "b")]),
            table("b", &["id", "a_id"], &["id"], &[("a_id", "a")]),
        ];
        tables.extend((0..200).map(|index| table(&format!("t{index}"), &["id"], &["id"], &[])));
        let graph = SchemaGraph::from_database(&database(tables)).expect("grafo");
        let layout = GraphLayout::compute(&graph);

        assert_no_overlap(layout.nodes());
        assert!(layout.height() < layout.width() * 3.0);
    }
}
