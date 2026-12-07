// SPDX-License-Identifier: GPL-3.0-or-later

//! DTOs y mensajes del mapa de inicio (sin aristas).

use serde::{Deserialize, Serialize};

use crate::{Message, MessageKind, QueryMessage};

use crate::connection::{EngineKindDto, EnvironmentDto};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ServerStatusDto {
    Online,
    Error,
    Offline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DatabaseStatusDto {
    Online,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseNodeDto {
    pub name: String,
    pub tables: u64,
    pub views: u64,
    pub status: DatabaseStatusDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerNodeDto {
    pub id: String,
    pub name: String,
    pub engine: EngineKindDto,
    pub environment: EnvironmentDto,
    pub status: ServerStatusDto,
    pub read_only: bool,
    pub latency_ms: Option<u32>,
    pub databases: Vec<DatabaseNodeDto>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerMapDto {
    pub servers: Vec<ServerNodeDto>,
    pub generated_at_unix_ms: i64,
}

/// Construye el mapa de inicio leyendo los catálogos de las conexiones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerMapQuery;

impl Message for ServerMapQuery {
    const TYPE: &'static str = "map.server_map";
    const KIND: MessageKind = MessageKind::Query;
    type Output = ServerMapDto;
}

impl QueryMessage for ServerMapQuery {}
