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
///
/// Serializa los valores canónicos del SDD (`development`, `test`, `staging`, `production`) y
/// acepta los alias heredados `dev` y `prod` para no romper payloads antiguos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EnvironmentDto {
    #[serde(rename = "development", alias = "dev")]
    Dev,
    Test,
    Staging,
    #[serde(rename = "production", alias = "prod")]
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
    #[serde(default)]
    pub environment_label: Option<String>,
    pub read_only: bool,
    pub target: ConnectionTargetDto,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub favorite: bool,
}

/// Vista segura de un túnel SSH: nunca incluye contraseñas ni frases de paso.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshSummaryDto {
    pub host: String,
    pub port: u16,
    pub user: String,
    /// `agent`, `key` o `password`.
    pub method: String,
    #[serde(default)]
    pub key_path: Option<String>,
    /// `true` si el llavero guarda el secreto que exige este método.
    pub has_secret: bool,
}

/// Detalle seguro de una conexión guardada. No contiene credenciales.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionDetailDto {
    pub id: String,
    pub name: String,
    pub engine: EngineKindDto,
    pub environment: EnvironmentDto,
    #[serde(default)]
    pub environment_label: Option<String>,
    pub read_only: bool,
    pub path: Option<String>,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub database: Option<String>,
    pub username: Option<String>,
    pub has_password: bool,
    pub tls: TlsModeDto,
    pub ssh: Option<SshSummaryDto>,
    pub color: Option<String>,
    pub icon: Option<String>,
    pub group: Option<String>,
    pub favorite: bool,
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
    /// Etiqueta personalizada (máx. 32 caracteres) mostrada como insignia.
    #[serde(default)]
    pub environment_label: Option<String>,
    /// `None` hereda la política del entorno; `Some(true)` bloquea; `Some(false)` permite escritura.
    #[serde(default)]
    pub read_only: Option<bool>,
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
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub favorite: bool,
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
#[serde(rename_all = "camelCase")]
pub struct TestConnection {
    pub draft: ConnectionDraft,
    /// Conexión guardada que se está editando: los secretos vacíos del borrador se completan con
    /// los del llavero, igual que al guardar (F-01.2).
    #[serde(default)]
    pub connection: Option<String>,
}

impl Message for TestConnection {
    const TYPE: &'static str = "connections.test";
    const KIND: MessageKind = MessageKind::Query;
    type Output = ConnectionTestDto;
}

impl QueryMessage for TestConnection {}

/// Lee el detalle seguro de una conexión guardada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadConnection {
    pub connection: String,
}

impl Message for ReadConnection {
    const TYPE: &'static str = "connections.read";
    const KIND: MessageKind = MessageKind::Query;
    type Output = ConnectionDetailDto;
}

impl QueryMessage for ReadConnection {}

/// Actualiza todos los datos editables de una conexión existente.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateConnection {
    pub connection: String,
    pub draft: ConnectionDraft,
}

impl Message for UpdateConnection {
    const TYPE: &'static str = "connections.update";
    const KIND: MessageKind = MessageKind::Command;
    type Output = ();
}

impl CommandMessage for UpdateConnection {}

/// Borra una conexión, sus secretos y su desbloqueo de sesión.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteConnection {
    pub connection: String,
}

impl Message for DeleteConnection {
    const TYPE: &'static str = "connections.delete";
    const KIND: MessageKind = MessageKind::Command;
    type Output = ();
}

impl CommandMessage for DeleteConnection {}

/// Duplica una conexión con un nombre nuevo, copiando sus secretos.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateConnection {
    pub connection: String,
    pub name: String,
}

impl Message for DuplicateConnection {
    const TYPE: &'static str = "connections.duplicate";
    const KIND: MessageKind = MessageKind::Command;
    type Output = MutationId;
}

impl CommandMessage for DuplicateConnection {}

/// Marca o desmarca una conexión como favorita.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetFavorite {
    pub connection: String,
    pub favorite: bool,
}

impl Message for SetFavorite {
    const TYPE: &'static str = "connections.set_favorite";
    const KIND: MessageKind = MessageKind::Command;
    type Output = ();
}

impl CommandMessage for SetFavorite {}

/// Asigna o quita el grupo de una conexión.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetConnectionGroup {
    pub connection: String,
    pub group: Option<String>,
}

impl Message for SetConnectionGroup {
    const TYPE: &'static str = "connections.set_group";
    const KIND: MessageKind = MessageKind::Command;
    type Output = ();
}

impl CommandMessage for SetConnectionGroup {}

/// Desbloquea la escritura de una conexión de producción en esta sesión.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnlockConnection {
    pub connection: String,
    /// Debe coincidir exactamente con el nombre de la conexión.
    pub confirmation: String,
}

impl Message for UnlockConnection {
    const TYPE: &'static str = "connections.unlock";
    const KIND: MessageKind = MessageKind::Command;
    type Output = ();
}

impl CommandMessage for UnlockConnection {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_01_3_environment_accepts_legacy_aliases_and_serializes_canonical_values() {
        for (payload, expected) in [
            ("\"dev\"", EnvironmentDto::Dev),
            ("\"development\"", EnvironmentDto::Dev),
            ("\"test\"", EnvironmentDto::Test),
            ("\"staging\"", EnvironmentDto::Staging),
            ("\"prod\"", EnvironmentDto::Prod),
            ("\"production\"", EnvironmentDto::Prod),
        ] {
            let parsed: EnvironmentDto =
                serde_json::from_str(payload).expect("payload de entorno válido");
            assert_eq!(parsed, expected, "payload {payload}");
        }

        assert_eq!(
            serde_json::to_string(&EnvironmentDto::Dev).expect("serializa"),
            "\"development\""
        );
        assert_eq!(
            serde_json::to_string(&EnvironmentDto::Prod).expect("serializa"),
            "\"production\""
        );
    }

    #[test]
    fn f_01_3_draft_defaults_the_optional_environment_fields() {
        let draft: ConnectionDraft = serde_json::from_str(
            r#"{
                "name": "Tienda",
                "engine": "postgres",
                "environment": "dev",
                "path": "",
                "host": "db.local",
                "port": 5432,
                "database": null,
                "username": null,
                "password": null,
                "tls": "disable",
                "ssh": null,
                "color": null,
                "icon": null
            }"#,
        )
        .expect("borrador legado");

        assert_eq!(draft.environment_label, None);
        assert_eq!(draft.read_only, None);
    }
}
