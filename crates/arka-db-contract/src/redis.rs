// SPDX-License-Identifier: GPL-3.0-or-later

//! DTOs y mensajes del contexto `keyvalue` (Redis).
//!
//! La UI nunca habla con el driver: pide un keyspace paginado con [`RedisScan`], inspecciona
//! una clave con [`ReadRedisKey`] y ejecuta comandos de consola con [`RunRedisCommand`]. Los
//! valores se modelan por tipo para que cada vista (string, hash, list, set, zset, stream)
//! tenga su forma.

use serde::{Deserialize, Serialize};

use crate::{CommandMessage, Message, MessageKind, QueryMessage};

fn default_scan_count() -> u32 {
    100
}

/// Resumen de una clave del keyspace: tipo, TTL y tamaño, sin cargar el valor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisKeyDto {
    pub key: String,
    /// `string`, `hash`, `list`, `set`, `zset`, `stream` o `none`.
    pub kind: String,
    /// Milisegundos hasta expirar; `None` si la clave es persistente.
    #[serde(default)]
    pub ttl_ms: Option<i64>,
    #[serde(default)]
    pub size_bytes: Option<u64>,
    #[serde(default)]
    pub encoding: Option<String>,
}

/// Página de `SCAN`. `cursor = 0` significa que el recorrido terminó.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisKeyPageDto {
    pub cursor: u64,
    pub keys: Vec<RedisKeyDto>,
    /// Claves examinadas por el servidor en esta página (antes de filtrar desaparecidas).
    pub scanned: u64,
}

/// Campo de un hash o de una entrada de stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisFieldDto {
    pub field: String,
    pub value: String,
}

/// Miembro con puntuación de un sorted set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisScoreDto {
    pub member: String,
    pub score: f64,
}

/// Entrada de un stream: id (`ms-seq`) y campos.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisStreamEntryDto {
    pub id: String,
    pub fields: Vec<RedisFieldDto>,
}

/// Valor de una clave, ya interpretado según su tipo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "lowercase")]
pub enum RedisValueDto {
    String(String),
    Hash(Vec<RedisFieldDto>),
    List(Vec<String>),
    Set(Vec<String>),
    ZSet(Vec<RedisScoreDto>),
    Stream(Vec<RedisStreamEntryDto>),
    None,
}

/// Inspección completa de una clave.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisKeyValueDto {
    pub key: String,
    pub kind: String,
    #[serde(default)]
    pub ttl_ms: Option<i64>,
    pub value: RedisValueDto,
}

/// Respuesta textual de la consola, ya formateada (arrays, enteros, nil, errores).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisReplyDto {
    pub text: String,
}

/// La respuesta de un comando de consola es el resultado declarado de una mutación, no un read
/// model: no puede obtenerse con una consulta porque depende de haber ejecutado el comando
/// (recibo de comando, ADR-0018).
impl crate::CommandOutput for RedisReplyDto {}

/// Recorre el keyspace con `SCAN`, sin `KEYS *`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisScan {
    pub connection: String,
    /// Cursor devuelto por la página anterior; empieza en 0.
    #[serde(default)]
    pub cursor: u64,
    /// Patrón `glob` opcional. Sin patrón se recorren todas las claves, siempre por cursor.
    #[serde(default)]
    pub pattern: Option<String>,
    #[serde(default = "default_scan_count")]
    pub count: u32,
}

impl Message for RedisScan {
    const TYPE: &'static str = "redis.scan";
    const KIND: MessageKind = MessageKind::Query;
    type Output = RedisKeyPageDto;
}

impl QueryMessage for RedisScan {}

/// Lee una clave concreta: tipo, TTL y valor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadRedisKey {
    pub connection: String,
    pub key: String,
}

impl Message for ReadRedisKey {
    const TYPE: &'static str = "redis.key";
    const KIND: MessageKind = MessageKind::Query;
    type Output = RedisKeyValueDto;
}

impl QueryMessage for ReadRedisKey {}

/// Ejecuta un comando de la consola Redis.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRedisCommand {
    pub connection: String,
    /// Comando completo con sus argumentos, p. ej. `GET user:1`.
    pub command: String,
    /// Confirmación explícita para comandos destructivos (`FLUSHALL`, `FLUSHDB`, `CONFIG SET`…).
    #[serde(default)]
    pub confirm_destructive: bool,
    /// Confirmación tipada: en producción, un comando destructivo exige el nombre exacto de la
    /// conexión, igual que el SQL destructivo y la edición de datos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm_typed: Option<String>,
}

impl Message for RunRedisCommand {
    const TYPE: &'static str = "redis.command";
    const KIND: MessageKind = MessageKind::Command;
    type Output = RedisReplyDto;
}

impl CommandMessage for RunRedisCommand {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_10_1_redis_scan_defaults_to_a_bounded_page() {
        let message: RedisScan =
            serde_json::from_value(serde_json::json!({ "connection": "conn-1" })).expect("scan");

        assert_eq!(message.cursor, 0);
        assert_eq!(message.count, 100);
        assert_eq!(message.pattern, None);
        assert_eq!(RedisScan::TYPE, "redis.scan");
        assert_eq!(RedisScan::KIND, MessageKind::Query);
    }

    #[test]
    fn f_10_2_value_dto_uses_a_tag_per_redis_type() {
        let value = RedisValueDto::ZSet(vec![RedisScoreDto {
            member: "alice".to_owned(),
            score: 1.5,
        }]);
        let json = serde_json::to_value(&value).expect("serializar");

        assert_eq!(json["kind"], serde_json::json!("zset"));
        assert_eq!(json["value"][0]["member"], serde_json::json!("alice"));

        let none = serde_json::to_value(RedisValueDto::None).expect("serializar");
        assert_eq!(none["kind"], serde_json::json!("none"));
    }

    #[test]
    fn f_10_3_run_command_is_a_command_and_requires_explicit_destructive_confirmation() {
        let message: RunRedisCommand = serde_json::from_value(
            serde_json::json!({ "connection": "conn-1", "command": "PING" }),
        )
        .expect("comando");

        assert!(!message.confirm_destructive);
        assert_eq!(RunRedisCommand::TYPE, "redis.command");
        assert_eq!(RunRedisCommand::KIND, MessageKind::Command);
    }
}
