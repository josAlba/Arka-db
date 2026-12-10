// SPDX-License-Identifier: GPL-3.0-or-later

//! Conexión Redis compartida por catálogo, salud, keyspace y consola.
//!
//! La contraseña se envía con `AUTH` y nunca forma parte de la URL ni de un log. La conexión
//! multiplexada se crea por operación: los comandos de esta app son cortos y así se evita
//! reutilizar un handle que quedó en modo suscriptor.

use arka_db_core::connections::{ConnectionProfile, ConnectionSecrets, ServerTarget, TlsMode};
use arka_db_core::shared::{AppResult, DomainError};

/// URL sin credenciales. El host ya viene validado del dominio (sin `@`, `#`, `?`…) y un
/// literal IPv6 va entre corchetes (#59).
fn redis_url(target: &ServerTarget, tls: TlsMode) -> String {
    let (host, port) = (target.url_host(), target.port());
    match tls {
        TlsMode::Disable | TlsMode::Prefer => format!("redis://{host}:{port}/"),
        TlsMode::Require => format!("rediss://{host}:{port}/#insecure"),
        TlsMode::VerifyFull => format!("rediss://{host}:{port}/"),
    }
}

/// Abre una conexión multiplexada, autentica y selecciona la base del perfil.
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
    let client = redis::Client::open(redis_url(target, profile.tls())).map_err(redis_error)?;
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

/// Traduce el error de un comando a un código estable. `redis_error` se reserva para abrir la
/// conexión; aquí importa distinguir tipo incorrecto, permiso y comando desconocido.
pub(crate) fn command_error(error: redis::RedisError) -> DomainError {
    let cause = error.to_string();
    let upper = cause.to_ascii_uppercase();
    let code = if upper.contains("WRONGTYPE") {
        "redis.wrong-type"
    } else if upper.contains("NOAUTH") || upper.contains("WRONGPASS") {
        "redis.auth-failed"
    } else if upper.contains("NOPERM") || upper.contains("NO PERMISSIONS") {
        "redis.permission-denied"
    } else if upper.contains("UNKNOWN COMMAND") {
        "redis.unknown-command"
    } else if upper.contains("READONLY") {
        "redis.read-only"
    } else {
        "redis.command-failed"
    };
    DomainError::new(code, "Redis rechazó el comando").with_detail("cause", cause)
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_core::connections::ServerTarget;

    /// #59 · La URL solo contiene host (validado en el dominio) y puerto; IPv6 entre corchetes.
    #[test]
    fn f_01_1_redis_url_brackets_ipv6_and_never_carries_credentials() {
        let v4 = ServerTarget::new("cache.local", 6379, None, None).expect("destino");
        let v6 = ServerTarget::new("::1", 6380, None, None).expect("destino");

        assert_eq!(
            redis_url(&v4, TlsMode::Disable),
            "redis://cache.local:6379/"
        );
        assert_eq!(redis_url(&v6, TlsMode::VerifyFull), "rediss://[::1]:6380/");
        assert_eq!(
            redis_url(&v4, TlsMode::Require),
            "rediss://cache.local:6379/#insecure"
        );
    }
}
