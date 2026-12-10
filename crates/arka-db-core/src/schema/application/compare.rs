// SPDX-License-Identifier: GPL-3.0-or-later

//! `schema.diff`: compara dos esquemas (F-09.2).
//!
//! La comparación es de solo lectura: introspecciona las dos conexiones y cruza los catálogos
//! normalizados. El dialecto del destino decide el SQL y el riesgo se calcula en el dominio.

use std::sync::Arc;

use arka_db_contract::schema::{CompareSchemas, SchemaDiffDto, SchemaTargetDto};

use crate::catalog::application::CatalogReader;
use crate::catalog::domain::{Database, Schema};
use crate::connections::application::{ConnectionReader, SecretReader};
use crate::connections::domain::{ConnectionId, ConnectionProfile};
use crate::schema::application::diff_to_dto;
use crate::schema::domain::{SchemaDiff, SqlDialect};
use crate::shared::{AppResult, Ctx, DomainError, Handler};

pub struct CompareSchemasHandler {
    connections: Arc<dyn ConnectionReader>,
    secrets: Arc<dyn SecretReader>,
    reader: Arc<dyn CatalogReader>,
}

impl CompareSchemasHandler {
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

    async fn load(
        &self,
        target: &SchemaTargetDto,
        ctx: &Ctx,
    ) -> AppResult<(ConnectionProfile, Database, Schema)> {
        let connection = ConnectionId::new(target.connection.clone())?;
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
            .find(|database| database.name() == target.database.as_str())
            .ok_or_else(|| {
                DomainError::new(
                    "schema.database-not-found",
                    "La base de datos no existe en el catálogo de la conexión",
                )
                .with_detail("connection", connection.as_str())
                .with_detail("database", target.database.clone())
            })?;

        let schema_name = if target.schema.trim().is_empty() {
            target.database.as_str()
        } else {
            target.schema.as_str()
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
                .with_detail("database", target.database.clone())
                .with_detail("schema", schema_name)
            })?;

        Ok((profile, database.clone(), schema.clone()))
    }
}

#[async_trait::async_trait]
impl Handler<CompareSchemas> for CompareSchemasHandler {
    async fn handle(&self, message: CompareSchemas, ctx: &Ctx) -> AppResult<SchemaDiffDto> {
        let (_left_profile, _left_database, left_schema) = self.load(&message.left, ctx).await?;
        let (right_profile, right_database, right_schema) = self.load(&message.right, ctx).await?;

        // El destino manda: el SQL y las capacidades son las del motor donde se aplicará.
        let dialect = SqlDialect::from_engine(right_profile.engine())?;
        let diff = SchemaDiff::between(&left_schema, &right_schema, &right_database, dialect)?;

        Ok(diff_to_dto(&diff, &message.left, &message.right))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::HashMap;

    use arka_db_contract::schema::{ChangeKindDto, RiskDto};

    use crate::catalog::domain::{CatalogSnapshot, CatalogState, Column, Table, TableKind};
    use crate::connections::application::fakes::{FakeRepository, FakeSecrets};
    use crate::connections::application::ConnectionWriter;
    use crate::connections::domain::{ConnectionName, Environment, SqlitePath};
    use crate::shared::Timestamp;

    struct CatalogByConnection {
        databases: HashMap<String, Database>,
    }

    impl CatalogByConnection {
        fn new(entries: Vec<(&str, Database)>) -> Self {
            Self {
                databases: entries
                    .into_iter()
                    .map(|(connection, database)| (connection.to_owned(), database))
                    .collect(),
            }
        }
    }

    #[async_trait::async_trait]
    impl CatalogReader for CatalogByConnection {
        async fn snapshot(
            &self,
            profile: &ConnectionProfile,
            _secrets: &crate::connections::domain::ConnectionSecrets,
            _ctx: &Ctx,
        ) -> AppResult<CatalogSnapshot> {
            let database = self
                .databases
                .get(profile.id().as_str())
                .cloned()
                .ok_or_else(|| DomainError::new("test.missing", "sin catálogo"))?;
            CatalogSnapshot::new(
                profile.id().clone(),
                profile.engine(),
                "3.45.0",
                vec![database],
                Timestamp::from_unix_millis(1),
                CatalogState::Fresh,
            )
        }
    }

    fn profile(id: &str) -> ConnectionProfile {
        ConnectionProfile::sqlite(
            ConnectionId::new(id).expect("id"),
            ConnectionName::new(id).expect("nombre"),
            SqlitePath::new("/tmp/shop.db").expect("ruta"),
            Environment::Dev,
        )
        .expect("perfil")
    }

    fn column(name: &str, ordinal: u32, data_type: &str, primary: bool) -> Column {
        Column::new(name, ordinal, data_type, !primary, primary, None).expect("columna")
    }

    fn database(table: Table) -> Database {
        Database::new(
            "shop",
            vec![Schema::new("main", vec![table]).expect("esquema")],
        )
        .expect("base")
    }

    fn table(name: &str, with_email: bool) -> Table {
        let mut columns = vec![column("id", 1, "integer", true)];
        if with_email {
            columns.push(column("email", 2, "text", false));
        }
        Table::new(
            name,
            TableKind::Table,
            columns,
            vec!["id".to_owned()],
            Vec::new(),
        )
        .expect("tabla")
    }

    fn handler() -> CompareSchemasHandler {
        let repository = Arc::new(FakeRepository::default());
        repository.save(&profile("conn-a")).expect("perfil a");
        repository.save(&profile("conn-b")).expect("perfil b");
        let reader = Arc::new(CatalogByConnection::new(vec![
            ("conn-a", database(table("customers", true))),
            ("conn-b", database(table("customers", false))),
        ]));

        CompareSchemasHandler::new(repository, Arc::new(FakeSecrets::default()), reader)
    }

    fn target(connection: &str) -> SchemaTargetDto {
        SchemaTargetDto {
            connection: connection.to_owned(),
            database: "shop".to_owned(),
            schema: "main".to_owned(),
        }
    }

    fn message() -> CompareSchemas {
        CompareSchemas {
            left: target("conn-a"),
            right: target("conn-b"),
        }
    }

    #[test]
    fn f_09_2_compare_detects_the_added_column_and_its_risk() {
        let diff = pollster::block_on(handler().handle(message(), &Ctx::new())).expect("diff");

        assert_eq!(diff.left.connection, "conn-a");
        assert_eq!(diff.right.connection, "conn-b");
        assert_eq!(diff.risk, RiskDto::Safe);
        assert_eq!(diff.changes.len(), 1);
        assert_eq!(diff.changes[0].kind, ChangeKindDto::Modified);
        assert!(diff.changes[0].details[0]
            .description
            .contains("Añadir la columna email"));
    }

    #[test]
    fn f_09_2_compare_uses_the_target_dialect() {
        let diff = pollster::block_on(handler().handle(message(), &Ctx::new())).expect("diff");
        assert_eq!(
            diff.changes[0].details[0].up_sql,
            "ALTER TABLE \"customers\" ADD COLUMN \"email\" text;"
        );
    }

    #[test]
    fn f_09_2_compare_reports_missing_targets() {
        let handler = handler();

        let missing_connection = pollster::block_on(handler.handle(
            CompareSchemas {
                left: target("conn-404"),
                right: target("conn-b"),
            },
            &Ctx::new(),
        ))
        .expect_err("conexión");
        assert_eq!(missing_connection.code(), "schema.connection-not-found");

        let missing_database = pollster::block_on(handler.handle(
            CompareSchemas {
                left: SchemaTargetDto {
                    connection: "conn-a".to_owned(),
                    database: "missing".to_owned(),
                    schema: "main".to_owned(),
                },
                right: target("conn-b"),
            },
            &Ctx::new(),
        ))
        .expect_err("base");
        assert_eq!(missing_database.code(), "schema.database-not-found");

        let missing_schema = pollster::block_on(handler.handle(
            CompareSchemas {
                left: SchemaTargetDto {
                    connection: "conn-a".to_owned(),
                    database: "shop".to_owned(),
                    schema: "missing".to_owned(),
                },
                right: target("conn-b"),
            },
            &Ctx::new(),
        ))
        .expect_err("esquema");
        assert_eq!(missing_schema.code(), "schema.schema-not-found");
    }
}
