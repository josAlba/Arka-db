// SPDX-License-Identifier: GPL-3.0-or-later

use crate::shared::{AppResult, DomainError};

/// Etiqueta personalizada de entorno (F-01.3).
///
/// Se muestra como insignia, pero no cambia la semántica de solo lectura: eso depende del
/// [`super::Environment`]. Se recorta y admite hasta 32 caracteres imprimibles.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EnvironmentLabel(String);

impl EnvironmentLabel {
    pub fn new(label: impl Into<String>) -> AppResult<Self> {
        let trimmed = label.into().trim().to_owned();
        let length = trimmed.chars().count();
        let valid = (1..=32).contains(&length) && !trimmed.chars().any(char::is_control);
        if !valid {
            return Err(DomainError::new(
                "connections.invalid-environment-label",
                "La etiqueta de entorno debe tener entre 1 y 32 caracteres y no incluir controles",
            ));
        }
        Ok(Self(trimmed))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_01_3_environment_label_trims_and_keeps_unicode() {
        let label = EnvironmentLabel::new("  Preproducción  ").expect("etiqueta válida");

        assert_eq!(label.as_str(), "Preproducción");
    }

    #[test]
    fn f_01_3_environment_label_accepts_the_boundary_length() {
        assert!(EnvironmentLabel::new("a".repeat(32)).is_ok());
        assert!(EnvironmentLabel::new("a".repeat(33)).is_err());
    }

    #[test]
    fn f_01_3_environment_label_rejects_empty_and_control_characters() {
        for invalid in ["", "   ", "QA\nPROD", "tab\tlabel"] {
            let error = EnvironmentLabel::new(invalid).expect_err("etiqueta inválida");
            assert_eq!(error.code(), "connections.invalid-environment-label");
        }
    }
}
