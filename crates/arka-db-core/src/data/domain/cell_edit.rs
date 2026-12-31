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

/// Celda leída del motor tal como se puede devolver en un [`CellEdit`].
///
/// SQLite guarda cualquier texto en una columna `DATE` o `DECIMAL`: si el contenido no encaja
/// con la etiqueta se trata como texto, y así vuelve intacto como clave u original.
pub fn cell_as_read(value: CellValue) -> CellValue {
    if validate_value(&value).is_ok() {
        return value;
    }
    match value {
        CellValue::Decimal(text)
        | CellValue::Date(text)
        | CellValue::Time(text)
        | CellValue::Timestamp(text)
        | CellValue::Json(text) => CellValue::Text(text),
        other => other,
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
    // `numeric` de PostgreSQL guarda también estos valores.
    if matches!(text, "NaN" | "Infinity" | "-Infinity") {
        return true;
    }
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
    if is_infinity(text) || is_date(text.strip_suffix(" BC").unwrap_or(text)) {
        Ok(())
    } else {
        Err(DomainError::new(
            "data.invalid-value",
            "La fecha debe usar el formato AAAA-MM-DD",
        ))
    }
}

/// Valores que PostgreSQL guarda en fechas y timestamps además del calendario.
fn is_infinity(text: &str) -> bool {
    matches!(text, "infinity" | "-infinity")
}

/// `AAAA-MM-DD`; el año puede tener hasta seis cifras (`12026-01-01`).
fn is_date(text: &str) -> bool {
    let mut parts = text.split('-');
    let (Some(year), Some(month), Some(day), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    (4..=6).contains(&year.len())
        && all_digits(year)
        && two_digits(month, 12)
        && two_digits(day, 31)
}

fn all_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn two_digits(text: &str, max: u8) -> bool {
    text.len() == 2 && all_digits(text) && text.parse::<u8>().is_ok_and(|value| value <= max)
}

/// Hora o duración: `TIME` de MySQL admite signo y hasta 838 horas; `timetz`, un desfase.
fn require_time(text: &str, subject: &'static str) -> AppResult<()> {
    let (clock, _) = split_offset(text).ok_or_else(|| invalid_time(subject))?;
    let clock = clock.strip_prefix('-').unwrap_or(clock);
    if is_clock(clock, 838) {
        Ok(())
    } else {
        Err(invalid_time(subject))
    }
}

fn is_clock(text: &str, max_hours: u16) -> bool {
    let mut parts = text.split(':');
    let (Some(hours), Some(minutes), Some(seconds), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let (seconds, fraction) = seconds.split_once('.').unwrap_or((seconds, "0"));
    (2..=3).contains(&hours.len())
        && all_digits(hours)
        && hours.parse::<u16>().is_ok_and(|value| value <= max_hours)
        && two_digits(minutes, 59)
        && two_digits(seconds, 59)
        && all_digits(fraction)
}

/// Separa el desfase horario final (`Z`, `+02`, `+0530`, `-03:30`, `+01:02:03`) de una hora y
/// lo devuelve como `±HH:MM[:SS]`. `None` si hay algo tras la hora que no es un desfase.
pub fn split_offset(text: &str) -> Option<(&str, Option<String>)> {
    if let Some(clock) = text.strip_suffix(['Z', 'z']) {
        return Some((clock.trim_end(), Some("+00:00".to_owned())));
    }
    // El signo del principio es el de una duración, no un desfase; en un timestamp los guiones
    // de la fecha van antes de la hora.
    let clock_start = text.find(':').unwrap_or(text.len());
    let Some(index) = text[clock_start..].find(['+', '-']) else {
        return Some((text, None));
    };
    let (clock, offset) = text.split_at(clock_start + index);
    let sign = &offset[..1];
    let digits = offset[1..].replace(':', "");
    if !all_digits(&digits) || !matches!(digits.len(), 2 | 4 | 6) {
        return None;
    }
    let pairs: Vec<&str> = (0..digits.len())
        .step_by(2)
        .map(|start| &digits[start..start + 2])
        .collect();
    if !two_digits(pairs[0], 15) || !pairs[1..].iter().all(|pair| two_digits(pair, 59)) {
        return None;
    }
    let minutes = pairs.get(1).copied().unwrap_or("00");
    let seconds = pairs.get(2).map(|value| format!(":{value}"));
    Some((
        clock.trim_end(),
        Some(format!(
            "{sign}{}:{minutes}{}",
            pairs[0],
            seconds.unwrap_or_default()
        )),
    ))
}

fn require_timestamp(text: &str) -> AppResult<()> {
    if is_infinity(text) {
        return Ok(());
    }
    let text = text.strip_suffix(" BC").unwrap_or(text);
    let Some((date, time)) = text.split_once(['T', ' ']) else {
        return Err(DomainError::new(
            "data.invalid-value",
            "El timestamp debe incluir fecha y hora",
        ));
    };
    require_date(date)?;
    match split_offset(time) {
        Some((clock, _)) if is_clock(clock, 23) => Ok(()),
        _ => Err(invalid_time("hora del timestamp")),
    }
}

fn invalid_time(subject: &'static str) -> DomainError {
    DomainError::new(
        "data.invalid-value",
        format!("La {subject} debe usar el formato HH:MM:SS"),
    )
}

fn is_hex_literal(text: &str) -> bool {
    // `0x` es el binario vacío.
    let hex = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => hex,
        None if text.is_empty() => return false,
        None => text,
    };
    hex.chars().all(|character| character.is_ascii_hexdigit())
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
    #[test]
    fn f_08_4_values_read_from_an_engine_are_valid_edits() {
        let accepted = [
            CellValue::Timestamp("2026-12-31 16:46:57.951717+00".to_owned()),
            CellValue::Timestamp("2026-12-31T16:46:57Z".to_owned()),
            CellValue::Timestamp("2026-12-31 16:46:57 -03:30".to_owned()),
            CellValue::Timestamp("0044-03-15 12:00:00+00 BC".to_owned()),
            CellValue::Timestamp("-infinity".to_owned()),
            CellValue::Date("infinity".to_owned()),
            CellValue::Date("12026-01-01".to_owned()),
            CellValue::Time("10:11:12.5+05:30".to_owned()),
            CellValue::Time("24:00:00".to_owned()),
            CellValue::Time("-12:30:00.000000".to_owned()),
            CellValue::Time("838:59:59".to_owned()),
            CellValue::Decimal("NaN".to_owned()),
            CellValue::Decimal("-Infinity".to_owned()),
            CellValue::Bytes("0x".to_owned()),
        ];
        for value in accepted {
            assert!(CellEdit::new("c", value.clone()).is_ok(), "{value:?}");
        }
        let rejected = [
            CellValue::Timestamp("2026-12-31 16:46:57+99".to_owned()),
            CellValue::Timestamp("2026-12-31 16:46:57 Madrid".to_owned()),
            CellValue::Timestamp("2026-12-31 25:00:00".to_owned()),
            CellValue::Timestamp("2026-12-31 10:00:00é".to_owned()),
            CellValue::Date("2026-13-01".to_owned()),
            CellValue::Time("839:00:00".to_owned()),
            CellValue::Bytes(String::new()),
        ];
        for value in rejected {
            assert!(CellEdit::new("c", value.clone()).is_err(), "{value:?}");
        }
    }

    #[test]
    fn f_08_4_text_that_does_not_match_its_column_is_read_as_text() {
        assert_eq!(
            cell_as_read(CellValue::Date("31/12/2026".to_owned())),
            CellValue::Text("31/12/2026".to_owned())
        );
        let date = CellValue::Date("2026-12-31".to_owned());
        assert_eq!(cell_as_read(date.clone()), date);
    }

    #[test]
    fn f_08_2_offsets_are_normalized() {
        let offset = |text| split_offset(text).expect("hora").1;
        assert_eq!(offset("10:00:00Z").as_deref(), Some("+00:00"));
        assert_eq!(offset("10:00:00+0530").as_deref(), Some("+05:30"));
        assert_eq!(offset("2026-12-31 10:00:00-03").as_deref(), Some("-03:00"));
        assert_eq!(offset("-10:00:00"), None);
    }
}
