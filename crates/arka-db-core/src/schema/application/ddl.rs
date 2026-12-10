// SPDX-License-Identifier: GPL-3.0-or-later

//! `schema.ddl`: DDL de una tabla generado del catálogo (F-09.1).

use std::sync::Arc;

use arka_db_contract::schema::{DdlDto, ReadDdl};

use crate::catalog::application::CatalogReader;
use crate::connections::application::{ConnectionReader, SecretReader};
use crate::connections::domain::ConnectionId;
use crate::schema::application::dialect_to_dto;
use crate::schema::domain::{DdlGenerator, SqlDialect};
use crate::shared::{AppResult, Ctx, DomainError, Handler};

pub struct ReadDdlHandler {
    connections: Arc<dyn ConnectionReader>,
    secrets: Arc<dyn SecretReader>,
    reader: Arc<dyn CatalogReader>,
}

impl ReadDdlHandler {
    pub fn new(
        connections: Arc<dyn ConnectionReader>,
        secrets: Arc<dyn SecretReader>,
        reader: Arc<dyn CatalogReader>,
    ) -> Self {
        Self {
            connections,
            secrets,
            reader,
        }
    }
}

#[async_trait::async_trait]
impl Handler<ReadDdl> for ReadDdlHandler {
    async fn handle(&self, message: ReadDdl, ctx: &Ctx) -> AppResult<DdlDto> {
        let connection = ConnectionId::new(message.connection)?;
        let profile = self.connections.find(&connection)?.ok_or_else(|| {
            DomainError::new(
                "schema.connection-not-found",
                "La conexión no existe en el espacio de trabajo",
            )
            .with_detail("connection", connection.as_str())
        })?;

        let secrets = self.secrets.resolve(&profile)?;
        let snapshot = self.reader.snapshot(&profile, &secrets, ctx).await?;
        let database = snapshot
            .databases()
            .iter()
            .find(|database| database.name() == message.database.as_str())
            .ok_or_else(|| {
                DomainError::new(
                    "schema.database-not-found",
                    "La base de datos no existe en el catálogo de la conexión",
                )
                .with_detail("connection", connection.as_str())
                .with_detail("database", message.database.clone())
            })?;

        let schema_name = if message.schema.trim().is_empty() {
            message.database.as_str()
        } else {
            message.schema.as_str()
        };
        let schema = database
            .schemas()
            .iter()
            .find(|schema| schema.name() == schema_name)
            .ok_or_else(|| {
                DomainError::new(
                    "schema.schema-not-found",
                    "El esquema no existe en el catálogo de la conexión",
                )
                .with_detail("connection", connection.as_str())
                .with_detail("database", message.database.clone())
                .with_detail("schema", schema_name)
            })?;

        let table = schema
            .tables()
            .iter()
            .find(|table| table.name() == message.table.as_str())
            .ok_or_else(|| {
                DomainError::new(
                    "schema.object-not-found",
                    "La tabla o vista no existe en el esquema",
                )
                .with_detail("connection", connection.as_str())
                .with_detail("database", message.database.clone())
                .with_detail("schema", schema_name)
                .with_detail("table", message.table.clone())
            })?;

        let dialect = SqlDialect::from_engine(profile.engine())?;
        let sql = DdlGenerator::new(dialect).create_table(schema.name(), table)?;

        Ok(DdlDto {
            sql,
            dialect: dialect_to_dto(dialect),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_contract::schema::DialectDto;

    use crate::catalog::domain::{
        CatalogSnapshot, CatalogState, Column, Database, Schema, Table, TableKind,
    };
    use crate::connections::application::fakes::{FakeRepository, FakeSecrets};
    use crate::connections::application::ConnectionWriter;
    use crate::connections::domain::{
        ConnectionName, ConnectionProfile, EngineKind, Environment, SqlitePath,
    };
    use crate::shared::Timestamp;

    struct ShopReader {
        database: Database,
    }

    impl ShopReader {
        fn new() -> Self {
            let table = Table::new(
                "customers",
                TableKind::Table,
                vec![
                    Column::new("id", 1, "integer", false, true, None).expect("columna"),
                    Column::new("email", 2, "text", true, false, None).expect("columna"),
                ],
                vec!["id".to_owned()],
                Vec::new(),
            )
            .expect("tabla");
            let schema = Schema::new("main", vec![table]).expect("esquema");
            let database = Database::new("shop", vec![schema]).expect("base");
            Self { database }
        }
    }

    #[async_trait::async_trait]
    impl CatalogReader for ShopReader {
        async fn snapshot(
            &self,
            profile: &ConnectionProfile,
            _secrets: &crate::connections::domain::ConnectionSecrets,
            _ctx: &Ctx,
        ) -> AppResult<CatalogSnapshot> {
            CatalogSnapshot::new(
                profile.id().clone(),
                EngineKind::Sqlite,
                "3.45.0",
                vec![self.database.clone()],
                Timestamp::from_unix_millis(1),
                CatalogState::Fresh,
            )
        }
    }

    fn profile() -> ConnectionProfile {
        ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            SqlitePath::new("/tmp/shop.db").expect("ruta"),
            Environment::Dev,
        )
        .expect("perfil")
    }

    fn handler() -> ReadDdlHandler {
        let repository = Arc::new(FakeRepository::default());
        repository.save(&profile()).expect("guardar perfil");
        ReadDdlHandler::new(
            repository,
            Arc::new(FakeSecrets::default()),
            Arc::new(ShopReader::new()),
        )
    }

    fn query(table: &str) -> ReadDdl {
        ReadDdl {
            connection: "conn-1".to_owned(),
            database: "shop".to_owned(),
            schema: "main".to_owned(),
            table: table.to_owned(),
        }
    }

    #[test]
    fn f_09_1_ddl_query_returns_dialect_sql() {
        let ddl =
            pollster::block_on(handler().handle(query("customers"), &Ctx::new())).expect("ddl");

        assert_eq!(ddl.dialect, DialectDto::Sqlite);
        assert_eq!(
            ddl.sql,
            "CREATE TABLE \"customers\" (\n  \"id\" integer NOT NULL,\n  \"email\" text,\n  PRIMARY KEY (\"id\")\n);"
        );
    }

    #[test]
    fn f_09_1_ddl_query_reports_missing_objects() {
        let handler = handler();

        let missing_connection = pollster::block_on(handler.handle(
            ReadDdl {
                connection: "conn-404".to_owned(),
                database: "shop".to_owned(),
                schema: "main".to_owned(),
                table: "customers".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect_err("conexión");
        assert_eq!(missing_connection.code(), "schema.connection-not-found");

        let missing_database = pollster::block_on(handler.handle(
            ReadDdl {
                connection: "conn-1".to_owned(),
                database: "missing".to_owned(),
                schema: "main".to_owned(),
                table: "customers".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect_err("base");
        assert_eq!(missing_database.code(), "schema.database-not-found");

        let missing_schema = pollster::block_on(handler.handle(
            ReadDdl {
                connection: "conn-1".to_owned(),
                database: "shop".to_owned(),
                schema: "missing".to_owned(),
                table: "customers".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect_err("esquema");
        assert_eq!(missing_schema.code(), "schema.schema-not-found");

        let missing_table =
            pollster::block_on(handler.handle(query("missing"), &Ctx::new())).expect_err("tabla");
        assert_eq!(missing_table.code(), "schema.object-not-found");
    }
}
