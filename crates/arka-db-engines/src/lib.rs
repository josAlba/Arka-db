// SPDX-License-Identifier: GPL-3.0-or-later

//! Adaptadores de motores de datos.
//!
//! Cada motor se añade como un módulo nuevo que implementa los puertos del núcleo. La UI y el
//! dominio no conocen los drivers.

use arka_db_core::connections::EngineKind;

mod catalog_router;
pub mod mysql;
pub mod redis;
pub mod sqlite;

pub use catalog_router::CatalogReaderRouter;
pub use mysql::MysqlCatalogReader;
pub use redis::RedisCatalogReader;
pub use sqlite::SqliteCatalogReader;

/// Motores con adaptador real disponible en esta build.
pub const IMPLEMENTED_ENGINES: &[EngineKind] = &[
    EngineKind::Sqlite,
    EngineKind::MySql,
    EngineKind::MariaDb,
    EngineKind::Redis,
];

pub fn is_implemented(engine: EngineKind) -> bool {
    IMPLEMENTED_ENGINES.contains(&engine)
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
        assert!(!is_implemented(EngineKind::Postgres));
    }
}
