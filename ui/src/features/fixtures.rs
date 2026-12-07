// SPDX-License-Identifier: GPL-3.0-or-later

//! Datos de ejemplo para los tests de la UI.

use arka_db_contract::catalog::{
    ColumnDto, DatabaseDto, ForeignKeyDto, SchemaDto, TableDto, TableKindDto,
};

/// Tabla con columnas, clave primaria y claves foráneas `(columna, tabla referenciada)`.
pub fn table(name: &str, columns: &[&str], pk: &[&str], fks: &[(&str, &str)]) -> TableDto {
    TableDto {
        name: name.to_owned(),
        kind: TableKindDto::Table,
        columns: columns
            .iter()
            .zip(1..)
            .map(|(column, ordinal)| ColumnDto {
                name: (*column).to_owned(),
                ordinal,
                data_type: "int".to_owned(),
                nullable: false,
                is_primary_key: pk.contains(column),
                default_value: None,
            })
            .collect(),
        primary_key: pk.iter().map(|column| (*column).to_owned()).collect(),
        foreign_keys: fks
            .iter()
            .map(|(column, referenced)| ForeignKeyDto {
                name: None,
                columns: vec![(*column).to_owned()],
                referenced_table: (*referenced).to_owned(),
                referenced_columns: vec!["id".to_owned()],
                on_delete: None,
                on_update: None,
            })
            .collect(),
        size_bytes: None,
    }
}

pub fn shop() -> DatabaseDto {
    DatabaseDto {
        name: "shop".to_owned(),
        schemas: vec![SchemaDto {
            name: "main".to_owned(),
            tables: vec![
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
            ],
        }],
    }
}
