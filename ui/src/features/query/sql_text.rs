// SPDX-License-Identifier: GPL-3.0-or-later

//! Texto SQL del editor: añadir sin pisar, citar identificadores y tabla de origen.
//!
//! Todo es puro. Los offsets que salen hacia el DOM son unidades UTF-16.

use super::editor::SqlDialect;
use super::model::{utf16_len, utf16_slice};

/// Texto del editor tras recibir SQL de fuera y rango UTF-16 de lo añadido, para seleccionarlo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppendedSql {
    pub text: String,
    pub start: usize,
    pub end: usize,
}

/// Añade `incoming` al final sin perder lo escrito: cierra la última sentencia con `;` y deja una
/// línea en blanco. Con el editor vacío es el texto completo.
pub fn append_sql(current: &str, incoming: &str) -> AppendedSql {
    let incoming = incoming.trim();
    let kept = current.trim_end();
    let mut text = String::with_capacity(kept.len() + incoming.len() + 4);
    if !kept.is_empty() {
        text.push_str(kept);
        if !kept.ends_with(';') {
            // Tras un comentario `--` el `;` quedaría dentro de él: va en su propia línea.
            if kept
                .rsplit('\n')
                .next()
                .is_some_and(|line| line.contains("--") || line.contains('#'))
            {
                text.push('\n');
            }
            text.push(';');
        }
        text.push_str("\n\n");
    }
    let start = utf16_len(&text);
    text.push_str(incoming);
    let end = start + utf16_len(incoming);
    AppendedSql { text, start, end }
}

/// La selección solo vale si el texto actual la contiene en esa posición; una selección de un
/// texto anterior nunca se ejecuta.
pub fn live_selection<'a>(whole: &str, start: usize, selected: &'a str) -> &'a str {
    if !selected.is_empty() && utf16_slice(whole, start, start + utf16_len(selected)) == selected {
        selected
    } else {
        ""
    }
}

/// Cambio mínimo entre dos textos: rango UTF-16 a sustituir y texto que entra.
pub fn splice<'a>(old: &str, new: &'a str) -> (usize, usize, &'a str) {
    let prefix: usize = old
        .chars()
        .zip(new.chars())
        .take_while(|(left, right)| left == right)
        .map(|(character, _)| character.len_utf8())
        .sum();
    let suffix: usize = old[prefix..]
        .chars()
        .rev()
        .zip(new[prefix..].chars().rev())
        .take_while(|(left, right)| left == right)
        .map(|(character, _)| character.len_utf8())
        .sum();
    let start = utf16_len(&old[..prefix]);
    let end = start + utf16_len(&old[prefix..old.len() - suffix]);
    (start, end, &new[prefix..new.len() - suffix])
}

/// Carácter con el que el dialecto cita identificadores.
pub fn identifier_quote(dialect: SqlDialect) -> char {
    match dialect {
        SqlDialect::MySql | SqlDialect::MariaDb => '`',
        _ => '"',
    }
}

/// Cita siempre el identificador, duplicando la comilla interna.
pub fn quote_identifier(name: &str, dialect: SqlDialect) -> String {
    let quote = identifier_quote(dialect);
    let doubled = format!("{quote}{quote}");
    format!("{quote}{}{quote}", name.replace(quote, &doubled))
}

/// Identificador listo para escribir: solo se cita si el dialecto lo exige.
pub fn identifier(name: &str, dialect: SqlDialect) -> String {
    if needs_quotes(name, dialect) {
        quote_identifier(name, dialect)
    } else {
        name.to_owned()
    }
}

fn needs_quotes(name: &str, dialect: SqlDialect) -> bool {
    let starts_well = name
        .chars()
        .next()
        .is_some_and(|character| character.is_ascii_alphabetic() || character == '_');
    let folds = dialect == SqlDialect::Postgres;
    let plain = name.chars().all(|character| {
        character == '_'
            || character == '$'
            || character.is_ascii_digit()
            || character.is_ascii_lowercase()
            || (!folds && character.is_ascii_uppercase())
    });
    !starts_well
        || !plain
        || RESERVED
            .binary_search(&name.to_ascii_lowercase().as_str())
            .is_ok()
}

/// Palabras reservadas en alguno de los motores SQL admitidos; citar de más es inocuo. Ordenadas.
const RESERVED: &[&str] = &[
    "add",
    "all",
    "alter",
    "analyse",
    "analyze",
    "and",
    "any",
    "array",
    "as",
    "asc",
    "before",
    "between",
    "both",
    "by",
    "case",
    "cast",
    "change",
    "check",
    "collate",
    "column",
    "condition",
    "constraint",
    "create",
    "cross",
    "cube",
    "current_date",
    "current_time",
    "current_timestamp",
    "current_user",
    "database",
    "databases",
    "default",
    "deferrable",
    "delete",
    "desc",
    "describe",
    "distinct",
    "div",
    "do",
    "drop",
    "each",
    "else",
    "end",
    "except",
    "exists",
    "explain",
    "false",
    "fetch",
    "for",
    "force",
    "foreign",
    "from",
    "full",
    "function",
    "generated",
    "grant",
    "group",
    "grouping",
    "groups",
    "having",
    "if",
    "ignore",
    "in",
    "index",
    "initially",
    "inner",
    "insert",
    "intersect",
    "interval",
    "into",
    "is",
    "join",
    "key",
    "keys",
    "kill",
    "lateral",
    "leading",
    "left",
    "like",
    "limit",
    "lines",
    "load",
    "localtime",
    "localtimestamp",
    "lock",
    "loop",
    "match",
    "mod",
    "natural",
    "not",
    "null",
    "of",
    "offset",
    "on",
    "only",
    "optimize",
    "option",
    "or",
    "order",
    "out",
    "outer",
    "over",
    "partition",
    "placing",
    "primary",
    "procedure",
    "range",
    "rank",
    "read",
    "references",
    "rename",
    "repeat",
    "replace",
    "require",
    "restrict",
    "return",
    "returning",
    "revoke",
    "right",
    "row",
    "rows",
    "schema",
    "schemas",
    "select",
    "session_user",
    "set",
    "show",
    "signal",
    "some",
    "ssl",
    "starting",
    "symmetric",
    "system",
    "table",
    "terminated",
    "then",
    "to",
    "trailing",
    "transaction",
    "trigger",
    "true",
    "undo",
    "union",
    "unique",
    "unlock",
    "unsigned",
    "update",
    "usage",
    "use",
    "user",
    "using",
    "values",
    "variadic",
    "when",
    "where",
    "while",
    "window",
    "with",
    "write",
    "xor",
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Word { text: String, quoted: bool },
    Dot,
    Open,
    Close,
    End,
    Other,
}

fn tokens(sql: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut rest = sql;
    while let Some(first) = rest.chars().next() {
        if first.is_whitespace() {
            rest = &rest[first.len_utf8()..];
        } else if rest.starts_with("--") {
            rest = rest.find('\n').map_or("", |at| &rest[at..]);
        } else if rest.starts_with("/*") {
            rest = rest.find("*/").map_or("", |at| &rest[at + 2..]);
        } else if matches!(first, '\'' | '"' | '`' | '[') {
            let close = if first == '[' { ']' } else { first };
            let mut text = String::new();
            let mut index = 1;
            while let Some(character) = rest[index..].chars().next() {
                index += character.len_utf8();
                if character == close {
                    if close != ']' && rest[index..].starts_with(close) {
                        index += close.len_utf8();
                    } else {
                        break;
                    }
                }
                text.push(character);
            }
            tokens.push(if first == '\'' {
                Token::Other
            } else {
                Token::Word { text, quoted: true }
            });
            rest = &rest[index..];
        } else if first.is_alphanumeric() || first == '_' {
            let end = rest
                .find(|character: char| {
                    !(character.is_alphanumeric() || character == '_' || character == '$')
                })
                .unwrap_or(rest.len());
            tokens.push(Token::Word {
                text: rest[..end].to_owned(),
                quoted: false,
            });
            rest = &rest[end..];
        } else {
            tokens.push(match first {
                '.' => Token::Dot,
                '(' => Token::Open,
                ')' => Token::Close,
                ';' => Token::End,
                _ => Token::Other,
            });
            rest = &rest[first.len_utf8()..];
        }
    }
    tokens
}

/// Tabla del `FROM` principal de la última sentencia que lo tiene, como `["esquema", "tabla"]`.
///
/// `None` si el origen es una subconsulta o no hay `FROM`: nadie debe inventar el nombre.
pub fn from_table(sql: &str) -> Option<Vec<String>> {
    let tokens = tokens(sql);
    let mut found = None;
    let mut depth = 0_usize;
    let mut open = true;
    let mut index = 0;
    while index < tokens.len() {
        match &tokens[index] {
            Token::Open => depth += 1,
            Token::Close => depth = depth.saturating_sub(1),
            Token::End => {
                depth = 0;
                open = true;
            }
            Token::Word {
                text,
                quoted: false,
            } if open && depth == 0 && text.eq_ignore_ascii_case("from") => {
                open = false;
                let mut parts = Vec::new();
                while let Some(Token::Word { text, .. }) = tokens.get(index + 1) {
                    parts.push(text.clone());
                    index += 1;
                    if tokens.get(index + 1) != Some(&Token::Dot) {
                        break;
                    }
                    index += 1;
                }
                // `FROM generate_series(…)` es una función, no una tabla.
                let function = tokens.get(index + 1) == Some(&Token::Open);
                found = (!parts.is_empty() && !function).then_some(parts);
            }
            _ => {}
        }
        index += 1;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_06_4_external_sql_is_appended_and_never_overwrites_the_editor() {
        let added = append_sql("SELECT 'ñ'\n", "SELECT 2;\n");
        assert_eq!(added.text, "SELECT 'ñ';\n\nSELECT 2;");
        assert_eq!(
            utf16_slice(&added.text, added.start, added.end),
            "SELECT 2;"
        );

        assert_eq!(append_sql("SELECT 1;", "x").text, "SELECT 1;\n\nx");
        assert_eq!(
            append_sql("SELECT 1 -- nota", "x").text,
            "SELECT 1 -- nota\n;\n\nx"
        );
        let empty = append_sql("  \n", "SELECT 2");
        assert_eq!((empty.text.as_str(), empty.start), ("SELECT 2", 0));
    }

    #[test]
    fn f_06_4_a_stale_selection_is_never_executed() {
        assert_eq!(
            live_selection("SELECT 1; SELECT 2", 10, "SELECT 2"),
            "SELECT 2"
        );
        assert_eq!(live_selection("DELETE FROM t", 10, "SELECT 2"), "");
        assert_eq!(live_selection("", 0, ""), "");
    }

    #[test]
    fn f_06_3_splice_is_the_smallest_change() {
        assert_eq!(splice("SELECT a", "SELECT b"), (7, 8, "b"));
        assert_eq!(splice("ñab", "ñaXb"), (2, 2, "X"));
        assert_eq!(splice("aa", "a"), (1, 2, ""));
        assert_eq!(splice("", "x"), (0, 0, "x"));
        assert_eq!(splice("x", "x"), (1, 1, ""));
    }

    #[test]
    fn f_06_2_identifiers_are_quoted_only_when_the_dialect_needs_it() {
        assert!(RESERVED.windows(2).all(|pair| pair[0] < pair[1]));
        let pg = SqlDialect::Postgres;
        assert_eq!(identifier("orders", pg), "orders");
        assert_eq!(identifier("Orders", pg), "\"Orders\"");
        assert_eq!(identifier("order", pg), "\"order\"");
        assert_eq!(identifier("a\"b", pg), "\"a\"\"b\"");
        assert_eq!(identifier("Orders", SqlDialect::MySql), "Orders");
        assert_eq!(identifier("group", SqlDialect::MariaDb), "`group`");
        assert_eq!(identifier("mi tabla", SqlDialect::Sqlite), "\"mi tabla\"");
        assert_eq!(identifier("2024", SqlDialect::MySql), "`2024`");
    }

    #[test]
    fn f_16_export_table_comes_from_the_main_from() {
        let table = |sql: &str| from_table(sql).map(|parts| parts.join("|"));
        assert_eq!(table("SELECT * FROM orders"), Some("orders".to_owned()));
        assert_eq!(
            table("SELECT (SELECT max(x) FROM a) FROM \"Mi.Esq\".\"T\" t JOIN b ON 1=1"),
            Some("Mi.Esq|T".to_owned())
        );
        assert_eq!(
            table("-- FROM x\nSELECT 'from y' FROM `z`"),
            Some("z".to_owned())
        );
        assert_eq!(
            table("SELECT 1 FROM a; SELECT 2 FROM b"),
            Some("b".to_owned())
        );
        assert_eq!(table("SELECT * FROM (SELECT 1) q"), None);
        assert_eq!(table("SELECT * FROM generate_series(1,2)"), None);
        assert_eq!(table("SELECT 1"), None);
    }
}
