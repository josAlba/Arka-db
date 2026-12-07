// SPDX-License-Identifier: GPL-3.0-or-later

//! DTOs y mensajes de conexiones.

use serde::{Deserialize, Serialize};

use crate::{CommandMessage, Message, MessageKind, MutationId, QueryMessage};

/// Motor tal como lo ve la UI. El dominio tiene su propio `EngineKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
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

/// Secreto en tránsito de la UI al motor: se serializa, pero nunca se imprime.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Secret(<redactado>)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TlsModeDto {
    #[default]
    Disable,
    Prefer,
    Require,
    VerifyFull,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum SshAuthDto {
    Agent,
    Key {
        path: String,
        passphrase: Option<Secret>,
    },
    Password {
        password: Secret,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshTunnelDto {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: SshAuthDto,
}

/// Lo que recoge el wizard. Para SQLite solo cuenta `path`; para el resto, el servidor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionDraft {
    pub name: String,
    pub engine: EngineKindDto,
    pub environment: EnvironmentDto,
    pub path: String,
    pub host: String,
    pub port: u16,
    pub database: Option<String>,
    pub username: Option<String>,
    pub password: Option<Secret>,
    pub tls: TlsModeDto,
    pub ssh: Option<SshTunnelDto>,
    pub color: Option<String>,
    pub icon: Option<String>,
}

/// Crea una conexión de cualquier motor; los secretos van al llavero.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateConnection(pub ConnectionDraft);

impl Message for CreateConnection {
    const TYPE: &'static str = "connections.create";
    const KIND: MessageKind = MessageKind::Command;
    type Output = MutationId;
}

impl CommandMessage for CreateConnection {}

/// Cambia el color y el icono de una conexión guardada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAppearance {
    pub connection: String,
    pub color: Option<String>,
    pub icon: Option<String>,
}

impl Message for UpdateAppearance {
    const TYPE: &'static str = "connections.update_appearance";
    const KIND: MessageKind = MessageKind::Command;
    type Output = ();
}

impl CommandMessage for UpdateAppearance {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionTestDto {
    pub server_version: String,
    pub latency_ms: u32,
    pub databases: u32,
}

/// Prueba un borrador sin guardar nada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestConnection(pub ConnectionDraft);

impl Message for TestConnection {
    const TYPE: &'static str = "connections.test";
    const KIND: MessageKind = MessageKind::Query;
    type Output = ConnectionTestDto;
}

impl QueryMessage for TestConnection {}
