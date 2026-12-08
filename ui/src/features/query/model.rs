// SPDX-License-Identifier: GPL-3.0-or-later

//! Lógica pura del editor y del grid: detección conservadora de SQL destructivo y formato de
//! celdas. No conoce Tauri, la red ni el motor.

use arka_db_contract::query::CellValueDto;

/// Filas que se pintan como máximo en el grid; el resto solo vive en memoria.
pub const MAX_RENDERED_ROWS: usize = 500;

/// Sentencias que pueden destruir datos. La detección es conservadora: ante la duda, `true`.
///
/// Se eliminan comentarios y literales de cadena antes de tokenizar para no confundir su
/// contenido con SQL ejecutable. En cambio, un identificador que se llame como una palabra clave
/// puede dar un falso positivo, lo que solo cuesta una confirmación extra.
pub fn is_destructive(sql: &str) -> bool {
    scrub(sql).split(';').any(statement_is_destructive)
}

fn statement_is_destructive(statement: &str) -> bool {
    let words: Vec<String> = statement
        .split(|character: char| !(character.is_alphanumeric() || character == '_'))
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();

    if words.is_empty() {
        return false;
    }

    let definitely_destructive = words.iter().any(|word| {
        matches!(
            word.as_str(),
            "drop" | "truncate" | "alter" | "flushall" | "flushdb"
        )
    });
    if definitely_destructive {
        return true;
    }

    // `DELETE`/`UPDATE` sin `WHERE` afectan a toda la tabla.
    let writes_whole_table = words
        .iter()
        .any(|word| word == "delete" || word == "update");
    writes_whole_table && !words.iter().any(|word| word == "where")
}

/// Quita comentarios y el contenido de literales para no confundirlos con sentencias.
fn scrub(sql: &str) -> String {
    let mut clean = String::with_capacity(sql.len());
    let mut characters = sql.chars().peekable();

    while let Some(character) = characters.next() {
        match character {
            '\'' | '"' | '`' => {
                clean.push(' ');
                while let Some(inner) = characters.next() {
                    if inner == character {
                        // Comilla escapada por duplicación (`''`, `""`, ``` `` ```).
                        if characters.peek() == Some(&character) {
                            characters.next();
                        } else {
                            break;
                        }
                    }
                }
            }
            '-' if characters.peek() == Some(&'-') => {
                characters.next();
                for inner in characters.by_ref() {
                    if inner == '\n' {
                        clean.push('\n');
                        break;
                    }
                }
            }
            '/' if characters.peek() == Some(&'*') => {
                characters.next();
                let mut previous = '\0';
                for inner in characters.by_ref() {
                    if previous == '*' && inner == '/' {
                        break;
                    }
                    previous = inner;
                }
            }
            _ => clean.push(character),
        }
    }

    clean
}

/// Texto visible de una celda. `Null` se muestra explícito para no confundirlo con vacío.
pub fn cell_text(value: &CellValueDto) -> String {
    match value {
        CellValueDto::Null => "NULL".to_owned(),
        CellValueDto::Bool(value) => value.to_string(),
        CellValueDto::Int(value) => value.to_string(),
        CellValueDto::Float(value) => value.to_string(),
        CellValueDto::Decimal(value)
        | CellValueDto::Text(value)
        | CellValueDto::Bytes(value)
        | CellValueDto::Json(value)
        | CellValueDto::Date(value)
        | CellValueDto::Time(value)
        | CellValueDto::Timestamp(value) => value.clone(),
    }
}

/// Clase CSS de la celda según su tipo, para alinear números y destacar `NULL`.
pub fn cell_class(value: &CellValueDto) -> &'static str {
    match value {
        CellValueDto::Null => "query-cell query-cell--null",
        CellValueDto::Bool(_) => "query-cell query-cell--bool",
        CellValueDto::Int(_) | CellValueDto::Float(_) | CellValueDto::Decimal(_) => {
            "query-cell query-cell--number"
        }
        CellValueDto::Bytes(_) => "query-cell query-cell--bytes",
        CellValueDto::Json(_) => "query-cell query-cell--json",
        CellValueDto::Date(_) | CellValueDto::Time(_) | CellValueDto::Timestamp(_) => {
            "query-cell query-cell--date"
        }
        CellValueDto::Text(_) => "query-cell",
    }
}

/// Índice de byte correspondiente a un desplazamiento en unidades UTF-16 del DOM.
///
/// Un cursor nunca cae dentro de un par sustituto; si ocurriera, se redondea al inicio del
/// carácter. Los índices fuera de rango se recortan al final del texto.
pub fn utf16_to_byte(text: &str, utf16_index: usize) -> usize {
    let mut units = 0;
    for (byte, character) in text.char_indices() {
        if units >= utf16_index {
            return byte;
        }
        let next = units + character.len_utf16();
        if next > utf16_index {
            return byte;
        }
        units = next;
    }
    text.len()
}

/// Fragmento de `text` entre dos offsets UTF-16, como los que da `selectionStart`.
///
/// El fin se recorta al inicio si llega antes, y ambos extremos se ajustan a fronteras de
/// carácter para que acentos y emojis nunca produzcan un `&str` inválido.
pub fn utf16_slice(text: &str, start: usize, end: usize) -> &str {
    if end <= start {
        return "";
    }
    let start = utf16_to_byte(text, start);
    let end = utf16_to_byte(text, end);
    if end <= start {
        return "";
    }
    &text[start..end]
}

/// Número de unidades UTF-16 de un texto.
pub fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// SQL que se ejecuta y ámbito que se anuncia en la barra de estado.
///
/// `all` gana siempre; sin él, una selección con contenido real sustituye a la consulta
/// completa. Una selección de solo espacios se ignora.
pub fn execution_sql<'a>(sql: &'a str, selection: &'a str, all: bool) -> (&'a str, &'static str) {
    if !all && !selection.trim().is_empty() {
        (selection, "Selección")
    } else {
        (sql, "Consulta completa")
    }
}

/// Valida la confirmación del desbloqueo de escritura: debe ser el nombre exacto de la conexión.
///
/// Se ignoran los espacios de los extremos, pero no mayúsculas ni el interior del nombre.
pub fn unlock_confirmation(connection_name: &str, input: &str) -> Result<(), &'static str> {
    let input = input.trim();
    if input.is_empty() {
        return Err("Escribe el nombre exacto de la conexión");
    }
    if input != connection_name {
        return Err("El nombre no coincide exactamente con el de la conexión");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_06_4_detects_destructive_sql_conservatively() {
        assert!(is_destructive("DROP TABLE orders"));
        assert!(is_destructive("truncate orders;"));
        assert!(is_destructive("ALTER TABLE orders ADD COLUMN note text"));
        assert!(is_destructive("DELETE FROM orders"));
        assert!(is_destructive("update orders set total = 0"));
        assert!(is_destructive("FLUSHALL"));
        assert!(is_destructive("FLUSHDB"));
        assert!(is_destructive("SELECT 1; DELETE FROM orders"));

        assert!(!is_destructive("DELETE FROM orders WHERE id = 1"));
        assert!(!is_destructive("UPDATE orders SET total = 0 WHERE id = 1"));
        assert!(!is_destructive(
            "SELECT * FROM orders WHERE deleted = false"
        ));
        assert!(!is_destructive("-- DROP TABLE orders\nSELECT 1"));
        assert!(!is_destructive("/* ALTER TABLE orders */ SELECT 1"));
        assert!(!is_destructive("SELECT 'DELETE FROM orders' AS note"));
        assert!(!is_destructive("   "));
    }

    #[test]
    fn f_07_4_formats_cells_by_type() {
        assert_eq!(cell_text(&CellValueDto::Null), "NULL");
        assert_eq!(cell_text(&CellValueDto::Bool(true)), "true");
        assert_eq!(cell_text(&CellValueDto::Bool(false)), "false");
        assert_eq!(cell_text(&CellValueDto::Int(-42)), "-42");
        assert_eq!(cell_text(&CellValueDto::Float(1.5)), "1.5");
        assert_eq!(
            cell_text(&CellValueDto::Decimal("12.3400".to_owned())),
            "12.3400"
        );
        assert_eq!(cell_text(&CellValueDto::Text("hola".to_owned())), "hola");
        assert_eq!(
            cell_text(&CellValueDto::Bytes("deadbeef".to_owned())),
            "deadbeef"
        );
        assert_eq!(
            cell_text(&CellValueDto::Json("{\"a\":1}".to_owned())),
            "{\"a\":1}"
        );
        assert_eq!(
            cell_text(&CellValueDto::Date("2026-12-08".to_owned())),
            "2026-12-08"
        );
        assert_eq!(
            cell_text(&CellValueDto::Time("10:30:00".to_owned())),
            "10:30:00"
        );
        assert_eq!(
            cell_text(&CellValueDto::Timestamp("2026-12-08T10:30:00Z".to_owned())),
            "2026-12-08T10:30:00Z"
        );
    }

    #[test]
    fn f_07_4_marks_null_and_numbers_for_the_grid() {
        assert_eq!(
            cell_class(&CellValueDto::Null),
            "query-cell query-cell--null"
        );
        assert_eq!(
            cell_class(&CellValueDto::Int(1)),
            "query-cell query-cell--number"
        );
        assert_eq!(
            cell_class(&CellValueDto::Text("x".to_owned())),
            "query-cell"
        );
    }

    #[test]
    fn f_06_4_slices_utf16_offsets_with_accents_and_emoji() {
        let text = "select café 👋 from pedidos";
        let start = utf16_len("select ");
        let end = utf16_len("select café 👋");
        assert_eq!(utf16_slice(text, start, end), "café 👋");

        assert_eq!(utf16_slice("a👋b", 1, 3), "👋");
        assert_eq!(utf16_slice("a👋b", 0, 1), "a");
        assert_eq!(utf16_slice("a👋b", 3, 4), "b");
        assert_eq!(utf16_slice("a👋b", 3, 99), "b");
        assert_eq!(utf16_slice("a👋b", 2, 2), "");
        assert_eq!(utf16_slice("a👋b", 99, 100), "");
    }

    #[test]
    fn f_06_4_selection_wins_over_the_whole_query_unless_it_is_blank() {
        let sql = "select 1; select 2";
        let (text, scope) = execution_sql(sql, "select 2", false);
        assert_eq!(text, "select 2");
        assert_eq!(scope, "Selección");

        let (text, scope) = execution_sql(sql, "  \n\t ", false);
        assert_eq!(text, sql);
        assert_eq!(scope, "Consulta completa");

        let (text, scope) = execution_sql(sql, "select 2", true);
        assert_eq!(text, sql);
        assert_eq!(scope, "Consulta completa");
    }

    #[test]
    fn f_01_3_unlock_requires_the_exact_connection_name() {
        assert!(unlock_confirmation("Tienda", "Tienda").is_ok());
        // Espacios accidentales en los extremos no cuentan.
        assert!(unlock_confirmation("Tienda", "  Tienda ").is_ok());
        // Mayúsculas y nombre parcial no valen.
        assert!(unlock_confirmation("Tienda", "tienda").is_err());
        assert!(unlock_confirmation("Tienda", "Tiend").is_err());
        assert!(unlock_confirmation("Tienda", "   ").is_err());
    }
}
