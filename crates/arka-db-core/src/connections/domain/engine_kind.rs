// SPDX-License-Identifier: GPL-3.0-or-later

/// Motor de base de datos soportado por un perfil de conexión.
///
/// Un adaptador se registra por `EngineKind`; añadir un motor no modifica el dominio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EngineKind {
    Postgres,
    MySql,
    MariaDb,
    Sqlite,
    Redis,
    SqlServer,
    MongoDb,
    InfluxDb,
}

impl EngineKind {
    pub fn default_port(self) -> Option<u16> {
        match self {
            Self::Postgres => Some(5432),
            Self::MySql | Self::MariaDb => Some(3306),
            Self::Sqlite => None,
            Self::Redis => Some(6379),
            Self::SqlServer => Some(1433),
            Self::MongoDb => Some(27017),
            Self::InfluxDb => Some(8086),
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Postgres => "PostgreSQL",
            Self::MySql => "MySQL",
            Self::MariaDb => "MariaDB",
            Self::Sqlite => "SQLite",
            Self::Redis => "Redis",
            Self::SqlServer => "SQL Server",
            Self::MongoDb => "MongoDB",
            Self::InfluxDb => "InfluxDB",
        }
    }

    pub fn is_embedded(self) -> bool {
        matches!(self, Self::Sqlite)
    }

    /// Motores con integración prevista para el MVP actual.
    pub fn is_in_mvp(self) -> bool {
        matches!(
            self,
            Self::Postgres
                | Self::MySql
                | Self::MariaDb
                | Self::Sqlite
                | Self::Redis
                | Self::InfluxDb
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_01_1_engine_kind_exposes_default_ports_and_names() {
        assert_eq!(EngineKind::Postgres.default_port(), Some(5432));
        assert_eq!(EngineKind::MySql.default_port(), Some(3306));
        assert_eq!(EngineKind::MariaDb.default_port(), Some(3306));
        assert_eq!(EngineKind::Redis.default_port(), Some(6379));
        assert_eq!(EngineKind::SqlServer.default_port(), Some(1433));
        assert_eq!(EngineKind::MongoDb.default_port(), Some(27017));
        assert_eq!(EngineKind::Sqlite.default_port(), None);
        assert_eq!(EngineKind::Postgres.display_name(), "PostgreSQL");
    }

    #[test]
    fn f_01_1_engine_kind_distinguishes_embedded_and_mvp() {
        assert!(EngineKind::Sqlite.is_embedded());
        assert!(!EngineKind::Postgres.is_embedded());
        assert!(EngineKind::Postgres.is_in_mvp());
        assert!(EngineKind::Sqlite.is_in_mvp());
        assert!(EngineKind::Redis.is_in_mvp());
    }
}
