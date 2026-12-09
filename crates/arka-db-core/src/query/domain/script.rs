// SPDX-License-Identifier: GPL-3.0-or-later

//! División de un script SQL en sentencias (F-07.8).
//!
//! El divisor entiende cadenas simples, dobles y con comillas invertidas, comentarios `--` y
//! `/* */` (anidados) y bloques `$tag$…$tag$`/`$$…$$`. Los rangos son offsets de **bytes UTF-8**
//! sobre el texto original; la UI debe usar el mismo criterio.
//!
//! Limitaciones conocidas: no interpreta `DELIMITER` de MySQL ni cuerpos procedurales que no
//! estén entre comillas o `$tag$`; en esos casos el usuario debe ejecutar una sola sentencia.

use std::ops::Range;

use crate::shared::{AppResult, DomainError};

use super::statement::{block_comment_end, dollar_quote_end, has_sql_tokens, SqlStatement};

/// Script SQL dividido en sentencias con sus rangos sobre el texto original.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlScript {
    statements: Vec<SqlStatement>,
    text: String,
}

impl SqlScript {
    /// Divide el texto en sentencias de primer nivel. Falla con `query.empty` si no queda ninguna.
    pub fn parse(text: impl Into<String>) -> AppResult<Self> {
        let text = text.into();
        let mut statements = Vec::new();

        for range in split(&text) {
            let fragment = &text[range.clone()];
            if !has_sql_tokens(fragment) {
                continue;
            }
            statements.push(SqlStatement::with_range(fragment.to_owned(), range)?);
        }

        if statements.is_empty() {
            return Err(DomainError::new(
                "query.empty",
                "El script SQL no contiene ninguna sentencia",
            ));
        }

        Ok(Self { statements, text })
    }

    pub fn statements(&self) -> &[SqlStatement] {
        &self.statements
    }

    /// Texto original sin modificar.
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_write(&self) -> bool {
        self.statements.iter().any(SqlStatement::is_write)
    }

    pub fn is_destructive(&self) -> bool {
        self.statements.iter().any(SqlStatement::is_destructive)
    }
}

fn split(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut ranges = Vec::new();
    let mut start = 0usize;
    let mut index = 0usize;

    while index < bytes.len() {
        match bytes[index] {
            quote @ (b'\'' | b'"' | b'`') => index = quoted_end(bytes, index, quote),
            b'$' => {
                index = dollar_quote_end(bytes, index).unwrap_or(index + 1);
            }
            b'-' if bytes.get(index + 1) == Some(&b'-') => {
                index += 2;
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
            }
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                index = block_comment_end(bytes, index);
            }
            b';' => {
                push_trimmed(text, start, index, &mut ranges);
                index += 1;
                start = index;
            }
            _ => index += 1,
        }
    }

    push_trimmed(text, start, bytes.len(), &mut ranges);
    ranges
}

/// Índice después de la comilla de cierre, respetando escapes y comillas duplicadas.
fn quoted_end(bytes: &[u8], start: usize, quote: u8) -> usize {
    let mut index = start + 1;
    while index < bytes.len() {
        if bytes[index] == b'\\' && index + 1 < bytes.len() {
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

fn push_trimmed(text: &str, start: usize, end: usize, ranges: &mut Vec<Range<usize>>) {
    let fragment = &text[start..end];
    let leading = fragment.len() - fragment.trim_start().len();
    let trimmed_end = fragment.trim_end().len();
    let trimmed_start = start + leading;
    let trimmed_end = start + trimmed_end;
    if trimmed_start < trimmed_end {
        ranges.push(trimmed_start..trimmed_end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(sql: &str) -> Vec<String> {
        SqlScript::parse(sql)
            .expect("script válido")
            .statements()
            .iter()
            .map(|statement| statement.text().to_owned())
            .collect()
    }

    #[test]
    fn f_07_8_splits_top_level_statements_and_trims_them() {
        assert_eq!(
            texts("  SELECT 1 ;  DELETE FROM customers ; SELECT 2  "),
            vec!["SELECT 1", "DELETE FROM customers", "SELECT 2"]
        );
    }

    #[test]
    fn f_07_8_ignores_semicolons_inside_strings_identifiers_and_comments() {
        assert_eq!(
            texts("SELECT ';' AS s; SELECT 1"),
            vec!["SELECT ';' AS s", "SELECT 1"]
        );
        assert_eq!(
            texts("SELECT 1 -- ; no divide\n; SELECT 2"),
            vec!["SELECT 1 -- ; no divide", "SELECT 2"]
        );
        assert_eq!(
            texts("SELECT 1 /* ; tampoco */; SELECT 2"),
            vec!["SELECT 1 /* ; tampoco */", "SELECT 2"]
        );
        assert_eq!(
            texts("SELECT `a;b` FROM t; SELECT 1"),
            vec!["SELECT `a;b` FROM t", "SELECT 1"]
        );
        assert_eq!(
            texts("SELECT \"a;b\" FROM t; SELECT 1"),
            vec!["SELECT \"a;b\" FROM t", "SELECT 1"]
        );
    }

    #[test]
    fn f_07_8_ignores_semicolons_inside_dollar_quotes() {
        assert_eq!(
            texts("SELECT $$uno;dos$$ AS payload; SELECT 1"),
            vec!["SELECT $$uno;dos$$ AS payload", "SELECT 1"]
        );
        assert_eq!(
            texts("SELECT $tag$uno;dos$tag$ AS payload; SELECT 1"),
            vec!["SELECT $tag$uno;dos$tag$ AS payload", "SELECT 1"]
        );
        assert_eq!(
            texts("DO $$ BEGIN DELETE FROM customers; END $$; SELECT 1"),
            vec!["DO $$ BEGIN DELETE FROM customers; END $$", "SELECT 1"]
        );
    }

    #[test]
    fn f_07_8_ranges_point_at_the_trimmed_fragment_in_the_original_text() {
        let sql = "  SELECT 1 ;  DELETE FROM customers  ";
        let script = SqlScript::parse(sql).expect("script");

        assert_eq!(script.text(), sql);
        assert_eq!(script.statements().len(), 2);

        let first = &script.statements()[0];
        assert_eq!(first.range(), 2..10);
        assert_eq!(&sql[first.range()], "SELECT 1");

        let second = &script.statements()[1];
        let expected_start = sql.find("DELETE").expect("inicio");
        assert_eq!(
            second.range(),
            expected_start..expected_start + "DELETE FROM customers".len()
        );
        assert_eq!(&sql[second.range()], "DELETE FROM customers");
    }

    #[test]
    fn f_07_8_empty_and_comment_only_scripts_are_rejected() {
        for sql in ["", "   \n", "; ; ;", "-- solo comentario\n", "/* nada */"] {
            let error = SqlScript::parse(sql).expect_err("script vacío");
            assert_eq!(error.code(), "query.empty", "SQL: {sql:?}");
        }
    }

    #[test]
    fn f_07_8_script_risk_is_the_union_of_its_statements() {
        let read = SqlScript::parse("SELECT 1; SELECT 2").expect("lecturas");
        assert!(!read.is_write());
        assert!(!read.is_destructive());

        let write = SqlScript::parse("SELECT 1; DELETE FROM customers").expect("escritura");
        assert!(write.is_write());
        assert!(write.is_destructive(), "DELETE sin WHERE es destructivo");

        let hidden = SqlScript::parse("SELECT 1; SELECT nextval('s')").expect("secuencia");
        assert!(hidden.is_write());

        let cte = SqlScript::parse(
            "WITH removed AS (DELETE FROM customers WHERE id = 1 RETURNING *) SELECT * FROM removed",
        )
        .expect("cte");
        assert!(cte.is_write());
        assert!(cte.is_destructive());
    }

    #[test]
    fn f_07_8_single_statement_without_semicolon_is_supported() {
        let script = SqlScript::parse("SELECT 1").expect("script");
        assert_eq!(script.statements().len(), 1);
        assert_eq!(script.statements()[0].range(), 0..8);
    }
}
