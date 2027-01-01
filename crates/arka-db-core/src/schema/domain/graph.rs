// SPDX-License-Identifier: GPL-3.0-or-later

//! `SchemaGraph`: agregado de lectura del ERD.
//!
//! El grafo se deriva del catálogo normalizado (`catalog`) y es **inmutable**. El foco de
//! selección (naranja intenso / suave / gris) se deriva en la UI a partir de [`SchemaGraph::edges`]
//! y no forma parte del dominio por ahora: el dominio garantiza aristas, cardinalidad y layout.
//!
//! Reglas de resolución:
//! - Si la FK trae el esquema referenciado, se resuelve ahí; si no, primero en el mismo esquema y
//!   después en cualquier esquema de la base de datos.
//! - Una FK cuyas columnas son exactamente la PK del hijo es `1:1`; en otro caso es `1:N`.
//! - Una tabla puente (PK compuesta por exactamente dos FKs) añade una arista `N:M` entre sus dos
//!   padres. Las aristas `N:M` duplicadas entre el mismo par se descartan.

use std::collections::HashSet;

use crate::catalog::domain::{Database, ForeignKey, Table};
use crate::shared::{AppResult, DomainError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cardinality {
    OneToOne,
    OneToMany,
    ManyToMany,
}

impl Cardinality {
    pub fn label(self) -> &'static str {
        match self {
            Self::OneToOne => "1:1",
            Self::OneToMany => "1:N",
            Self::ManyToMany => "N:M",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphNode {
    schema: String,
    table: Table,
}

impl GraphNode {
    pub fn schema(&self) -> &str {
        &self.schema
    }

    pub fn table(&self) -> &Table {
        &self.table
    }
}

/// Arista del padre (`from`, referenciado) al hijo (`to`, con la FK).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphEdge {
    from: usize,
    to: usize,
    cardinality: Cardinality,
    label: String,
}

impl GraphEdge {
    pub fn from(&self) -> usize {
        self.from
    }

    pub fn to(&self) -> usize {
        self.to
    }

    pub fn cardinality(&self) -> Cardinality {
        self.cardinality
    }

    pub fn label(&self) -> &str {
        &self.label
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaGraph {
    database: String,
    nodes: Vec<GraphNode>,
    edges: Vec<GraphEdge>,
}

impl SchemaGraph {
    /// Deriva el grafo de una base de datos del catálogo.
    pub fn from_database(database: &Database) -> AppResult<Self> {
        let mut nodes = Vec::new();
        let mut identities = HashSet::new();
        for schema in database.schemas() {
            for table in schema.tables() {
                let identity = (schema.name().to_owned(), table.name().to_owned());
                if !identities.insert(identity) {
                    return Err(DomainError::new(
                        "schema.invalid-graph",
                        "El grafo no puede tener dos objetos con la misma identidad",
                    )
                    .with_detail("database", database.name())
                    .with_detail("schema", schema.name())
                    .with_detail("table", table.name()));
                }
                nodes.push(GraphNode {
                    schema: schema.name().to_owned(),
                    table: table.clone(),
                });
            }
        }

        let mut edges: Vec<GraphEdge> = Vec::new();
        let mut seen_edges = HashSet::new();
        let mut seen_many_to_many = HashSet::new();

        for (child, node) in nodes.iter().enumerate() {
            let table = node.table();
            let primary: HashSet<&str> = table.primary_key().iter().map(String::as_str).collect();
            let mut parents: Vec<(usize, HashSet<&str>)> = Vec::new();

            for foreign_key in table.foreign_keys() {
                let Some(parent) = resolve(&nodes, node.schema(), foreign_key) else {
                    continue;
                };

                let columns: HashSet<&str> =
                    foreign_key.columns().iter().map(String::as_str).collect();
                let cardinality = if !primary.is_empty() && columns == primary {
                    Cardinality::OneToOne
                } else {
                    Cardinality::OneToMany
                };
                let label = format!(
                    "{}.{} → {}.{}",
                    table.name(),
                    foreign_key.columns().join(", "),
                    foreign_key.referenced_table(),
                    foreign_key.referenced_columns().join(", ")
                );

                // Dos FKs idénticas (o el mismo catálogo leído dos veces) no duplican la arista.
                let key = (parent, child, cardinality, label.clone());
                if seen_edges.insert(key) {
                    edges.push(GraphEdge {
                        from: parent,
                        to: child,
                        cardinality,
                        label,
                    });
                }
                parents.push((parent, columns));
            }

            // Tabla puente: PK compuesta por exactamente dos claves foráneas hacia padres distintos.
            if let [(first, first_columns), (second, second_columns)] = parents.as_slice() {
                let covered: HashSet<&str> = first_columns.union(second_columns).copied().collect();
                if first != second && primary.len() >= 2 && covered == primary {
                    let pair = (*first.min(second), *first.max(second));
                    if seen_many_to_many.insert(pair) {
                        edges.push(GraphEdge {
                            from: *first,
                            to: *second,
                            cardinality: Cardinality::ManyToMany,
                            label: format!("N:M a través de {}", table.name()),
                        });
                    }
                }
            }
        }

        Ok(Self {
            database: database.name().to_owned(),
            nodes,
            edges,
        })
    }

    pub fn database(&self) -> &str {
        &self.database
    }

    pub fn nodes(&self) -> &[GraphNode] {
        &self.nodes
    }

    pub fn edges(&self) -> &[GraphEdge] {
        &self.edges
    }

    /// Índice estable de un objeto (`esquema`, `tabla`) dentro del grafo.
    pub fn find(&self, schema: &str, table: &str) -> Option<usize> {
        self.nodes
            .iter()
            .position(|node| node.schema() == schema && node.table().name() == table)
    }
}

fn resolve(nodes: &[GraphNode], schema: &str, foreign_key: &ForeignKey) -> Option<usize> {
    let table = foreign_key.referenced_table();
    let exact = |schema: &str| {
        nodes
            .iter()
            .position(|node| node.schema() == schema && node.table().name() == table)
    };
    if let Some(referenced) = foreign_key.referenced_schema() {
        return exact(referenced);
    }
    exact(schema).or_else(|| nodes.iter().position(|node| node.table().name() == table))
}

#[cfg(test)]
pub(crate) fn shop_database() -> Database {
    use crate::catalog::domain::{Column, ForeignKey, Schema, TableKind};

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

    let tables = vec![
        table("customers", &["id"], &["id"], &[]),
        table(
            "orders",
            &["id", "customer_id"],
            &["id"],
            &[("customer_id", "customers")],
        ),
        table(
            "profiles",
            &["customer_id"],
            &["customer_id"],
            &[("customer_id", "customers")],
        ),
        table("products", &["id"], &["id"], &[]),
        table(
            "order_products",
            &["order_id", "product_id"],
            &["order_id", "product_id"],
            &[("order_id", "orders"), ("product_id", "products")],
        ),
        table("audit_log", &["id"], &["id"], &[]),
    ];

    Database::new("shop", vec![Schema::new("main", tables).expect("esquema")]).expect("base")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(graph: &SchemaGraph, name: &str) -> usize {
        graph
            .nodes()
            .iter()
            .position(|node| node.table().name() == name)
            .expect("tabla")
    }

    fn cardinality(graph: &SchemaGraph, from: &str, to: &str) -> Option<Cardinality> {
        let (from, to) = (index(graph, from), index(graph, to));
        graph
            .edges()
            .iter()
            .find(|edge| edge.from() == from && edge.to() == to)
            .map(GraphEdge::cardinality)
    }

    #[test]
    fn f_04_2_edges_carry_their_cardinality() {
        let graph = SchemaGraph::from_database(&shop_database()).expect("grafo");

        assert_eq!(
            cardinality(&graph, "customers", "orders"),
            Some(Cardinality::OneToMany)
        );
        assert_eq!(
            cardinality(&graph, "customers", "profiles"),
            Some(Cardinality::OneToOne)
        );
        assert_eq!(
            cardinality(&graph, "orders", "products"),
            Some(Cardinality::ManyToMany)
        );
        assert_eq!(Cardinality::OneToOne.label(), "1:1");
        assert_eq!(Cardinality::OneToMany.label(), "1:N");
        assert_eq!(Cardinality::ManyToMany.label(), "N:M");
    }

    #[test]
    fn f_04_2_foreign_keys_resolve_in_the_same_schema_first() {
        use crate::catalog::domain::{Column, ForeignKey, Schema, TableKind};

        let column = |name: &str, primary: bool| {
            Column::new(name, 1, "int", false, primary, None).expect("columna")
        };
        let people = Table::new(
            "people",
            TableKind::Table,
            vec![column("id", true)],
            vec!["id".to_owned()],
            vec![],
        )
        .expect("tabla");
        let order = Table::new(
            "orders",
            TableKind::Table,
            vec![column("id", true), column("person_id", false)],
            vec!["id".to_owned()],
            vec![ForeignKey::new(
                None,
                vec!["person_id".to_owned()],
                "people",
                vec!["id".to_owned()],
                None,
                None,
            )
            .expect("fk")],
        )
        .expect("tabla");
        let other_people = Table::new(
            "people",
            TableKind::Table,
            vec![column("id", true)],
            vec!["id".to_owned()],
            vec![],
        )
        .expect("tabla");
        let database = Database::new(
            "db",
            vec![
                Schema::new("sales", vec![order, people]).expect("esquema"),
                Schema::new("other", vec![other_people]).expect("esquema"),
            ],
        )
        .expect("base");

        let graph = SchemaGraph::from_database(&database).expect("grafo");
        let child = graph.find("sales", "orders").expect("orders");
        let same_schema = graph.find("sales", "people").expect("people");
        let other_schema = graph.find("other", "people").expect("people");

        let edge = graph
            .edges()
            .iter()
            .find(|edge| edge.to() == child)
            .expect("arista");
        assert_eq!(edge.from(), same_schema);
        assert_ne!(edge.from(), other_schema);
    }

    #[test]
    fn f_04_2_many_to_many_bridges_are_not_duplicated() {
        use crate::catalog::domain::{Column, ForeignKey, Schema, TableKind};

        let column = |name: &str, primary: bool| {
            Column::new(name, 1, "int", false, primary, None).expect("columna")
        };
        let table = |name: &str, columns: Vec<Column>, primary: Vec<&str>, fks: Vec<ForeignKey>| {
            Table::new(
                name,
                TableKind::Table,
                columns,
                primary.into_iter().map(str::to_owned).collect(),
                fks,
            )
            .expect("tabla")
        };
        let fk = |column: &str, referenced: &str| {
            ForeignKey::new(
                None,
                vec![column.to_owned()],
                referenced,
                vec!["id".to_owned()],
                None,
                None,
            )
            .expect("fk")
        };
        let join = |name: &str| {
            table(
                name,
                vec![column("a_id", false), column("b_id", false)],
                vec!["a_id", "b_id"],
                vec![fk("a_id", "a"), fk("b_id", "b")],
            )
        };
        let database = Database::new(
            "db",
            vec![Schema::new(
                "main",
                vec![
                    table("a", vec![column("id", true)], vec!["id"], vec![]),
                    table("b", vec![column("id", true)], vec!["id"], vec![]),
                    join("ab"),
                    join("ab_again"),
                ],
            )
            .expect("esquema")],
        )
        .expect("base");

        let graph = SchemaGraph::from_database(&database).expect("grafo");
        let many_to_many = graph
            .edges()
            .iter()
            .filter(|edge| edge.cardinality() == Cardinality::ManyToMany)
            .count();

        assert_eq!(
            many_to_many, 1,
            "dos puentes entre el mismo par son una sola N:M"
        );
    }

    #[test]
    fn f_04_2_focus_data_is_derived_from_edges_in_the_ui() {
        // Decisión documentada en el módulo: el dominio no pinta foco. La UI lo deriva de las
        // aristas; el grafo expone el vecindario a un salto.
        let graph = SchemaGraph::from_database(&shop_database()).expect("grafo");
        let customers = index(&graph, "customers");
        let related: Vec<usize> = graph
            .edges()
            .iter()
            .filter_map(|edge| {
                if edge.from() == customers {
                    Some(edge.to())
                } else if edge.to() == customers {
                    Some(edge.from())
                } else {
                    None
                }
            })
            .collect();

        assert!(related.contains(&index(&graph, "orders")));
        assert!(related.contains(&index(&graph, "profiles")));
    }
}
