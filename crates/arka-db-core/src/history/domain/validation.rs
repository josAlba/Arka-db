// SPDX-License-Identifier: GPL-3.0-or-later

//! Validaciones de texto compartidas por el contexto `history`.

use crate::shared::{AppResult, DomainError};

/// Normaliza un texto obligatorio: recorta espacios y rechaza vacío o `\0`.
pub(crate) fn required_text(
    value: &str,
    code: &str,
    message: &str,
    field: &str,
) -> AppResult<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(invalid(code, message, field));
    }
    if trimmed.contains('\0') {
        return Err(invalid(code, message, field));
    }
    Ok(trimmed.to_owned())
}

/// Normaliza un texto opcional: vacío se convierte en `None`; `\0` se rechaza.
pub(crate) fn optional_text(
    value: Option<String>,
    code: &str,
    message: &str,
    field: &str,
) -> AppResult<Option<String>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.contains('\0') {
        return Err(invalid(code, message, field));
    }
    Ok(Some(trimmed.to_owned()))
}

fn invalid(code: &str, message: &str, field: &str) -> DomainError {
    DomainError::new(code, message).with_detail("field", field)
}
