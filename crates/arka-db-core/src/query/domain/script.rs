// SPDX-License-Identifier: GPL-3.0-or-later

//! División de un script SQL en sentencias (F-07.8).
//!
//! El divisor salta literales y comentarios con las reglas léxicas del motor ([`SqlSyntax`]),
//! mantiene enteros los cuerpos `BEGIN … END` de rutinas y triggers, y entiende `DELIMITER` de
//! MySQL. Los rangos son offsets de **bytes UTF-8** sobre el texto original; la UI debe usar el
//! mismo criterio.
//!
//! Limitación conocida: un cuerpo procedural compuesto sin `BEGIN … END` (p. ej. un `IF … END IF`
//! suelto) necesita `DELIMITER`.

use std::ops::Range;

use crate::shared::{AppResult, DomainError};

use super::statement::{has_sql_tokens, SqlStatement};
use super::syntax::{is_word_start, line_end, word_end, SqlSyntax};

/// Script SQL dividido en sentencias con sus rangos sobre el texto original.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlScript {
    statements: Vec<SqlStatement>,
    text: String,
}

impl SqlScript {
    /// Divide el texto en sentencias de primer nivel. Falla con `query.empty` si no queda ninguna.
    ///
    /// Sin motor conocido usa [`SqlSyntax::Generic`]; para ejecutar, usa [`Self::parse_with`].
    pub fn parse(text: impl Into<String>) -> AppResult<Self> {
        Self::parse_with(text, SqlSyntax::Generic)
    }

    /// Divide el texto con las reglas léxicas del motor que lo va a ejecutar.
    pub fn parse_with(text: impl Into<String>, syntax: SqlSyntax) -> AppResult<Self> {
        let text = text.into();
        let mut statements = Vec::new();

        for range in split(&text, syntax) {
            let fragment = &text[range.clone()];
            if !has_sql_tokens(fragment, syntax) {
                continue;
            }
            statements.push(SqlStatement::with_range(
                fragment.to_owned(),
                range,
                syntax,
            )?);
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

fn split(text: &str, syntax: SqlSyntax) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut ranges = Vec::new();
    let mut delimiter: &[u8] = b";";
    let mut body = RoutineBody::default();
    let mut start = 0usize;
    let mut index = 0usize;

    while index < bytes.len() {
        if bytes[index..].starts_with(delimiter) && (delimiter != b";" || body.closes()) {
            push_trimmed(text, start, index, &mut ranges);
            index += delimiter.len();
            start = index;
            body = RoutineBody::default();
        } else if let Some(end) = syntax.opaque_end(bytes, index) {
            index = end;
        } else if is_word_start(bytes[index]) {
            let end = word_end(bytes, index);
            let word = &text[index..end];
            if syntax == SqlSyntax::MySql
                && !body.started()
                && word.eq_ignore_ascii_case("DELIMITER")
            {
                // Directiva del cliente: no llega al servidor.
                let line = line_end(bytes, end);
                let custom = text[end..line].trim();
                if !custom.is_empty() {
                    delimiter = custom.as_bytes();
                }
                index = line;
                start = line;
                continue;
            }
            if index == 0 || bytes[index - 1] != b'.' {
                body.word(&word.to_ascii_uppercase());
            }
            index = end;
        } else {
            index += 1;
        }
    }

    push_trimmed(text, start, bytes.len(), &mut ranges);
    ranges
}

/// Sigue los bloques `BEGIN … END` y `CASE … END` de la rutina que se está creando, para no
/// partirla por los `;` de su cuerpo. Fuera de una rutina, `BEGIN` abre una transacción.
#[derive(Debug, Default)]
struct RoutineBody {
    first: Option<String>,
    words: u32,
    /// `CREATE TABLE|VIEW|INDEX …`: nunca lleva cuerpo.
    plain: bool,
    routine: bool,
    depth: u32,
    /// Se leyó `END`; la palabra siguiente dice si cierra un bloque o un `IF`/`LOOP`.
    pending_end: bool,
}

impl RoutineBody {
    fn started(&self) -> bool {
        self.first.is_some()
    }

    fn word(&mut self, word: &str) {
        self.words = self.words.saturating_add(1);
        let Some(first) = self.first.as_deref() else {
            self.first = Some(word.to_owned());
            return;
        };

        if !self.routine {
            match word {
                "TABLE" | "VIEW" | "INDEX" if first == "CREATE" => self.plain = true,
                "TRIGGER" | "PROCEDURE" | "FUNCTION" | "EVENT"
                    if first == "CREATE" && !self.plain =>
                {
                    self.routine = true;
                }
                // Bloque anónimo de MariaDB: `BEGIN NOT ATOMIC … END`.
                "NOT" if first == "BEGIN" && self.words == 2 => {
                    self.routine = true;
                    self.depth = 1;
                }
                _ => {}
            }
            return;
        }

        if std::mem::take(&mut self.pending_end) {
            match word {
                "IF" | "LOOP" | "WHILE" | "REPEAT" | "FOR" => return,
                "CASE" => {
                    self.depth = self.depth.saturating_sub(1);
                    return;
                }
                _ => self.depth = self.depth.saturating_sub(1),
            }
        }
        match word {
            "BEGIN" | "CASE" => self.depth = self.depth.saturating_add(1),
            "END" => self.pending_end = true,
            _ => {}
        }
    }

    /// `true` si un `;` aquí termina la sentencia.
    fn closes(&mut self) -> bool {
        if std::mem::take(&mut self.pending_end) {
            self.depth = self.depth.saturating_sub(1);
        }
        self.depth == 0
    }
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

    fn texts_with(syntax: SqlSyntax, sql: &str) -> Vec<String> {
        SqlScript::parse_with(sql, syntax)
            .expect("script válido")
            .statements()
            .iter()
            .map(|statement| statement.text().to_owned())
            .collect()
    }

    /// ADR-0019 · `'C:\'` cierra en PostgreSQL y SQLite: el `DELETE` no puede quedar escondido.
    #[test]
    fn f_06_4_backslash_only_escapes_where_the_engine_says_so() {
        let sql = r"SELECT 'C:\'; DELETE FROM t; SELECT 'x'";
        for syntax in [SqlSyntax::Postgres, SqlSyntax::Sqlite] {
            let script = SqlScript::parse_with(sql, syntax).expect("script");
            assert_eq!(script.statements().len(), 3, "{syntax:?}");
            assert!(script.is_destructive(), "{syntax:?}");
        }
        assert_eq!(
            texts_with(SqlSyntax::Postgres, r"SELECT E'it\'s; x'; SELECT 2").len(),
            2
        );
        assert_eq!(
            texts_with(SqlSyntax::MySql, r"SELECT 'it\'s; x'; SELECT 2").len(),
            2
        );
    }

    #[test]
    fn f_06_4_mysql_comments_follow_the_server() {
        assert_eq!(
            texts_with(SqlSyntax::MySql, "# don't\nSELECT 1; SELECT 2"),
            vec!["# don't\nSELECT 1", "SELECT 2"]
        );
        assert_eq!(texts_with(SqlSyntax::MySql, "/* /* */ SELECT 1").len(), 1);
        assert_eq!(
            texts_with(SqlSyntax::MySql, "SELECT 5--1; SELECT 2").len(),
            2
        );
        let script =
            SqlScript::parse_with("/*!50000 DROP TABLE t */", SqlSyntax::MySql).expect("código");
        assert!(script.is_destructive());
    }

    #[test]
    fn f_06_4_routine_bodies_are_a_single_statement() {
        let trigger = "CREATE TRIGGER trg AFTER INSERT ON t BEGIN UPDATE t SET v = CASE WHEN 1 \
                       THEN 2 END WHERE id = NEW.id; DELETE FROM u; END";
        assert_eq!(
            texts_with(SqlSyntax::Sqlite, &format!("{trigger}; SELECT 1")),
            vec![trigger, "SELECT 1"]
        );

        let procedure =
            "CREATE PROCEDURE p() BEGIN DECLARE i INT; IF i > 0 THEN SELECT 1; END IF; \
                         WHILE i < 3 DO SET i = i + 1; END WHILE; CASE i WHEN 1 THEN SELECT 1; \
                         END CASE; BEGIN SELECT 2; END; END";
        assert_eq!(
            texts_with(SqlSyntax::MySql, &format!("{procedure}; SELECT 1")),
            vec![procedure, "SELECT 1"]
        );
    }

    #[test]
    fn f_06_4_begin_outside_a_routine_opens_a_transaction() {
        assert_eq!(
            texts("BEGIN; UPDATE t SET v = 1 WHERE id = 1; END; SELECT 1").len(),
            4
        );
        assert_eq!(
            texts("CREATE TABLE event (id int); BEGIN; SELECT 1").len(),
            3
        );
    }

    #[test]
    fn f_06_4_mysql_delimiter_is_a_client_directive() {
        let sql = "DELIMITER //\nCREATE PROCEDURE p() IF 1 THEN SELECT 1; END IF//\nDELIMITER ;\nSELECT 2;";
        assert_eq!(
            texts_with(SqlSyntax::MySql, sql),
            vec![
                "CREATE PROCEDURE p() IF 1 THEN SELECT 1; END IF",
                "SELECT 2"
            ]
        );
    }
}
