// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;

use crate::shared::{AppResult, DomainError, ValueObject};

/// Nombre visible de una conexión: 1..80 caracteres, sin controles.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ConnectionName(String);

impl ConnectionName {
    pub fn new(value: impl Into<String>) -> AppResult<Self> {
        let value = value.into();
        let trimmed = value.trim();

        if trimmed.is_empty() {
            return Err(DomainError::new(
                "connections.invalid-name",
                "El nombre de la conexión no puede estar vacío",
            ));
        }

        if trimmed.chars().count() > 80 {
            return Err(DomainError::new(
                "connections.invalid-name",
                "El nombre de la conexión no puede superar 80 caracteres",
            ));
        }

        if trimmed.chars().any(char::is_control) {
            return Err(DomainError::new(
                "connections.invalid-name",
                "El nombre de la conexión contiene caracteres no válidos",
            ));
        }

        Ok(Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl ValueObject for ConnectionName {
    type Value = String;

    fn value(&self) -> &Self::Value {
        &self.0
    }
}

impl fmt::Display for ConnectionName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_01_1_connection_name_validates_length_and_control_characters() {
        assert_eq!(
            ConnectionName::new("   ").unwrap_err().code(),
            "connections.invalid-name"
        );
        assert_eq!(
            ConnectionName::new("a".repeat(81)).unwrap_err().code(),
            "connections.invalid-name"
        );
        assert!(ConnectionName::new("tienda\nlocal").is_err());
    }

    #[test]
    fn f_01_1_connection_name_trims_surrounding_spaces() {
        let name = ConnectionName::new("  Tienda local  ").expect("nombre válido");

        assert_eq!(name.as_str(), "Tienda local");
        assert_eq!(name.to_string(), "Tienda local");
    }
}
