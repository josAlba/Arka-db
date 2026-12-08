// SPDX-License-Identifier: GPL-3.0-or-later

use arka_db_core::catalog::application::CatalogReader;
use arka_db_core::catalog::{
    CatalogSnapshot, CatalogState, Column, Database, Schema, Table, TableKind,
};
use arka_db_core::connections::ConnectionProfile;
use arka_db_core::connections::{ConnectionSecrets, TlsMode};
use arka_db_core::shared::{AppResult, Clock, DomainError};
use std::sync::Arc;

pub struct RedisCatalogReader {
    clock: Arc<dyn Clock>,
}
impl RedisCatalogReader {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self { clock }
    }
}

#[async_trait::async_trait]
impl CatalogReader for RedisCatalogReader {
    async fn snapshot(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
    ) -> AppResult<CatalogSnapshot> {
        let (mut connection, index) = connect(profile, secrets).await?;
        let info: String = redis::cmd("INFO")
            .arg("server")
            .query_async(&mut connection)
            .await
            .map_err(redis_error)?;
        let version = info
            .lines()
            .find_map(|line| line.strip_prefix("redis_version:"))
            .unwrap_or("unknown")
            .trim()
            .to_owned();
        let keys: i64 = redis::cmd("DBSIZE")
            .query_async(&mut connection)
            .await
            .map_err(redis_error)?;
        let columns = vec![
            Column::new("key", 1, "REDIS_KEY", false, true, None)?,
            Column::new("value", 2, "REDIS_VALUE", true, false, None)?,
            Column::new("ttl", 3, "MILLISECONDS", true, false, None)?,
        ];
        let table = Table::new(
            "keys",
            TableKind::Table,
            columns,
            vec!["key".to_owned()],
            vec![],
        )?;
        let schema = Schema::new(format!("db{index}"), vec![table])?;
        let database = Database::new(format!("db{index} ({keys} keys)"), vec![schema])?;
        Ok(CatalogSnapshot::new(
            profile.id().clone(),
            profile.engine(),
            version,
            vec![database],
            self.clock.now(),
            CatalogState::Fresh,
        )?)
    }
}

/// Abre una conexión multiplexada, autentica y selecciona la base del perfil.
///
/// La contraseña se envía con `AUTH` y nunca forma parte de la URL ni de un log.
pub(crate) async fn connect(
    profile: &ConnectionProfile,
    secrets: &ConnectionSecrets,
) -> AppResult<(redis::aio::MultiplexedConnection, u32)> {
    let target = profile.location().server_target().ok_or_else(|| {
        DomainError::new(
            "redis.invalid-location",
            "La conexión Redis no tiene destino de red",
        )
    })?;
    let url = match profile.tls() {
        TlsMode::Disable | TlsMode::Prefer => {
            format!("redis://{}:{}/", target.host(), target.port())
        }
        TlsMode::Require => format!("rediss://{}:{}/#insecure", target.host(), target.port()),
        TlsMode::VerifyFull => format!("rediss://{}:{}/", target.host(), target.port()),
    };
    let client = redis::Client::open(url).map_err(redis_error)?;
    let mut connection = client
        .get_multiplexed_async_connection()
        .await
        .map_err(redis_error)?;
    // AUTH aparte: la contraseña nunca forma parte de una URL.
    if let Some(password) = secrets.password.as_deref() {
        let mut auth = redis::cmd("AUTH");
        if let Some(user) = target.username() {
            auth.arg(user);
        }
        let _: () = auth
            .arg(password)
            .query_async(&mut connection)
            .await
            .map_err(redis_error)?;
    }
    let index: u32 = match target.database() {
        None => 0,
        Some(value) => value.parse().map_err(|_| {
            DomainError::new(
                "redis.invalid-database",
                "La base de Redis es un número (0, 1, 2…)",
            )
        })?,
    };
    let _: () = redis::cmd("SELECT")
        .arg(index)
        .query_async(&mut connection)
        .await
        .map_err(redis_error)?;
    let _: String = redis::cmd("PING")
        .query_async(&mut connection)
        .await
        .map_err(redis_error)?;
    Ok((connection, index))
}

pub(crate) fn redis_error(error: redis::RedisError) -> DomainError {
    let cause = error.to_string();
    let rejected = ["NOAUTH", "WRONGPASS", "Authentication", "invalid password"]
        .iter()
        .any(|mark| cause.contains(mark));
    let base = if rejected {
        DomainError::new("redis.auth-failed", "Autenticación rechazada")
    } else {
        DomainError::new("redis.connection-failed", "No se pudo consultar Redis")
    };
    base.with_detail("cause", cause)
}
