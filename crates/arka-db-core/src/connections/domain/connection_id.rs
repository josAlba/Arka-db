// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;

use crate::shared::{AppResult, DomainError, ValueObject};

/// Identificador estable de una conexión. No se reutiliza aunque se borre el perfil.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ConnectionId(String);

impl ConnectionId {
    pub fn new(value: impl Into<String>) -> AppResult<Self> {
        let value = value.into();

        if value.trim().is_empty() {
            return Err(DomainError::new(
                "connections.invalid-id",
                "El identificador de conexión no puede estar vacío",
            ));
        }

        if value.contains('\0') {
            return Err(DomainError::new(
                "connections.invalid-id",
                "El identificador de conexión contiene un carácter no válido",
            ));
        }

        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl ValueObject for ConnectionId {
    type Value = String;

    fn value(&self) -> &Self::Value {
        &self.0
    }
}

impl fmt::Display for ConnectionId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_01_1_connection_id_rejects_empty_and_nul() {
        assert_eq!(
            ConnectionId::new("   ").map_err(|error| error.code().to_owned()),
            Err("connections.invalid-id".to_owned())
        );
        assert!(ConnectionId::new("abc\0def").is_err());
    }

    #[test]
    fn f_01_1_connection_id_keeps_its_value() {
        let id = ConnectionId::new("local-shop").expect("id válido");

        assert_eq!(id.as_str(), "local-shop");
        assert_eq!(id.to_string(), "local-shop");
        assert_eq!(id.value(), "local-shop");
    }
}
