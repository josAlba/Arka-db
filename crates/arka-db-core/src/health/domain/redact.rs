// SPDX-License-Identifier: GPL-3.0-or-later

//! Redacción de SQL para salud y consultas del motor (F-15.2, ADR-0014).
//!
//! No tiene algoritmo propio (#45): delega en [`crate::shared::redact_secrets`], la única
//! implementación de redacción, para que historial, auditoría, salud y consultas oculten lo mismo.
//! La batería de casos vive junto a esa utilidad.

use crate::shared::redact_secrets;

/// Devuelve el SQL con literales y datos sensibles sustituidos por marcadores.
pub fn redact_sql(text: &str) -> String {
    redact_secrets(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La superficie de salud redacta exactamente como historial y auditoría.
    #[test]
    fn f_15_2_health_redaction_matches_the_shared_redaction() {
        for text in [
            "SELECT * FROM users WHERE name = 'Ana' AND id = 123456",
            "postgresql://arka:secreto@db:5432/shop?password=secreto token=abc123",
            "SELECT 'O''Brien', $tag$secreto$tag$, E'foo\\'bar'",
            "password=token=abc123 secret=xyz",
            "",
        ] {
            assert_eq!(redact_sql(text), redact_secrets(text), "{text}");
        }
    }
}
