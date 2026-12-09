// SPDX-License-Identifier: GPL-3.0-or-later

/// Alcance de un dump.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DumpScope {
    Database,
    Schema,
    Tables,
}

/// Contenido del dump.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DumpContent {
    Schema,
    Data,
    SchemaAndData,
}

/// Formato del artefacto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DumpFormat {
    /// SQL plano (`psql`, `mysql` o SQL generado).
    Sql,
    /// Formato `custom` de PostgreSQL (`pg_restore`).
    PostgresCustom,
    /// Archivo SQLite completo.
    SqliteFile,
}

impl DumpFormat {
    /// Extensiones aceptadas para este formato (siempre en minúsculas).
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Sql => &["sql"],
            Self::PostgresCustom => &["dump", "backup", "custom"],
            Self::SqliteFile => &["sqlite", "sqlite3", "db"],
        }
    }

    /// Extensión que usa el dominio para nombrar copias previas.
    pub fn default_extension(self) -> &'static str {
        match self {
            Self::Sql => "sql",
            Self::PostgresCustom => "dump",
            Self::SqliteFile => "sqlite",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Sql => "sql",
            Self::PostgresCustom => "postgres-custom",
            Self::SqliteFile => "sqlite-file",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_18_1_formats_declare_the_extensions_they_accept() {
        assert_eq!(DumpFormat::Sql.extensions(), &["sql"]);
        assert!(DumpFormat::PostgresCustom.extensions().contains(&"dump"));
        assert!(DumpFormat::SqliteFile.extensions().contains(&"sqlite3"));
        assert_eq!(DumpFormat::PostgresCustom.default_extension(), "dump");
    }
}
