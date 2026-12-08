// SPDX-License-Identifier: GPL-3.0-or-later

use crate::connections::domain::{ConnectionId, ConnectionProfile, ConnectionSecrets};
use crate::query::domain::{QueryOptions, QueryOutcome, SqlStatement};
use crate::shared::{AppResult, Ctx};

/// Puerto de ejecución SQL. Cada motor implementa el suyo en `arka-db-engines`.
///
/// El adaptador emite `query.started` y `query.rows` por `ctx`; este puerto devuelve el
/// resumen final para que la aplicación emita `query.finished`. Recibe **una** sentencia; el
/// handler divide el script antes de llamarlo.
#[async_trait::async_trait]
pub trait QueryExecutor: Send + Sync {
    async fn execute(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        statement: &SqlStatement,
        options: QueryOptions,
        ctx: &Ctx,
    ) -> AppResult<QueryOutcome>;
}

/// Lectura mínima de perfiles para una query (CQRS: sin métodos de escritura).
pub trait ConnectionReader: Send + Sync {
    fn find(&self, id: &ConnectionId) -> AppResult<Option<ConnectionProfile>>;
}

/// Firma y verifica tokens de confirmación de SQL destructivo (F-07.8).
///
/// El token se liga a la conexión y al texto SQL exacto, e incluye su caducidad. La
/// implementación concreta (HMAC) vive en el composition root.
pub trait ConfirmationSigner: Send + Sync {
    /// Emite un token válido durante `expires_ms` milisegundos desde ahora.
    fn issue(&self, connection: &str, sql: &str, expires_ms: u64) -> AppResult<String>;

    /// Comprueba firma, caducidad y que el token corresponda a esta conexión y SQL.
    ///
    /// Un token malformado, caducado o de otro SQL devuelve `Ok(false)`, nunca un error de
    /// infraestructura.
    fn verify(&self, token: &str, connection: &str, sql: &str) -> AppResult<bool>;
}
