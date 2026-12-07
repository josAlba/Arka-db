// SPDX-License-Identifier: GPL-3.0-or-later

//! DTOs y mensajes de conexiones.

use serde::{Deserialize, Serialize};

use crate::{CommandMessage, Message, MessageKind, MutationId, QueryMessage};

/// Motor tal como lo ve la UI. El dominio tiene su propio `EngineKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineKindDto {
    Postgres,
    Mysql,
    Mariadb,
    Sqlite,
    Redis,
    Sqlserver,
    Mongodb,
    Influxdb,
}

/// Entorno operativo de una conexión.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EnvironmentDto {
    Dev,
    Staging,
    Prod,
}

/// Destino de una conexión. SQLite usa una ruta local; el resto, host/puerto.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ConnectionTargetDto {
    Sqlite {
        path: String,
    },
    Server {
        host: String,
        port: u16,
        database: Option<String>,
    },
}

/// Resumen de conexión para la columna izquierda y el mapa.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionSummaryDto {
    pub id: String,
    pub name: String,
    pub engine: EngineKindDto,
    pub environment: EnvironmentDto,
    pub read_only: bool,
    pub target: ConnectionTargetDto,
}

/// Crea una conexión SQLite a partir de un archivo local.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSqliteConnection {
    pub name: String,
    pub path: String,
    pub environment: EnvironmentDto,
}

impl Message for CreateSqliteConnection {
    const TYPE: &'static str = "connections.create_sqlite";
    const KIND: MessageKind = MessageKind::Command;
    type Output = MutationId;
}

impl CommandMessage for CreateSqliteConnection {}

/// Lista todas las conexiones guardadas, ordenadas por nombre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListConnections;

impl Message for ListConnections {
    const TYPE: &'static str = "connections.list";
    const KIND: MessageKind = MessageKind::Query;
    type Output = Vec<ConnectionSummaryDto>;
}

impl QueryMessage for ListConnections {}
