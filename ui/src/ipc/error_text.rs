// SPDX-License-Identifier: GPL-3.0-or-later

//! Texto visible de un error del motor (F-07).
//!
//! El `message` de un `ErrorDto` es genérico («La sentencia tiene un error de sintaxis»); el motivo
//! real del motor viaja en `details`. Todas las vistas componen el texto aquí para que ninguna
//! vuelva a perderlo.

use arka_db_contract::ErrorDto;

use crate::i18n::{t, tf};

/// Mensaje, causa del motor y, si existen, posición, detalle y pista.
pub fn error_text(error: &ErrorDto) -> String {
    let detail = |key: &str| {
        error
            .details
            .get(key)
            .map(|text| text.trim())
            .filter(|text| !text.is_empty())
    };

    let mut text = error.message.trim().to_owned();
    if text.is_empty() {
        text = t("query.failed").to_owned();
    }
    if let Some(cause) = detail("cause").filter(|cause| !text.contains(cause)) {
        text = format!("{}: {cause}", text.trim_end_matches(['.', ':']));
    }
    for (key, label) in [
        ("position", "error.position"),
        ("detail", "error.detail"),
        ("hint", "error.hint"),
    ] {
        if let Some(value) = detail(key).filter(|value| key == "position" || !text.contains(value))
        {
            text.push('\n');
            text.push_str(&tf(label, &[("text", value)]));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(message: &str, details: &[(&str, &str)]) -> ErrorDto {
        let mut error = ErrorDto::new("pg.query-failed", message);
        for (key, value) in details {
            error.details.insert((*key).to_owned(), (*value).to_owned());
        }
        error
    }

    #[test]
    fn f_07_3_engine_cause_is_always_visible() {
        assert_eq!(
            error_text(&error(
                "Falló la consulta",
                &[("cause", "no such table: x")]
            )),
            "Falló la consulta: no such table: x"
        );
    }

    #[test]
    fn f_07_3_position_detail_and_hint_follow_the_cause() {
        let text = error_text(&error(
            "Falló la consulta.",
            &[
                ("cause", "column a does not exist"),
                ("hint", "Quizá quería b"),
                ("detail", "Falta en t"),
                ("position", "8"),
            ],
        ));
        assert_eq!(
            text,
            "Falló la consulta: column a does not exist\nPosición: 8\nDetalle: Falta en t\nPista: Quizá quería b"
        );
    }

    #[test]
    fn f_07_3_repeated_or_empty_causes_are_not_duplicated() {
        assert_eq!(
            error_text(&error("no such table: x", &[("cause", "no such table: x")])),
            "no such table: x"
        );
        assert_eq!(error_text(&error("Error", &[("cause", "  ")])), "Error");
        assert_eq!(error_text(&error("", &[])), "La consulta falló");
    }
}
