// SPDX-License-Identifier: GPL-3.0-or-later

//! Adaptadores de motores de datos.
//!
//! Cada motor se añade como un módulo nuevo que implementa los puertos del núcleo. La UI y el
//! dominio no conocen los drivers.

use arka_db_core::connections::{ConnectionProfile, EngineKind};
use arka_db_core::query::{
    query_started_to_dto, row_batch_to_dto, CellValue, ColumnMeta, RowBatch, SqlStatement,
    StatementKind, StreamEvent, QUERY_ROWS, QUERY_STARTED,
};
use arka_db_core::shared::{AppResult, Ctx, DomainError};

mod catalog_router;
pub mod influxdb;
pub mod mysql;
pub mod postgres;
mod query_router;
pub mod redis;
pub mod sqlite;
pub mod tunnel;

pub use catalog_router::CatalogReaderRouter;
pub use influxdb::InfluxDbCatalogReader;
pub use mysql::{MySqlQueryExecutor, MysqlCatalogReader};
pub use postgres::{PostgresCatalogReader, PostgresQueryExecutor};
pub use query_router::QueryExecutorRouter;
pub use redis::RedisCatalogReader;
pub use sqlite::{SqliteCatalogReader, SqliteQueryExecutor};

/// Motores con adaptador real disponible en esta build.
pub const IMPLEMENTED_ENGINES: &[EngineKind] = &[
    EngineKind::Sqlite,
    EngineKind::MySql,
    EngineKind::MariaDb,
    EngineKind::Redis,
    EngineKind::Postgres,
    EngineKind::InfluxDb,
];

pub fn is_implemented(engine: EngineKind) -> bool {
    IMPLEMENTED_ENGINES.contains(&engine)
}

/// Rechaza una escritura en una conexión bloqueada antes de llegar al driver.
///
/// La UI no es la única guardia: el contrato de seguridad exige que el adaptador lo compruebe.
pub(crate) fn ensure_writable(
    profile: &ConnectionProfile,
    statement: &SqlStatement,
) -> AppResult<()> {
    if profile.read_only().is_locked() && statement.is_write() {
        return Err(DomainError::new(
            "query.read-only",
            "La conexión está en solo lectura: desbloquea la sesión para ejecutar escrituras",
        )
        .with_detail("connection", profile.id().as_str()));
    }
    Ok(())
}

/// Emite `query.started` con las columnas que el motor ya conoce.
pub(crate) fn emit_started(
    ctx: &Ctx,
    columns: &[ColumnMeta],
    kind: StatementKind,
) -> AppResult<()> {
    let payload = serde_json::to_value(query_started_to_dto(columns, kind)).map_err(|error| {
        DomainError::new(
            "query.serialization-failed",
            "No se pudo serializar el arranque de la consulta",
        )
        .with_detail("cause", error.to_string())
    })?;
    ctx.emit(StreamEvent::new(QUERY_STARTED, payload));
    Ok(())
}

/// Emite `query.rows` con un lote y vacía el búfer del adaptador.
pub(crate) fn emit_row_batch(
    ctx: &Ctx,
    index: u32,
    buffer: &mut Vec<Vec<CellValue>>,
) -> AppResult<()> {
    let batch = RowBatch::new(index, std::mem::take(buffer));
    let payload = serde_json::to_value(row_batch_to_dto(&batch)).map_err(|error| {
        DomainError::new(
            "query.serialization-failed",
            "No se pudo serializar un lote de filas",
        )
        .with_detail("cause", error.to_string())
    })?;
    ctx.emit(StreamEvent::new(QUERY_ROWS, payload));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_00_xi_only_implemented_engines_are_announced() {
        assert!(is_implemented(EngineKind::Sqlite));
        assert!(is_implemented(EngineKind::MySql));
        assert!(is_implemented(EngineKind::MariaDb));
        assert!(is_implemented(EngineKind::Redis));
        assert!(is_implemented(EngineKind::Postgres));
        assert!(is_implemented(EngineKind::InfluxDb));
    }
}
