// SPDX-License-Identifier: GPL-3.0-or-later

//! Disposición determinista del grafo ER: padres a la izquierda, aisladas debajo.

use crate::features::schema::relations::{Cardinality, SchemaModel};

pub const NODE_WIDTH: f64 = 220.0;
pub const HEADER_HEIGHT: f64 = 34.0;
pub const ROW_HEIGHT: f64 = 20.0;
pub const VISIBLE_COLUMNS: usize = 7;
const GAP_X: f64 = 110.0;
const GAP_Y: f64 = 34.0;
const MAX_ROWS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodeBox {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layout {
    pub nodes: Vec<NodeBox>,
    pub width: f64,
    pub height: f64,
}

fn node_height(columns: usize) -> f64 {
    let rows = columns.min(VISIBLE_COLUMNS) + usize::from(columns > VISIBLE_COLUMNS);
    HEADER_HEIGHT + rows as f64 * ROW_HEIGHT + 10.0
}

/// Cada grupo de tablas relacionadas se ordena en capas; las aisladas van en rejilla debajo.
pub fn layout(model: &SchemaModel) -> Layout {
    let count = model.tables.len();
    let edges: Vec<(usize, usize)> = model
        .edges
        .iter()
        .filter(|edge| edge.cardinality != Cardinality::ManyToMany && edge.from != edge.to)
        .map(|edge| (edge.from, edge.to))
        .collect();

    // Componentes conexas.
    let mut group: Vec<usize> = (0..count).collect();
    let mut changed = true;
    while changed {
        changed = false;
        for &(a, b) in &edges {
            let low = group[a].min(group[b]);
            if group[a] != low || group[b] != low {
                group[a] = low;
                group[b] = low;
                changed = true;
            }
        }
    }

    // Capa = camino más largo desde un padre; el límite de pasadas corta los ciclos.
    let mut layer = vec![0_usize; count];
    for _ in 0..count.min(32) {
        let mut moved = false;
        for &(parent, child) in &edges {
            if layer[child] <= layer[parent] && layer[parent] + 1 < count.min(32) {
                layer[child] = layer[parent] + 1;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }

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
        node.height = node_height(model.tables[index].table.columns.len());
    }

    let linked: Vec<bool> = (0..count)
        .map(|index| edges.iter().any(|&(a, b)| a == index || b == index))
        .collect();
    let (mut top, mut width) = (0.0_f64, 0.0_f64);

    let mut roots: Vec<usize> = (0..count).filter(|&i| linked[i] && group[i] == i).collect();
    roots.sort_by_key(|&root| std::cmp::Reverse(group.iter().filter(|&&g| g == root).count()));

    for root in roots {
        let members: Vec<usize> = (0..count).filter(|&i| group[i] == root).collect();
        let deepest = members.iter().map(|&i| layer[i]).max().unwrap_or(0);
        let (mut x, mut bottom) = (0.0_f64, top);

        for depth in 0..=deepest {
            let column: Vec<usize> = members
                .iter()
                .copied()
                .filter(|&i| layer[i] == depth)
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

    let isolated: Vec<usize> = (0..count).filter(|&i| !linked[i]).collect();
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

    Layout {
        nodes,
        width,
        height: (top - GAP_Y).max(0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::fixtures::{shop, table};
    use crate::features::schema::relations::SchemaModel;
    use arka_db_contract::catalog::{DatabaseDto, SchemaDto, TableDto};

    fn database(tables: Vec<TableDto>) -> DatabaseDto {
        DatabaseDto {
            name: "db".to_owned(),
            schemas: vec![SchemaDto {
                name: "main".to_owned(),
                tables,
            }],
        }
    }

    fn assert_no_overlap(boxes: &[NodeBox]) {
        for (i, a) in boxes.iter().enumerate() {
            for b in &boxes[i + 1..] {
                let apart = a.x + a.width <= b.x
                    || b.x + b.width <= a.x
                    || a.y + a.height <= b.y
                    || b.y + b.height <= a.y;
                assert!(apart, "{a:?} se solapa con {b:?}");
            }
        }
    }

    #[test]
    fn f_04_1_every_table_gets_its_own_space() {
        let model = SchemaModel::new(&shop());
        let layout = layout(&model);

        assert_eq!(layout.nodes.len(), model.tables.len());
        assert_no_overlap(&layout.nodes);
        // customers (0) es padre de orders (1).
        assert!(layout.nodes[0].x < layout.nodes[1].x);
    }

    #[test]
    fn f_04_1_cycles_and_large_isolated_schemas_stay_bounded() {
        let mut tables = vec![
            table("a", &["id", "b_id"], &["id"], &[("b_id", "b")]),
            table("b", &["id", "a_id"], &["id"], &[("a_id", "a")]),
        ];
        tables.extend((0..200).map(|i| table(&format!("t{i}"), &["id"], &["id"], &[])));
        let layout = layout(&SchemaModel::new(&database(tables)));

        assert_no_overlap(&layout.nodes);
        assert!(layout.height < layout.width * 3.0);
    }
}
