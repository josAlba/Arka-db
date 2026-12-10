// SPDX-License-Identifier: GPL-3.0-or-later

//! Gutter del editor SQL: estado por sentencia en el margen de números (F-07.8).
//!
//! Cada sentencia marca su primera línea con icono y estado; las líneas que la continúan
//! heredan el tono para que el bloque se lea entero. El color nunca va solo: la primera
//! línea lleva siempre el icono.

use arka_db_contract::query::QueryStatementStateDto;

use crate::features::query::model::StatementMark;

/// Estado de una línea del gutter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GutterLine {
    /// Estado de la sentencia que ocupa la línea, si la hay.
    pub state: Option<QueryStatementStateDto>,
    /// `true` en la primera línea con texto de la sentencia: ahí va el icono.
    pub starts: bool,
}

/// Prioridad visual cuando dos sentencias comparten línea: el error manda.
fn priority(state: QueryStatementStateDto) -> u8 {
    match state {
        QueryStatementStateDto::Error => 5,
        QueryStatementStateDto::Running => 4,
        QueryStatementStateDto::Cancelled => 3,
        QueryStatementStateDto::Ok => 2,
        QueryStatementStateDto::Skipped => 1,
        QueryStatementStateDto::Pending => 0,
    }
}

/// Calcula el estado de cada línea del texto a partir de las marcas UTF-16 de las sentencias.
///
/// Devuelve exactamente una entrada por línea (`\n` + 1). Los espacios iniciales de una
/// sentencia no cuentan: el icono va en la línea donde empieza su texto.
pub fn line_states(text: &str, marks: &[StatementMark]) -> Vec<GutterLine> {
    // Línea de cada unidad UTF-16 y si la unidad es espacio en blanco.
    let mut units: Vec<(usize, bool)> = Vec::with_capacity(text.len());
    let mut line = 0;
    for character in text.chars() {
        for _ in 0..character.len_utf16() {
            units.push((line, character.is_whitespace()));
        }
        if character == '\n' {
            line += 1;
        }
    }
    let mut lines = vec![GutterLine::default(); line + 1];

    for mark in marks {
        let end = mark.end.min(units.len());
        let Some(first) = (mark.start..end).find(|index| !units[*index].1) else {
            continue;
        };
        // La última unidad con texto fija la última línea del bloque.
        let last = (first..end)
            .rev()
            .find(|index| !units[*index].1)
            .unwrap_or(first);
        let (first_line, last_line) = (units[first].0, units[last].0);

        for (index, entry) in lines
            .iter_mut()
            .enumerate()
            .take(last_line + 1)
            .skip(first_line)
        {
            let stronger = entry
                .state
                .is_none_or(|current| priority(mark.state) >= priority(current));
            if stronger {
                entry.state = Some(mark.state);
            }
            if index == first_line && stronger {
                entry.starts = true;
            }
        }
    }
    lines
}

/// Clase CSS del número de línea según su estado.
pub fn line_class(line: GutterLine) -> String {
    match line.state {
        None => "sql-gutter__line".to_owned(),
        Some(state) => {
            let tone = match state {
                QueryStatementStateDto::Pending => "pending",
                QueryStatementStateDto::Running => "running",
                QueryStatementStateDto::Ok => "ok",
                QueryStatementStateDto::Error => "error",
                QueryStatementStateDto::Skipped => "skipped",
                QueryStatementStateDto::Cancelled => "cancelled",
            };
            let starts = if line.starts {
                " sql-gutter__line--start"
            } else {
                ""
            };
            format!("sql-gutter__line sql-gutter__line--{tone}{starts}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(start: usize, end: usize, state: QueryStatementStateDto) -> StatementMark {
        StatementMark { start, end, state }
    }

    #[test]
    fn f_07_8_gutter_has_one_entry_per_line_without_marks() {
        let lines = line_states("select 1;\nselect 2;\n", &[]);
        assert_eq!(lines.len(), 3);
        assert!(lines
            .iter()
            .all(|line| line.state.is_none() && !line.starts));
    }

    #[test]
    fn f_07_8_gutter_marks_the_first_text_line_and_continues_the_block() {
        // Sentencia 1 en la línea 0; sentencia 2 empieza tras un salto y ocupa líneas 2–3.
        let sql = "select 1;\n\nupdate t\nset a = 1;";
        let second_start = sql.find("\n\nupdate").unwrap();
        let lines = line_states(
            sql,
            &[
                mark(0, 9, QueryStatementStateDto::Ok),
                mark(second_start, sql.len(), QueryStatementStateDto::Error),
            ],
        );

        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].state, Some(QueryStatementStateDto::Ok));
        assert!(lines[0].starts);
        // La línea en blanco no pertenece visualmente a ninguna sentencia.
        assert_eq!(lines[1].state, None);
        assert_eq!(lines[2].state, Some(QueryStatementStateDto::Error));
        assert!(lines[2].starts);
        assert_eq!(lines[3].state, Some(QueryStatementStateDto::Error));
        assert!(!lines[3].starts);
    }

    #[test]
    fn f_07_8_gutter_prefers_the_error_when_statements_share_a_line() {
        let sql = "select 1; select x;";
        let lines = line_states(
            sql,
            &[
                mark(0, 9, QueryStatementStateDto::Ok),
                mark(9, sql.len(), QueryStatementStateDto::Error),
            ],
        );
        assert_eq!(lines[0].state, Some(QueryStatementStateDto::Error));
        assert!(lines[0].starts);
    }

    #[test]
    fn f_07_8_gutter_counts_utf16_units_and_ignores_out_of_range_marks() {
        // «é» ocupa una unidad UTF-16; el emoji ocupa dos.
        let sql = "select 'é😀';\nselect 2;";
        let second = sql
            .encode_utf16()
            .position(|unit| unit == u16::from(b'\n'))
            .unwrap();
        let total = sql.encode_utf16().count();
        let lines = line_states(
            sql,
            &[
                mark(second, total, QueryStatementStateDto::Running),
                mark(total + 5, total + 9, QueryStatementStateDto::Ok),
            ],
        );
        assert_eq!(lines[0].state, None);
        assert_eq!(lines[1].state, Some(QueryStatementStateDto::Running));
        assert!(lines[1].starts);
    }

    #[test]
    fn f_07_8_gutter_class_never_depends_only_on_color() {
        let start = GutterLine {
            state: Some(QueryStatementStateDto::Error),
            starts: true,
        };
        assert_eq!(
            line_class(start),
            "sql-gutter__line sql-gutter__line--error sql-gutter__line--start"
        );
        assert_eq!(line_class(GutterLine::default()), "sql-gutter__line");
    }
}
