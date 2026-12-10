// SPDX-License-Identifier: GPL-3.0-or-later

//! Redacción de secretos para superficies que persisten o exportan texto (F-11.1, F-11.3).
//!
//! Conserva la forma del SQL (palabras clave, identificadores y estructura) y sustituye:
//! literales de cadena, números largos, cadenas de conexión y valores de credenciales. Es una
//! utilidad de seguridad sin reglas de negocio: cualquier contexto puede invocarla antes de
//! guardar, auditar o registrar.

fn is_identifier_char(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '_' | '$')
}

fn is_scheme_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.')
}

fn is_value_delimiter(character: char) -> bool {
    character.is_whitespace() || matches!(character, '"' | '\'' | ';' | ',' | ')' | ']' | '}')
}

/// Devuelve el texto con secretos y literales sensibles sustituidos por marcadores.
pub fn redact_secrets(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let text = redact_connection_strings(text);
    let text = redact_key_values(&text);
    redact_literals(&text)
}

/// Sustituye `esquema://…` por un marcador; la contraseña suele vivir en esa cadena.
fn redact_connection_strings(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut index = 0;
    while index < text.len() {
        let Some(character) = text[index..].chars().next() else {
            break;
        };
        if character.is_ascii_alphabetic() {
            let mut scheme_end = index;
            for (offset, candidate) in text[index..].char_indices() {
                if is_scheme_char(candidate) {
                    scheme_end = index + offset + candidate.len_utf8();
                } else {
                    break;
                }
            }
            if text[scheme_end..].starts_with("://") {
                let value_start = scheme_end + 3;
                let value_end = text[value_start..]
                    .char_indices()
                    .find(|(_, candidate)| is_value_delimiter(*candidate))
                    .map_or(text.len(), |(offset, _)| value_start + offset);
                output.push_str("<redacted-connection-string>");
                index = value_end;
                continue;
            }
        }
        output.push(character);
        index += character.len_utf8();
    }
    output
}

/// Sustituye el valor de `password=…`, `token: …`, etc. Los valores entrecomillados los cubre
/// después [`redact_literals`], que conserva las comillas.
fn redact_key_values(text: &str) -> String {
    const KEYS: [&str; 8] = [
        "password",
        "passwd",
        "pwd",
        "token",
        "secret",
        "api_key",
        "apikey",
        "authorization",
    ];

    let lower = text.to_ascii_lowercase();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for key in KEYS {
        for (start, _) in lower.match_indices(key) {
            let end = start + key.len();
            let boundary_before = text[..start]
                .chars()
                .next_back()
                .is_none_or(|character| !is_identifier_char(character));
            let boundary_after = text[end..]
                .chars()
                .next()
                .is_none_or(|character| !is_identifier_char(character));
            if !boundary_before || !boundary_after {
                continue;
            }

            let mut cursor = end;
            while let Some(character) = text[cursor..].chars().next() {
                if character.is_whitespace() {
                    cursor += character.len_utf8();
                } else {
                    break;
                }
            }
            let Some(separator) = text[cursor..].chars().next() else {
                continue;
            };
            if !matches!(separator, '=' | ':') {
                continue;
            }
            cursor += separator.len_utf8();
            while let Some(character) = text[cursor..].chars().next() {
                if character.is_whitespace() {
                    cursor += character.len_utf8();
                } else {
                    break;
                }
            }
            let Some(first) = text[cursor..].chars().next() else {
                continue;
            };
            if matches!(first, '"' | '\'') {
                // La comilla la trata el escáner de literales.
                continue;
            }
            let value_end = text[cursor..]
                .char_indices()
                .find(|(_, character)| is_value_delimiter(*character))
                .map_or(text.len(), |(offset, _)| cursor + offset);
            if value_end > cursor {
                ranges.push((cursor, value_end));
            }
        }
    }

    if ranges.is_empty() {
        return text.to_owned();
    }
    ranges.sort_unstable();

    // Dos claves pueden solaparse (`password=token=…`): se fusionan para no invalidar índices.
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        match merged.last_mut() {
            Some((_, last_end)) if start <= *last_end => {
                *last_end = (*last_end).max(end);
            }
            _ => merged.push((start, end)),
        }
    }

    let mut result = text.to_owned();
    for (start, end) in merged.into_iter().rev() {
        result.replace_range(start..end, "<redacted>");
    }
    result
}

fn redact_literals(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut index = 0;
    let mut previous: Option<char> = None;

    while index < text.len() {
        let Some(character) = text[index..].chars().next() else {
            break;
        };

        match character {
            '\'' => {
                index = skip_single_quoted(text, index);
                output.push('\'');
                output.push('?');
                output.push('\'');
                previous = Some('\'');
            }
            '$' => {
                if let Some((tag, end)) = dollar_quoted(text, index) {
                    output.push_str(tag);
                    output.push('?');
                    output.push_str(tag);
                    index = end;
                    previous = Some('$');
                } else {
                    output.push(character);
                    index += character.len_utf8();
                    previous = Some(character);
                }
            }
            '"' => {
                // Identificadores entre comillas dobles: se conservan para no perder la forma.
                let end = skip_double_quoted(text, index);
                output.push_str(&text[index..end]);
                index = end;
                previous = Some('"');
            }
            digit if digit.is_ascii_digit() => {
                if previous.is_some_and(is_identifier_char) {
                    output.push(digit);
                    index += digit.len_utf8();
                    previous = Some(digit);
                    continue;
                }
                let (token, end, digits) = numeric_token(text, index);
                if digits >= 4 {
                    output.push('?');
                } else {
                    output.push_str(token);
                }
                index = end;
                previous = Some(token.chars().next_back().unwrap_or('0'));
            }
            other => {
                output.push(other);
                index += other.len_utf8();
                previous = Some(other);
            }
        }
    }

    output
}

fn skip_single_quoted(text: &str, start: usize) -> usize {
    let mut index = start + 1;
    while index < text.len() {
        let Some(character) = text[index..].chars().next() else {
            break;
        };
        if character == '\\' {
            // Literales `E'…'` de PostgreSQL: la barra escapa el siguiente carácter.
            index += 1;
            if let Some(escaped) = text[index..].chars().next() {
                index += escaped.len_utf8();
            }
            continue;
        }
        if character == '\'' {
            index += 1;
            if text[index..].starts_with('\'') {
                index += 1;
                continue;
            }
            return index;
        }
        index += character.len_utf8();
    }
    text.len()
}

fn skip_double_quoted(text: &str, start: usize) -> usize {
    let mut index = start + 1;
    while index < text.len() {
        let Some(character) = text[index..].chars().next() else {
            break;
        };
        if character == '"' {
            index += 1;
            if text[index..].starts_with('"') {
                index += 1;
                continue;
            }
            return index;
        }
        index += character.len_utf8();
    }
    text.len()
}

/// Detecta `$tag$…$tag$` y devuelve la etiqueta y el índice posterior al cierre.
fn dollar_quoted(text: &str, start: usize) -> Option<(&str, usize)> {
    let mut cursor = start + 1;
    while cursor < text.len() {
        let character = text[cursor..].chars().next()?;
        if character == '$' {
            let tag = &text[start..=cursor];
            let body_start = cursor + 1;
            let body = &text[body_start..];
            let offset = body.find(tag)?;
            return Some((tag, body_start + offset + tag.len()));
        }
        if is_identifier_char(character) {
            cursor += character.len_utf8();
        } else {
            return None;
        }
    }
    None
}

/// Devuelve `(token, fin, dígitos)` de un número decimal o entero.
fn numeric_token(text: &str, start: usize) -> (&str, usize, usize) {
    let mut index = start;
    let mut digits = 0;
    while let Some(character) = text[index..].chars().next() {
        if character.is_ascii_digit() {
            digits += 1;
            index += 1;
        } else {
            break;
        }
    }
    if text[index..].starts_with('.') {
        let next = index + 1;
        if text[next..]
            .chars()
            .next()
            .is_some_and(|character| character.is_ascii_digit())
        {
            index = next;
            while let Some(character) = text[index..].chars().next() {
                if character.is_ascii_digit() {
                    digits += 1;
                    index += 1;
                } else {
                    break;
                }
            }
        }
    }
    if let Some(exponent) = text[index..].chars().next() {
        if matches!(exponent, 'e' | 'E') {
            let mut cursor = index + 1;
            if let Some(sign) = text[cursor..].chars().next() {
                if matches!(sign, '+' | '-') {
                    cursor += 1;
                }
            }
            let exponent_start = cursor;
            while let Some(character) = text[cursor..].chars().next() {
                if character.is_ascii_digit() {
                    digits += 1;
                    cursor += 1;
                } else {
                    break;
                }
            }
            if cursor > exponent_start {
                index = cursor;
            }
        }
    }
    (&text[start..index], index, digits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_11_1_redacts_string_literals_and_keeps_the_query_shape() {
        assert_eq!(
            redact_secrets("SELECT * FROM users WHERE name = 'Ana' AND id = 123456"),
            "SELECT * FROM users WHERE name = '?' AND id = ?"
        );
    }

    #[test]
    fn f_11_1_redacts_connection_strings_and_password_values() {
        assert_eq!(
            redact_secrets("postgresql://arka:secreto@db:5432/shop?password=secreto"),
            "<redacted-connection-string>"
        );
        assert_eq!(
            redact_secrets("password=secreto secret=xyz"),
            "password=<redacted> secret=<redacted>"
        );
    }

    #[test]
    fn f_11_1_redacts_doubled_and_dollar_quoted_bodies() {
        assert_eq!(
            redact_secrets("SELECT 'O''Brien', $tag$secreto$tag$, $$otro$$"),
            "SELECT '?', $tag$?$tag$, $$?$$"
        );
    }

    #[test]
    fn f_11_1_keeps_short_numbers_and_identifiers() {
        assert_eq!(
            redact_secrets("SELECT 42, 1000, order_2024 FROM t LIMIT 100"),
            "SELECT 42, ?, order_2024 FROM t LIMIT 100"
        );
    }

    #[test]
    fn f_11_1_an_empty_text_stays_empty() {
        assert_eq!(redact_secrets(""), "");
    }

    #[test]
    fn f_15_2_redacts_backslash_escaped_bodies() {
        assert_eq!(
            redact_secrets("SELECT E'foo\\'bar' FROM t"),
            "SELECT E'?' FROM t"
        );
    }

    #[test]
    fn f_15_2_redacts_a_connection_string_followed_by_credentials() {
        assert_eq!(
            redact_secrets("postgresql://arka:secreto@db:5432/shop?password=secreto token=abc123"),
            "<redacted-connection-string> token=<redacted>"
        );
    }

    #[test]
    fn f_15_2_redacts_only_long_numbers_including_decimals() {
        assert_eq!(
            redact_secrets("SELECT 9999, 42.5, 1.5e10 FROM t"),
            "SELECT ?, 42.5, ? FROM t"
        );
    }

    #[test]
    fn f_15_2_preserves_quoted_identifiers_and_redacts_long_numbers_everywhere() {
        // Los identificadores se conservan; un número largo se redacta también en un
        // comentario, porque podría ser un dato sensible y no cuesta perderlo.
        assert_eq!(
            redact_secrets("SELECT \"user name\" FROM t -- comentario 12345"),
            "SELECT \"user name\" FROM t -- comentario ?"
        );
    }

    #[test]
    fn f_15_2_overlapping_credential_values_do_not_panic() {
        assert_eq!(
            redact_secrets("password=token=abc123 secret=xyz"),
            "password=<redacted> secret=<redacted>"
        );
    }

    #[test]
    fn f_15_2_redacts_a_quoted_connection_string_as_a_literal() {
        assert_eq!(
            redact_secrets("SELECT * FROM t WHERE dsn = 'mysql://u:p@h/db'"),
            "SELECT * FROM t WHERE dsn = '?'"
        );
    }
}
