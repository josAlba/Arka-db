// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;

use crate::shared::{AppResult, DomainError, ValueObject};

/// Ruta local de un archivo SQLite. El dominio valida el valor; abrir el archivo es del adaptador.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SqlitePath(String);

impl SqlitePath {
    pub fn new(value: impl Into<String>) -> AppResult<Self> {
        let value = value.into();
        let trimmed = value.trim();

        if trimmed.is_empty() {
            return Err(DomainError::new(
                "connections.invalid-path",
                "La ruta de SQLite no puede estar vacía",
            ));
        }

        if trimmed.contains('\0') {
            return Err(DomainError::new(
                "connections.invalid-path",
                "La ruta de SQLite contiene un carácter no válido",
            ));
        }

        if trimmed.chars().count() > 4096 {
            return Err(DomainError::new(
                "connections.invalid-path",
                "La ruta de SQLite es demasiado larga",
            ));
        }

        Ok(Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl ValueObject for SqlitePath {
    type Value = String;

    fn value(&self) -> &Self::Value {
        &self.0
    }
}

impl fmt::Display for SqlitePath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_01_1_sqlite_path_rejects_empty_and_nul() {
        assert_eq!(
            SqlitePath::new("  ").unwrap_err().code(),
            "connections.invalid-path"
        );
        assert!(SqlitePath::new("/tmp/shop\0.db").is_err());
    }

    #[test]
    fn f_01_1_sqlite_path_keeps_a_trimmed_local_path() {
        let path = SqlitePath::new("  /tmp/shop.db  ").expect("ruta válida");

        assert_eq!(path.as_str(), "/tmp/shop.db");
    }
}
