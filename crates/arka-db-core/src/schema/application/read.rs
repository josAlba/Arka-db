// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use arka_db_contract::schema::{ReadSchemaGraph, SchemaGraphDto};

use crate::catalog::application::CatalogReader;
use crate::connections::application::{ConnectionReader, SecretReader};
use crate::connections::domain::ConnectionId;
use crate::schema::application::graph_to_dto;
use crate::schema::domain::{GraphLayout, SchemaGraph};
use crate::shared::{AppResult, Ctx, DomainError, Handler};

pub struct ReadSchemaGraphHandler {
    connections: Arc<dyn ConnectionReader>,
    secrets: Arc<dyn SecretReader>,
    reader: Arc<dyn CatalogReader>,
}

impl ReadSchemaGraphHandler {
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
impl Handler<ReadSchemaGraph> for ReadSchemaGraphHandler {
    async fn handle(&self, message: ReadSchemaGraph, ctx: &Ctx) -> AppResult<SchemaGraphDto> {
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

        let graph = SchemaGraph::from_database(database)?;
        let layout = GraphLayout::compute(&graph);
        Ok(graph_to_dto(&graph, &layout, connection.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_contract::schema::CardinalityDto;

    use crate::catalog::domain::{CatalogSnapshot, CatalogState, Database};
    use crate::connections::application::fakes::{FakeRepository, FakeSecrets};
    use crate::connections::application::ConnectionWriter;
    use crate::connections::domain::{
        ConnectionName, ConnectionProfile, ConnectionSecrets, EngineKind, Environment, SqlitePath,
    };
    use crate::schema::domain::shop_database;
    use crate::shared::Timestamp;

    struct ShopReader {
        database: Database,
    }

    impl ShopReader {
        fn new() -> Self {
            Self {
                database: shop_database(),
            }
        }
    }

    #[async_trait::async_trait]
    impl CatalogReader for ShopReader {
        async fn snapshot(
            &self,
            profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            _ctx: &Ctx,
        ) -> AppResult<CatalogSnapshot> {
            CatalogSnapshot::new(
                profile.id().clone(),
                EngineKind::Sqlite,
                "3.45.0",
                vec![self.database.clone()],
                Timestamp::from_unix_millis(1_000),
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

    fn handler() -> (ReadSchemaGraphHandler, Arc<FakeRepository>) {
        let repository = Arc::new(FakeRepository::default());
        repository.save(&profile()).expect("guardar perfil");
        let handler = ReadSchemaGraphHandler::new(
            repository.clone(),
            Arc::new(FakeSecrets::default()),
            Arc::new(ShopReader::new()),
        );
        (handler, repository)
    }

    fn query(database: &str) -> ReadSchemaGraph {
        ReadSchemaGraph {
            connection: "conn-1".to_owned(),
            database: database.to_owned(),
        }
    }

    #[test]
    fn f_04_1_graph_query_returns_nodes_edges_and_layout() {
        let (handler, repository) = handler();
        let ctx = Ctx::new();

        let graph = pollster::block_on(handler.handle(query("shop"), &ctx)).expect("grafo");

        assert_eq!(graph.connection, "conn-1");
        assert_eq!(graph.database, "shop");
        assert_eq!(graph.nodes.len(), 6);
        assert!(graph.width > 0.0);
        assert!(graph.height > 0.0);
        assert!(graph
            .nodes
            .iter()
            .all(|node| node.width > 0.0 && node.height > 0.0));

        let customers = graph
            .nodes
            .iter()
            .position(|node| node.table.name == "customers")
            .expect("customers");
        let orders = graph
            .nodes
            .iter()
            .position(|node| node.table.name == "orders")
            .expect("orders");
        let products = graph
            .nodes
            .iter()
            .position(|node| node.table.name == "products")
            .expect("products");

        assert!(graph.nodes[customers].x < graph.nodes[orders].x);
        assert_eq!(
            graph
                .edges
                .iter()
                .find(|edge| edge.from == customers && edge.to == orders)
                .map(|edge| edge.cardinality),
            Some(CardinalityDto::OneToMany)
        );
        assert_eq!(
            graph
                .edges
                .iter()
                .find(|edge| edge.from == orders && edge.to == products)
                .map(|edge| edge.cardinality),
            Some(CardinalityDto::ManyToMany)
        );

        // Es una query: no muta el espacio de trabajo.
        assert_eq!(repository.list().expect("listar").len(), 1);
    }

    #[test]
    fn f_04_1_graph_query_reports_a_missing_database() {
        let (handler, _) = handler();

        let error = pollster::block_on(handler.handle(query("missing"), &Ctx::new()))
            .expect_err("la base de datos no existe");

        assert_eq!(error.code(), "schema.database-not-found");
        assert_eq!(
            error.details().get("database").map(String::as_str),
            Some("missing")
        );
    }

    #[test]
    fn f_04_1_graph_query_reports_a_missing_connection() {
        let (handler, _) = handler();

        let error = pollster::block_on(handler.handle(
            ReadSchemaGraph {
                connection: "conn-404".to_owned(),
                database: "shop".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect_err("la conexión no existe");

        assert_eq!(error.code(), "schema.connection-not-found");
    }
}
