// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::fmt;

/// Resultado de negocio. Los errores esperados viajan como valor, no como excepción.
pub type AppResult<T> = Result<T, DomainError>;

/// Error de dominio con un código estable y un mensaje para personas.
///
/// El `code` es parte del contrato (`query.cancelled`, `cqrs.unknown-message`…) y no debe cambiar
/// sin actualizar a sus consumidores. Los `details` son pares clave/valor aptos para la UI o los logs,
/// nunca secretos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainError {
    code: String,
    message: String,
    details: BTreeMap<String, String>,
}

impl DomainError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            details: BTreeMap::new(),
        }
    }

    pub fn with_detail(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.details.insert(key.into(), value.into());
        self
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn details(&self) -> &BTreeMap<String, String> {
        &self.details
    }
}

impl fmt::Display for DomainError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for DomainError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_00_xi_domain_error_keeps_a_stable_code_and_details() {
        let error = DomainError::new("query.cancelled", "La consulta se canceló")
            .with_detail("session", "abc");

        assert_eq!(error.code(), "query.cancelled");
        assert_eq!(error.message(), "La consulta se canceló");
        assert_eq!(
            error.details().get("session").map(String::as_str),
            Some("abc")
        );
        assert_eq!(error.to_string(), "La consulta se canceló");
    }
}
