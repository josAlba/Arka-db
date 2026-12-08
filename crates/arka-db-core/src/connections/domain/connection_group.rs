// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;

use crate::shared::{AppResult, DomainError, ValueObject};

/// Grupo visible al que pertenece una conexión: 1..40 caracteres, sin controles.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ConnectionGroup(String);

impl ConnectionGroup {
    pub fn new(value: impl Into<String>) -> AppResult<Self> {
        let value = value.into();
        let trimmed = value.trim();

        if trimmed.is_empty() {
            return Err(DomainError::new(
                "connections.invalid-group",
                "El grupo no puede estar vacío",
            ));
        }

        if trimmed.chars().count() > 40 {
            return Err(DomainError::new(
                "connections.invalid-group",
                "El grupo no puede superar 40 caracteres",
            ));
        }

        if trimmed.chars().any(char::is_control) {
            return Err(DomainError::new(
                "connections.invalid-group",
                "El grupo contiene caracteres no válidos",
            ));
        }

        Ok(Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ConnectionGroup {
    type Error = DomainError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl ValueObject for ConnectionGroup {
    type Value = String;

    fn value(&self) -> &Self::Value {
        &self.0
    }
}

impl fmt::Display for ConnectionGroup {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_01_3_connection_group_trims_and_accepts_a_valid_name() {
        let group = ConnectionGroup::new("  Cliente X  ").expect("grupo válido");

        assert_eq!(group.as_str(), "Cliente X");
        assert_eq!(group.to_string(), "Cliente X");
        assert_eq!(group.value(), "Cliente X");
        assert_eq!(
            ConnectionGroup::try_from("Local".to_owned())
                .expect("try_from")
                .as_str(),
            "Local"
        );
    }

    #[test]
    fn f_01_3_connection_group_rejects_blank_long_and_control_values() {
        for value in ["   ".to_owned(), "a".repeat(41), "Cliente\nX".to_owned()] {
            assert_eq!(
                ConnectionGroup::new(value).unwrap_err().code(),
                "connections.invalid-group"
            );
        }
    }
}
