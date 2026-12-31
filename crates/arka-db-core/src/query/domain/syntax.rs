// SPDX-License-Identifier: GPL-3.0-or-later

//! Reglas léxicas por motor (ADR-0019, F-06.4).
//!
//! El divisor de scripts y el clasificador saltan literales y comentarios con **las mismas**
//! reglas que el servidor. Si difieren, una sentencia puede quedar escondida: `'C:\'` cierra la
//! cadena en PostgreSQL y no en MySQL; `/*! … */` se ejecuta en MySQL y es comentario fuera.

/// Dialecto léxico con el que se lee un script.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SqlSyntax {
    /// Sin motor conocido: acepta los escapes y comillas de todos.
    #[default]
    Generic,
    Postgres,
    /// MySQL y MariaDB.
    MySql,
    Sqlite,
}

impl SqlSyntax {
    /// Si en `start` empieza un literal, un identificador citado o un comentario, devuelve el
    /// índice que sigue a su final. `None` si ahí hay código.
    ///
    /// En un comentario ejecutable de MySQL (`/*!50000 … */`) solo salta la apertura: su
    /// contenido es SQL que el servidor ejecuta y hay que clasificarlo.
    pub(super) fn opaque_end(self, bytes: &[u8], start: usize) -> Option<usize> {
        let next = bytes.get(start + 1).copied();
        match bytes[start] {
            b'\'' => Some(quoted_end(
                bytes,
                start,
                b'\'',
                self.escapes_strings(bytes, start),
            )),
            b'"' => Some(quoted_end(
                bytes,
                start,
                b'"',
                matches!(self, Self::Generic | Self::MySql),
            )),
            b'`' if self != Self::Postgres => {
                Some(quoted_end(bytes, start, b'`', self == Self::Generic))
            }
            b'[' if self == Self::Sqlite => bytes[start..]
                .iter()
                .position(|byte| *byte == b']')
                .map(|offset| start + offset + 1),
            b'$' if matches!(self, Self::Generic | Self::Postgres) => {
                dollar_quote_end(bytes, start)
            }
            b'-' if next == Some(b'-') && self.is_dash_comment(bytes, start) => {
                Some(line_end(bytes, start))
            }
            b'#' if self == Self::MySql => Some(line_end(bytes, start)),
            b'/' if next == Some(b'*') => Some(self.block_comment_end(bytes, start)),
            _ => None,
        }
    }

    /// MySQL escapa siempre con `\`; PostgreSQL solo en cadenas `E'…'`; SQLite nunca.
    fn escapes_strings(self, bytes: &[u8], start: usize) -> bool {
        match self {
            Self::Generic | Self::MySql => true,
            Self::Sqlite => false,
            Self::Postgres => {
                let prefixed = start
                    .checked_sub(1)
                    .is_some_and(|index| matches!(bytes[index], b'e' | b'E'));
                let alone = start
                    .checked_sub(2)
                    .is_none_or(|index| !is_word_part(bytes[index]));
                prefixed && alone
            }
        }
    }

    /// En MySQL `--` solo abre comentario si lo sigue un espacio: `5--1` es una resta.
    fn is_dash_comment(self, bytes: &[u8], start: usize) -> bool {
        self != Self::MySql
            || bytes
                .get(start + 2)
                .is_none_or(|byte| byte.is_ascii_whitespace() || byte.is_ascii_control())
    }

    fn block_comment_end(self, bytes: &[u8], start: usize) -> usize {
        if self == Self::MySql {
            let body = &bytes[start + 2..];
            let opener = if body.starts_with(b"!") {
                Some(1)
            } else if body.starts_with(b"M!") {
                Some(2)
            } else {
                None
            };
            if let Some(length) = opener {
                let mut index = start + 2 + length;
                while bytes.get(index).is_some_and(u8::is_ascii_digit) {
                    index += 1;
                }
                return index;
            }
        }

        let nested = matches!(self, Self::Generic | Self::Postgres);
        let mut depth = 1u32;
        let mut index = start + 2;
        while index + 1 < bytes.len() {
            if nested && bytes[index] == b'/' && bytes[index + 1] == b'*' {
                depth = depth.saturating_add(1);
                index += 2;
            } else if bytes[index] == b'*' && bytes[index + 1] == b'/' {
                depth = depth.saturating_sub(1);
                index += 2;
                if depth == 0 {
                    return index;
                }
            } else {
                index += 1;
            }
        }
        bytes.len()
    }
}

/// Primer byte de una palabra. Los bytes no ASCII forman parte de identificadores UTF-8.
pub(super) fn is_word_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

pub(super) fn is_word_part(byte: u8) -> bool {
    is_word_start(byte) || byte.is_ascii_digit()
}

/// Índice que sigue a la palabra que empieza en `start`.
pub(super) fn word_end(bytes: &[u8], start: usize) -> usize {
    let mut index = start + 1;
    while bytes.get(index).copied().is_some_and(is_word_part) {
        index += 1;
    }
    index
}

/// Índice del salto de línea que termina la línea de `start`, o el final del texto.
pub(super) fn line_end(bytes: &[u8], start: usize) -> usize {
    bytes[start..]
        .iter()
        .position(|byte| *byte == b'\n')
        .map_or(bytes.len(), |offset| start + offset)
}

/// Índice después de la comilla de cierre, respetando comillas duplicadas y, si procede, `\`.
fn quoted_end(bytes: &[u8], start: usize, quote: u8, backslash: bool) -> usize {
    let mut index = start + 1;
    while index < bytes.len() {
        if backslash && bytes[index] == b'\\' {
            index += 2;
        } else if bytes[index] == quote {
            if bytes.get(index + 1) == Some(&quote) {
                index += 2;
            } else {
                return index + 1;
            }
        } else {
            index += 1;
        }
    }
    bytes.len()
}

/// Devuelve el índice justo después del `$tag$` de cierre, o `None` si no abre o no cierra.
///
/// `a$b$` es un identificador y `$1` un parámetro: ninguno abre un literal.
fn dollar_quote_end(bytes: &[u8], start: usize) -> Option<usize> {
    if start > 0 && is_word_part(bytes[start - 1]) {
        return None;
    }
    let mut cursor = start + 1;
    if bytes.get(cursor).is_some_and(u8::is_ascii_digit) {
        return None;
    }
    while bytes.get(cursor).copied().is_some_and(is_word_part) {
        cursor += 1;
    }
    if bytes.get(cursor) != Some(&b'$') {
        return None;
    }
    let tag = &bytes[start..=cursor];
    let body = cursor + 1;
    bytes[body..]
        .windows(tag.len())
        .position(|window| window == tag)
        .map(|offset| body + offset + tag.len())
}
