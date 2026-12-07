// SPDX-License-Identifier: GPL-3.0-or-later

use arka_db_core::catalog::application::CatalogReader;
use arka_db_core::catalog::{
    CatalogSnapshot, CatalogState, Column, Database, ForeignKey, Schema, Table, TableKind,
};
use arka_db_core::connections::{ConnectionProfile, EngineKind};
use arka_db_core::shared::{AppResult, Clock, DomainError};
use mysql_async::{prelude::Queryable, OptsBuilder, Pool};
use std::{collections::BTreeMap, sync::Arc};

pub struct MysqlCatalogReader {
    clock: Arc<dyn Clock>,
}

impl MysqlCatalogReader {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self { clock }
    }
}

#[async_trait::async_trait]
impl CatalogReader for MysqlCatalogReader {
    async fn snapshot(&self, profile: &ConnectionProfile) -> AppResult<CatalogSnapshot> {
        let target = profile.location().server_target().ok_or_else(|| {
            DomainError::new(
                "mysql.invalid-location",
                "La conexión MySQL/MariaDB no tiene destino de red",
            )
        })?;
        let opts = OptsBuilder::default()
            .ip_or_hostname(target.host())
            .tcp_port(target.port())
            .user(target.username())
            .db_name(target.database());
        let pool = Pool::new(opts);
        let mut connection = pool.get_conn().await.map_err(mysql_error)?;
        let version: String = connection
            .query_first("SELECT VERSION()")
            .await
            .map_err(mysql_error)?
            .ok_or_else(|| {
                DomainError::new(
                    "mysql.introspection-failed",
                    "El servidor no devolvió versión",
                )
            })?;
        let databases: Vec<String> = connection
            .query("SELECT SCHEMA_NAME FROM INFORMATION_SCHEMA.SCHEMATA ORDER BY SCHEMA_NAME")
            .await
            .map_err(mysql_error)?;
        let mut result = Vec::with_capacity(databases.len());
        for database in databases {
            let tables: Vec<(String, String, Option<u64>)> = connection.exec(
                "SELECT TABLE_NAME, TABLE_TYPE, CAST(DATA_LENGTH + INDEX_LENGTH AS UNSIGNED) FROM INFORMATION_SCHEMA.TABLES WHERE TABLE_SCHEMA = ? ORDER BY TABLE_NAME",
                (database.clone(),),
            ).await.map_err(mysql_error)?;
            let key_rows: Vec<KeyRow> = connection.exec(
                "SELECT TABLE_NAME, CONSTRAINT_NAME, COLUMN_NAME, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME
                 FROM INFORMATION_SCHEMA.KEY_COLUMN_USAGE
                 WHERE TABLE_SCHEMA = ? AND REFERENCED_TABLE_SCHEMA = TABLE_SCHEMA
                 ORDER BY TABLE_NAME, CONSTRAINT_NAME, ORDINAL_POSITION",
                (database.clone(),),
            ).await.map_err(mysql_error)?;
            let mut foreign_keys = group_foreign_keys(key_rows)?;
            let mut objects = Vec::with_capacity(tables.len());
            for (name, table_type, size_bytes) in tables {
                let columns: Vec<ColumnRow> = connection.exec(
                    "SELECT COLUMN_NAME, DATA_TYPE, IS_NULLABLE, COLUMN_KEY, COLUMN_DEFAULT, ORDINAL_POSITION
                     FROM INFORMATION_SCHEMA.COLUMNS WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? ORDER BY ORDINAL_POSITION",
                    (database.clone(), name.clone()),
                ).await.map_err(mysql_error)?;
                let mut domain_columns = Vec::with_capacity(columns.len());
                let mut primary_key = Vec::new();
                for (column_name, data_type, nullable, key, default_value, ordinal) in columns {
                    let is_pk = key == "PRI";
                    if is_pk {
                        primary_key.push(column_name.clone());
                    }
                    domain_columns.push(Column::new(
                        column_name,
                        ordinal,
                        data_type,
                        nullable == "YES",
                        is_pk,
                        default_value,
                    )?);
                }
                if !domain_columns.is_empty() {
                    let keys = foreign_keys.remove(&name).unwrap_or_default();
                    let table = Table::new(
                        name,
                        if table_type == "VIEW" {
                            TableKind::View
                        } else {
                            TableKind::Table
                        },
                        domain_columns,
                        primary_key,
                        keys,
                    )?;
                    objects.push(table.with_size_bytes(size_bytes));
                }
            }
            result.push(Database::new(
                database.clone(),
                vec![Schema::new(database, objects)?],
            )?);
        }
        let engine = match profile.engine() {
            EngineKind::MariaDb => EngineKind::MariaDb,
            _ => EngineKind::MySql,
        };
        let snapshot = CatalogSnapshot::new(
            profile.id().clone(),
            engine,
            version,
            result,
            self.clock.now(),
            CatalogState::Fresh,
        )?;
        pool.disconnect().await.map_err(mysql_error)?;
        Ok(snapshot)
    }
}

/// `(columna, tipo, admite nulos, clave, valor por defecto, ordinal)`.
type ColumnRow = (String, String, String, String, Option<String>, u32);

/// `(tabla, restricción, columna, tabla referenciada, columna referenciada)`, ya ordenadas.
type KeyRow = (String, String, String, String, String);

/// `(tabla referenciada, columnas, columnas referenciadas)`.
type KeyColumns = (String, Vec<String>, Vec<String>);

fn group_foreign_keys(rows: Vec<KeyRow>) -> AppResult<BTreeMap<String, Vec<ForeignKey>>> {
    let mut grouped: BTreeMap<(String, String), KeyColumns> = BTreeMap::new();
    for (table, constraint, column, referenced_table, referenced_column) in rows {
        let entry = grouped
            .entry((table, constraint))
            .or_insert_with(|| (referenced_table, Vec::new(), Vec::new()));
        entry.1.push(column);
        entry.2.push(referenced_column);
    }

    let mut result: BTreeMap<String, Vec<ForeignKey>> = BTreeMap::new();
    for ((table, constraint), (referenced, columns, referenced_columns)) in grouped {
        result.entry(table).or_default().push(ForeignKey::new(
            Some(constraint),
            columns,
            referenced,
            referenced_columns,
            None,
            None,
        )?);
    }
    Ok(result)
}

fn mysql_error(error: mysql_async::Error) -> DomainError {
    DomainError::new(
        "mysql.connection-failed",
        "No se pudo consultar MySQL/MariaDB",
    )
    .with_detail("cause", error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_02_1_composite_foreign_keys_are_grouped_by_constraint() {
        let row = |column: &str| {
            (
                "lines".to_owned(),
                "fk_order".to_owned(),
                column.to_owned(),
                "orders".to_owned(),
                column.to_owned(),
            )
        };
        let keys = group_foreign_keys(vec![row("tenant_id"), row("order_id")]).expect("claves");

        assert_eq!(keys["lines"].len(), 1);
        assert_eq!(keys["lines"][0].columns(), ["tenant_id", "order_id"]);
    }
}
