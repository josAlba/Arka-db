// SPDX-License-Identifier: GPL-3.0-or-later

//! Puertos del contexto `keyvalue`. Los adaptadores viven en `arka-db-engines`.

use crate::connections::{ConnectionProfile, ConnectionSecrets};
use crate::keyvalue::domain::{KeyPage, KeyScan, KeyValueEntry, RedisCommand};
use crate::shared::{AppResult, Ctx};

/// Lectura del keyspace y de una clave concreta. Nunca escribe ni usa `KEYS *`.
#[async_trait::async_trait]
pub trait KeyValueReader: Send + Sync {
    /// Una página de `SCAN`; `cursor = 0` en la respuesta significa fin del recorrido.
    async fn scan(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        scan: &KeyScan,
        ctx: &Ctx,
    ) -> AppResult<KeyPage>;

    /// Inspecciona una clave; si no existe devuelve `redis.key-not-found`.
    async fn key(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        key: &str,
        ctx: &Ctx,
    ) -> AppResult<KeyValueEntry>;
}

/// Ejecución de comandos de la consola.
///
/// El adaptador vuelve a comprobar solo lectura, comandos prohibidos y confirmación de
/// destructivos: no confía en que la UI o el handler ya lo hayan hecho.
#[async_trait::async_trait]
pub trait RedisCommandExecutor: Send + Sync {
    async fn run(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        command: &RedisCommand,
        confirm_destructive: bool,
        ctx: &Ctx,
    ) -> AppResult<String>;
}
