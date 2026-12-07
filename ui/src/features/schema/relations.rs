// SPDX-License-Identifier: GPL-3.0-or-later

//! Relaciones del grafo ER derivadas del catálogo (F-04): cardinalidad y foco de selección.

use std::collections::HashSet;

use arka_db_contract::catalog::{DatabaseDto, TableDto};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Neutral,
    Selected,
    Related,
    Unrelated,
}

impl Focus {
    pub fn class(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::Selected => "selected",
            Self::Related => "related",
            Self::Unrelated => "unrelated",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableEntry {
    pub schema: String,
    pub table: TableDto,
}

/// Arista del padre (`from`, referenciado) al hijo (`to`, con la FK).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub cardinality: Cardinality,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SchemaModel {
    pub tables: Vec<TableEntry>,
    pub edges: Vec<Edge>,
}

impl SchemaModel {
    pub fn new(database: &DatabaseDto) -> Self {
        let tables: Vec<TableEntry> = database
            .schemas
            .iter()
            .flat_map(|schema| {
                schema.tables.iter().map(|table| TableEntry {
                    schema: schema.name.clone(),
                    table: table.clone(),
                })
            })
            .collect();

        // La FK solo trae el nombre: primero el mismo esquema, luego cualquiera.
        let resolve = |schema: &str, name: &str| {
            tables
                .iter()
                .position(|entry| entry.schema == schema && entry.table.name == name)
                .or_else(|| tables.iter().position(|entry| entry.table.name == name))
        };

        let mut edges = Vec::new();
        for (child, entry) in tables.iter().enumerate() {
            let table = &entry.table;
            let primary: HashSet<&String> = table.primary_key.iter().collect();
            let mut parents = Vec::new();

            for key in &table.foreign_keys {
                let Some(parent) = resolve(&entry.schema, &key.referenced_table) else {
                    continue;
                };
                let columns: HashSet<&String> = key.columns.iter().collect();
                let cardinality = if !primary.is_empty() && columns == primary {
                    Cardinality::OneToOne
                } else {
                    Cardinality::OneToMany
                };
                edges.push(Edge {
                    from: parent,
                    to: child,
                    cardinality,
                    label: format!(
                        "{}.{} → {}.{}",
                        table.name,
                        key.columns.join(", "),
                        key.referenced_table,
                        key.referenced_columns.join(", ")
                    ),
                });
                parents.push((parent, columns));
            }

            // Tabla puente: su clave primaria son exactamente dos claves foráneas.
            if let [(first, first_columns), (second, second_columns)] = parents.as_slice() {
                let covered: HashSet<&String> =
                    first_columns.union(second_columns).copied().collect();
                if first != second && primary.len() >= 2 && covered == primary {
                    edges.push(Edge {
                        from: *first,
                        to: *second,
                        cardinality: Cardinality::ManyToMany,
                        label: format!("N:M a través de {}", table.name),
                    });
                }
            }
        }

        Self { tables, edges }
    }

    pub fn find(&self, schema: &str, table: &str) -> Option<usize> {
        self.tables
            .iter()
            .position(|entry| entry.schema == schema && entry.table.name == table)
    }

    pub fn focus(&self, selected: Option<usize>, index: usize) -> Focus {
        match selected {
            None => Focus::Neutral,
            Some(selected) if selected == index => Focus::Selected,
            Some(selected) => {
                let related = self.edges.iter().any(|edge| {
                    (edge.from == selected && edge.to == index)
                        || (edge.to == selected && edge.from == index)
                });
                if related {
                    Focus::Related
                } else {
                    Focus::Unrelated
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::fixtures::shop;

    fn index(model: &SchemaModel, name: &str) -> usize {
        model
            .tables
            .iter()
            .position(|entry| entry.table.name == name)
            .expect("tabla")
    }

    fn cardinality(model: &SchemaModel, from: &str, to: &str) -> Option<Cardinality> {
        let (from, to) = (index(model, from), index(model, to));
        model
            .edges
            .iter()
            .find(|edge| edge.from == from && edge.to == to)
            .map(|edge| edge.cardinality)
    }

    #[test]
    fn f_04_2_edges_carry_their_cardinality() {
        let model = SchemaModel::new(&shop());

        assert_eq!(
            cardinality(&model, "customers", "orders"),
            Some(Cardinality::OneToMany)
        );
        assert_eq!(
            cardinality(&model, "customers", "profiles"),
            Some(Cardinality::OneToOne)
        );
        assert_eq!(
            cardinality(&model, "orders", "products"),
            Some(Cardinality::ManyToMany)
        );
    }

    #[test]
    fn f_04_3_selection_splits_tables_into_selected_related_and_unrelated() {
        let model = SchemaModel::new(&shop());
        let selected = Some(index(&model, "customers"));

        assert_eq!(
            model.focus(selected, index(&model, "customers")),
            Focus::Selected
        );
        assert_eq!(
            model.focus(selected, index(&model, "orders")),
            Focus::Related
        );
        assert_eq!(
            model.focus(selected, index(&model, "audit_log")),
            Focus::Unrelated
        );
        assert_eq!(
            model.focus(None, index(&model, "audit_log")),
            Focus::Neutral
        );
    }
}
