// SPDX-License-Identifier: GPL-3.0-or-later

//! Read model del mapa de inicio. **Nunca** contiene aristas.

use std::collections::HashSet;

use crate::connections::{ConnectionId, EngineKind, Environment};
use crate::shared::{AppResult, DomainError, Timestamp};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServerStatus {
    Online,
    Error,
    Offline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DatabaseStatus {
    Online,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseNode {
    name: String,
    tables: u64,
    views: u64,
    status: DatabaseStatus,
}

impl DatabaseNode {
    pub fn new(
        name: impl Into<String>,
        tables: u64,
        views: u64,
        status: DatabaseStatus,
    ) -> AppResult<Self> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(DomainError::new(
                "map.invalid-database",
                "El nodo de base de datos necesita un nombre",
            ));
        }

        Ok(Self {
            name,
            tables,
            views,
            status,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn tables(&self) -> u64 {
        self.tables
    }

    pub fn views(&self) -> u64 {
        self.views
    }

    pub fn status(&self) -> DatabaseStatus {
        self.status
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerNode {
    id: ConnectionId,
    name: String,
    engine: EngineKind,
    environment: Environment,
    status: ServerStatus,
    read_only: bool,
    latency_ms: Option<u32>,
    databases: Vec<DatabaseNode>,
    last_error: Option<String>,
}

impl ServerNode {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: ConnectionId,
        name: impl Into<String>,
        engine: EngineKind,
        environment: Environment,
        status: ServerStatus,
        read_only: bool,
        latency_ms: Option<u32>,
        databases: Vec<DatabaseNode>,
        last_error: Option<String>,
    ) -> AppResult<Self> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(DomainError::new(
                "map.invalid-server",
                "El nodo de servidor necesita un nombre",
            ));
        }

        let mut seen = HashSet::new();
        for database in &databases {
            if !seen.insert(database.name()) {
                return Err(DomainError::new(
                    "map.invalid-server",
                    "Un servidor no puede tener bases duplicadas",
                )
                .with_detail("database", database.name().to_owned()));
            }
        }

        Ok(Self {
            id,
            name,
            engine,
            environment,
            status,
            read_only,
            latency_ms,
            databases,
            last_error,
        })
    }

    pub fn id(&self) -> &ConnectionId {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn engine(&self) -> EngineKind {
        self.engine
    }

    pub fn environment(&self) -> Environment {
        self.environment
    }

    pub fn status(&self) -> ServerStatus {
        self.status
    }

    pub fn read_only(&self) -> bool {
        self.read_only
    }

    pub fn latency_ms(&self) -> Option<u32> {
        self.latency_ms
    }

    pub fn databases(&self) -> &[DatabaseNode] {
        &self.databases
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }
}

/// Mapa de inicio: servidores y bases. No existe ningún campo de aristas por diseño.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerMap {
    servers: Vec<ServerNode>,
    generated_at: Timestamp,
}

impl ServerMap {
    pub fn new(servers: Vec<ServerNode>, generated_at: Timestamp) -> AppResult<Self> {
        let mut seen = HashSet::new();
        for server in &servers {
            if !seen.insert(server.id()) {
                return Err(DomainError::new(
                    "map.duplicate-server",
                    "Un servidor solo puede aparecer una vez en el mapa",
                )
                .with_detail("connection", server.id().as_str()));
            }
        }

        Ok(Self {
            servers,
            generated_at,
        })
    }

    pub fn servers(&self) -> &[ServerNode] {
        &self.servers
    }

    pub fn generated_at(&self) -> Timestamp {
        self.generated_at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database() -> DatabaseNode {
        DatabaseNode::new("main", 3, 1, DatabaseStatus::Online).expect("base")
    }

    fn server(id: &str) -> ServerNode {
        ServerNode::new(
            ConnectionId::new(id).expect("id"),
            "Tienda",
            EngineKind::Sqlite,
            Environment::Dev,
            ServerStatus::Online,
            false,
            Some(2),
            vec![database()],
            None,
        )
        .expect("servidor")
    }

    #[test]
    fn f_03_1_map_rejects_the_same_server_twice() {
        let error = ServerMap::new(
            vec![server("conn-1"), server("conn-1")],
            Timestamp::from_unix_millis(1),
        )
        .unwrap_err();

        assert_eq!(error.code(), "map.duplicate-server");
    }

    #[test]
    fn f_03_1_map_never_has_edges() {
        // Garantía de diseño: `ServerMap` no expone aristas; la pertenencia va por contención.
        let map =
            ServerMap::new(vec![server("conn-1")], Timestamp::from_unix_millis(1)).expect("mapa");
        assert_eq!(map.servers().len(), 1);
        assert_eq!(map.servers()[0].databases().len(), 1);
    }
}
