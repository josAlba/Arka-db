// SPDX-License-Identifier: GPL-3.0-or-later

//! Mapeo compartido de errores SQLite a códigos estables (F-07, #56).
//!
//! `query` y `data` usan la misma tabla: un bloqueo es siempre `sqlite.busy` y una violación de
//! restricción, `sqlite.constraint-violation`, venga de la consola SQL o del grid de datos. Cada
//! superficie solo decide el código genérico para el resto de fallos.

use arka_db_core::shared::DomainError;
use rusqlite::ErrorCode;

/// Traduce un error de `rusqlite`. `fallback` es el `(código, mensaje)` de la superficie.
pub(super) fn sqlite_domain_error(
    error: &rusqlite::Error,
    fallback: (&'static str, &'static str),
) -> DomainError {
    let (code, message) = match error.sqlite_error_code() {
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => (
            "sqlite.busy",
            "La base de datos SQLite está bloqueada por otra operación",
        ),
        Some(ErrorCode::ConstraintViolation) => (
            "sqlite.constraint-violation",
            "El cambio viola una restricción de la tabla",
        ),
        _ => fallback,
    };
    DomainError::new(code, message).with_detail("cause", error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    use rusqlite::ffi;

    const FALLBACK: (&str, &str) = (
        "sqlite.query-failed",
        "No se pudo ejecutar la consulta SQLite",
    );

    fn failure(code: i32) -> rusqlite::Error {
        rusqlite::Error::SqliteFailure(ffi::Error::new(code), Some("detalle".to_owned()))
    }

    #[test]
    fn f_07_3_busy_and_locked_map_to_sqlite_busy() {
        for code in [ffi::SQLITE_BUSY, ffi::SQLITE_LOCKED] {
            let error = sqlite_domain_error(&failure(code), FALLBACK);
            assert_eq!(error.code(), "sqlite.busy");
            assert!(error.details().contains_key("cause"));
        }
    }

    #[test]
    fn f_07_3_constraint_violations_map_to_a_stable_code() {
        let error = sqlite_domain_error(&failure(ffi::SQLITE_CONSTRAINT), FALLBACK);
        assert_eq!(error.code(), "sqlite.constraint-violation");
    }

    #[test]
    fn f_07_3_other_errors_use_the_surface_fallback() {
        let error = sqlite_domain_error(&failure(ffi::SQLITE_ERROR), FALLBACK);
        assert_eq!(error.code(), "sqlite.query-failed");
        assert_eq!(error.message(), "No se pudo ejecutar la consulta SQLite");
    }
}
