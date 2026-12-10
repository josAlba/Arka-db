// SPDX-License-Identifier: GPL-3.0-or-later

use crate::connections::domain::{ConnectionId, ConnectionProfile, ConnectionSecrets};
use crate::query::domain::{QueryOptions, QueryOutcome, SqlStatement, StatementKind};
use crate::shared::{AppResult, Ctx, Timestamp};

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

/// Descarta las sesiones reutilizables de una conexión (#69).
///
/// Tras restaurar un archivo SQLite, la sesión cacheada seguiría viendo el inodo anterior; en
/// Windows, además, un fichero abierto no se puede reemplazar. Es infalible: invalidar una
/// conexión sin sesiones no hace nada.
pub trait SessionInvalidator: Send + Sync {
    fn invalidate(&self, connection: &ConnectionId);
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

/// Estado final de una ejecución registrada (F-11.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QueryRecordState {
    Ok,
    Error,
    Cancelled,
}

/// Riesgo de una ejecución para la auditoría (F-11.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QueryRisk {
    Read,
    Write,
    Destructive,
}

/// Resumen de una ejecución que el historial y la auditoría deben registrar.
///
/// El SQL ya viene redactado: este tipo cruza el puerto y nunca debe contener secretos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryRecord {
    pub connection: String,
    pub sql_redacted: String,
    pub started_at: Timestamp,
    pub duration_ms: u64,
    pub rows: u64,
    pub state: QueryRecordState,
    pub error: Option<String>,
    pub kind: StatementKind,
    pub risk: QueryRisk,
}

/// Registro best-effort de una ejecución terminada (F-11.1, F-11.3).
///
/// El handler lo invoca **después** de ejecutar. Un fallo al persistir no convierte una consulta
/// correcta en un error de cara a la UI.
pub trait QueryRecorder: Send + Sync {
    fn record(&self, record: &QueryRecord) -> AppResult<()>;
}
