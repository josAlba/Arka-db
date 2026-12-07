// SPDX-License-Identifier: GPL-3.0-or-later

use arka_db_core::catalog::application::CatalogReader;
use arka_db_core::catalog::{
    CatalogSnapshot, CatalogState, Column, Database, ForeignKey, Schema, Table, TableKind,
};
use arka_db_core::connections::{ConnectionProfile, EngineKind};
use arka_db_core::shared::{AppResult, Clock, DomainError};
use mysql_async::{prelude::Queryable, OptsBuilder, Pool};
use std::sync::Arc;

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
            let tables: Vec<(String, String)> = connection.exec(
                "SELECT TABLE_NAME, TABLE_TYPE FROM INFORMATION_SCHEMA.TABLES WHERE TABLE_SCHEMA = ? ORDER BY TABLE_NAME",
                (database.clone(),),
            ).await.map_err(mysql_error)?;
            let mut objects = Vec::with_capacity(tables.len());
            for (name, table_type) in tables {
                let columns: Vec<(String, String, String, String, Option<String>, String)> = connection.exec(
                    "SELECT COLUMN_NAME, DATA_TYPE, IS_NULLABLE, COLUMN_KEY, COLUMN_DEFAULT, ORDINAL_POSITION
                     FROM INFORMATION_SCHEMA.COLUMNS WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? ORDER BY ORDINAL_POSITION",
                    (database.clone(), name.clone()),
                ).await.map_err(mysql_error)?;
                let mut domain_columns = Vec::with_capacity(columns.len());
                let mut primary_key = Vec::new();
                for (column_name, data_type, nullable, key, default_value, ordinal) in columns {
                    let ordinal = ordinal.parse::<u32>().map_err(|_| {
                        DomainError::new(
                            "mysql.introspection-failed",
                            "Ordinal de columna inválido",
                        )
                    })?;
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
                    objects.push(Table::new(
                        name,
                        if table_type == "VIEW" {
                            TableKind::View
                        } else {
                            TableKind::Table
                        },
                        domain_columns,
                        primary_key,
                        Vec::<ForeignKey>::new(),
                    )?);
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

fn mysql_error(error: mysql_async::Error) -> DomainError {
    DomainError::new(
        "mysql.connection-failed",
        "No se pudo consultar MySQL/MariaDB",
    )
    .with_detail("cause", error.to_string())
}
