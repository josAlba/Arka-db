// SPDX-License-Identifier: GPL-3.0-or-later

//! Un cambio de celda con destino a una columna concreta (F-08.2).

use crate::query::CellValue;
use crate::shared::{AppResult, DomainError};

/// Columna y valor nuevo. La columna se valida como identificador y el valor debe ser
/// coherente con el tipo que representa (decimal, fecha, binario…).
#[derive(Debug, Clone, PartialEq)]
pub struct CellEdit {
    column: String,
    value: CellValue,
}

impl CellEdit {
    pub fn new(column: impl Into<String>, value: CellValue) -> AppResult<Self> {
        let column = column.into();
        let column = column.trim();

        if column.is_empty() {
            return Err(DomainError::new(
                "data.invalid-column",
                "La columna del cambio no puede estar vacía",
            ));
        }
        if column.contains('\0') {
            return Err(DomainError::new(
                "data.invalid-column",
                "La columna del cambio contiene un carácter no válido",
            ));
        }

        validate_value(&value)?;

        Ok(Self {
            column: column.to_owned(),
            value,
        })
    }

    pub fn column(&self) -> &str {
        &self.column
    }

    pub fn value(&self) -> &CellValue {
        &self.value
    }
}

/// Comprueba que el contenido de un valor tipado es coherente con su etiqueta.
///
/// No conoce el tipo de la columna de destino (eso lo valida el adaptador contra el catálogo);
/// aquí solo se rechaza un valor que no puede representar lo que dice representar.
fn validate_value(value: &CellValue) -> AppResult<()> {
    match value {
        CellValue::Decimal(text) if !is_decimal_literal(text) => Err(DomainError::new(
            "data.invalid-value",
            "El valor decimal no tiene un formato válido",
        )),
        CellValue::Date(text) => require_date(text),
        CellValue::Time(text) => require_time(text, "hora"),
        CellValue::Timestamp(text) => require_timestamp(text),
        CellValue::Bytes(text) if !is_hex_literal(text) => Err(DomainError::new(
            "data.invalid-value",
            "El valor binario debe ser hexadecimal (0x…)",
        )),
        CellValue::Json(text) if text.trim().is_empty() => Err(DomainError::new(
            "data.invalid-value",
            "El valor JSON no puede estar vacío",
        )),
        CellValue::Text(text) | CellValue::Bytes(text) if text.contains('\0') => {
            Err(DomainError::new(
                "data.invalid-value",
                "El valor contiene un carácter nulo no permitido",
            ))
        }
        _ => Ok(()),
    }
}

fn is_decimal_literal(text: &str) -> bool {
    let text = text.trim();
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return false;
    }

    let mut index = 0usize;
    if matches!(bytes[0], b'+' | b'-') {
        index = 1;
    }

    let mut digits = 0usize;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
        digits += 1;
    }
    if index < bytes.len() && bytes[index] == b'.' {
        index += 1;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return false;
    }

    if index < bytes.len() && matches!(bytes[index], b'e' | b'E') {
        index += 1;
        if index < bytes.len() && matches!(bytes[index], b'+' | b'-') {
            index += 1;
        }
        let exponent_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == exponent_start {
            return false;
        }
    }

    index == bytes.len()
}

fn require_date(text: &str) -> AppResult<()> {
    let bytes = text.as_bytes();
    let valid = bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| matches!(index, 4 | 7) || byte.is_ascii_digit());
    if valid {
        Ok(())
    } else {
        Err(DomainError::new(
            "data.invalid-value",
            "La fecha debe usar el formato AAAA-MM-DD",
        ))
    }
}

fn require_time(text: &str, subject: &'static str) -> AppResult<()> {
    let mut parts = text.split(':');
    let (Some(hours), Some(minutes), Some(seconds), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(invalid_time(subject));
    };

    let (seconds, fraction) = seconds
        .split_once('.')
        .map_or((seconds, ""), |(seconds, fraction)| (seconds, fraction));
    let valid_fraction = fraction.chars().all(|character| character.is_ascii_digit());
    let valid = hours.len() == 2
        && minutes.len() == 2
        && seconds.len() == 2
        && hours.chars().all(|character| character.is_ascii_digit())
        && minutes.chars().all(|character| character.is_ascii_digit())
        && seconds.chars().all(|character| character.is_ascii_digit())
        && hours.parse::<u8>().is_ok_and(|value| value <= 23)
        && minutes.parse::<u8>().is_ok_and(|value| value <= 59)
        && seconds.parse::<u8>().is_ok_and(|value| value <= 59)
        && valid_fraction;
    if valid {
        Ok(())
    } else {
        Err(invalid_time(subject))
    }
}

fn require_timestamp(text: &str) -> AppResult<()> {
    let Some((date, time)) = text.split_once(['T', ' ']) else {
        return Err(DomainError::new(
            "data.invalid-value",
            "El timestamp debe incluir fecha y hora",
        ));
    };
    require_date(date)?;
    require_time(time, "timestamp")
}

fn invalid_time(subject: &'static str) -> DomainError {
    DomainError::new(
        "data.invalid-value",
        format!("La {subject} debe usar el formato HH:MM:SS"),
    )
}

fn is_hex_literal(text: &str) -> bool {
    let hex = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    !hex.is_empty() && hex.chars().all(|character| character.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_08_2_cell_edit_rejects_empty_columns_and_keeps_values() {
        assert_eq!(
            CellEdit::new("  ", CellValue::Null)
                .expect_err("columna vacía")
                .code(),
            "data.invalid-column"
        );
        assert_eq!(
            CellEdit::new("a\0b", CellValue::Null)
                .expect_err("nul")
                .code(),
            "data.invalid-column"
        );

        let edit = CellEdit::new(" name ", CellValue::Text("Ana".to_owned())).expect("cambio");
        assert_eq!(edit.column(), "name");
        assert_eq!(edit.value(), &CellValue::Text("Ana".to_owned()));
    }

    #[test]
    fn f_08_2_cell_edit_validates_value_shape() {
        for value in [
            CellValue::Decimal("no-es-numero".to_owned()),
            CellValue::Date("2026/12/09".to_owned()),
            CellValue::Time("25:99:00".to_owned()),
            CellValue::Timestamp("sin hora".to_owned()),
            CellValue::Bytes("zz".to_owned()),
            CellValue::Json("  ".to_owned()),
        ] {
            assert_eq!(
                CellEdit::new("value", value)
                    .expect_err("valor inválido")
                    .code(),
                "data.invalid-value"
            );
        }

        assert!(CellEdit::new("n", CellValue::Decimal("-12.50".to_owned())).is_ok());
        assert!(CellEdit::new("d", CellValue::Date("2026-12-09".to_owned())).is_ok());
        assert!(CellEdit::new("t", CellValue::Timestamp("2026-12-09T10:11:12".to_owned())).is_ok());
        assert!(CellEdit::new("b", CellValue::Bytes("0xdeadbeef".to_owned())).is_ok());
    }
}
