// SPDX-License-Identifier: GPL-3.0-or-later

//! Clasificación de sentencias y detección conservadora de SQL destructivo (F-06.2, F-06.4, F-07.8).

use std::ops::Range;

use crate::shared::{AppResult, DomainError};

/// Clase de una sentencia SQL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StatementKind {
    /// Lectura: `SELECT`, `WITH`, `SHOW`, `EXPLAIN`, `PRAGMA`, `DESCRIBE`.
    Select,
    Insert,
    Update,
    Delete,
    /// Cambio de esquema: `CREATE`, `ALTER`, `DROP`, `TRUNCATE`, `RENAME`.
    Ddl,
    /// Todo lo demás (`BEGIN`, comandos de Redis, etc.).
    Other,
}

impl StatementKind {
    /// `true` si la sentencia puede mutar datos o esquema.
    pub fn is_write(self) -> bool {
        matches!(self, Self::Insert | Self::Update | Self::Delete | Self::Ddl)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Select => "select",
            Self::Insert => "insert",
            Self::Update => "update",
            Self::Delete => "delete",
            Self::Ddl => "ddl",
            Self::Other => "other",
        }
    }
}

/// Sentencia SQL ya validada y clasificada.
///
/// `range` son offsets de **bytes UTF-8** sobre el texto original del script. La UI debe usar el
/// mismo criterio al resaltar; para texto ASCII coinciden con los índices de caracteres.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlStatement {
    text: String,
    kind: StatementKind,
    destructive: bool,
    range: Range<usize>,
}

impl SqlStatement {
    /// Recorta la sentencia, detecta su primer keyword (ignorando comentarios y espacios) y la clasifica.
    pub fn new(text: impl Into<String>) -> AppResult<Self> {
        let raw = text.into();
        let trimmed = raw.trim();
        let start = raw.len() - raw.trim_start().len();
        let range = start..start + trimmed.len();
        Self::with_range(trimmed.to_owned(), range)
    }

    /// Construye una sentencia que ya vive dentro de un script, conservando su rango original.
    pub(crate) fn with_range(text: String, range: Range<usize>) -> AppResult<Self> {
        if text.trim().is_empty() {
            return Err(DomainError::new(
                "query.empty",
                "La sentencia SQL está vacía",
            ));
        }

        let tokens = tokenize(&text);
        let keyword = tokens
            .first()
            .map(|token| token.word.clone())
            .unwrap_or_default();
        let kind = classify(&keyword);
        let destructive = is_destructive(&tokens);

        Ok(Self {
            text,
            kind,
            destructive,
            range,
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn kind(&self) -> StatementKind {
        self.kind
    }

    /// Offsets de bytes UTF-8 `[start, end)` sobre el texto original del script.
    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }

    /// Escritura conservadora: cualquier keyword mutadora fuera de cadenas y comentarios.
    ///
    /// No depende solo del primer keyword: así se detectan `SELECT 1; DELETE …`,
    /// `WITH … (DELETE …) SELECT …`, `EXPLAIN ANALYZE DELETE …`, `SELECT … FOR UPDATE`,
    /// `SELECT … INTO`, `REPLACE`, `LOAD DATA` y `EXECUTE`. `EXPLAIN ANALYZE SELECT` es lectura:
    /// dentro de un `EXPLAIN`, `ANALYZE` es una opción del plan y no la sentencia `ANALYZE`.
    pub fn is_write(&self) -> bool {
        let tokens = tokenize(&self.text);
        let explain = tokens.first().is_some_and(|token| token.word == "EXPLAIN");
        self.kind.is_write() || has_write_keyword(&tokens, !explain)
    }

    /// Detección conservadora: ante duda, se pide confirmación.
    pub fn is_destructive(&self) -> bool {
        self.destructive
    }
}

#[derive(Debug, Clone)]
struct Token {
    word: String,
    depth: u32,
}

/// `true` si el texto contiene al menos una palabra SQL (ignora comentarios y literales).
pub(crate) fn has_sql_tokens(sql: &str) -> bool {
    !tokenize(sql).is_empty()
}

fn classify(keyword: &str) -> StatementKind {
    match keyword {
        "SELECT" | "WITH" | "SHOW" | "EXPLAIN" | "PRAGMA" | "DESCRIBE" => StatementKind::Select,
        "INSERT" => StatementKind::Insert,
        "UPDATE" => StatementKind::Update,
        "DELETE" => StatementKind::Delete,
        "CREATE" | "ALTER" | "DROP" | "TRUNCATE" | "RENAME" => StatementKind::Ddl,
        _ => StatementKind::Other,
    }
}

/// Keywords que mutan datos, esquema, configuración o el servidor.
///
/// `ANALYZE` se puede excluir para no confundir `EXPLAIN ANALYZE SELECT` con una escritura.
const WRITE_KEYWORDS: &[&str] = &[
    "INSERT",
    "UPDATE",
    "DELETE",
    "MERGE",
    "CREATE",
    "ALTER",
    "DROP",
    "TRUNCATE",
    "GRANT",
    "REVOKE",
    "CALL",
    "DO",
    "COPY",
    "VACUUM",
    "ANALYZE",
    "REINDEX",
    "CLUSTER",
    "FLUSHALL",
    "FLUSHDB",
    "CONFIG",
    "NEXTVAL",
    "CURRVAL",
    "SETVAL",
    "PG_TERMINATE_BACKEND",
    "PG_CANCEL_BACKEND",
];

fn has_word(tokens: &[Token], word: &str) -> bool {
    tokens.iter().any(|token| token.word == word)
}

fn has_write_keyword(tokens: &[Token], include_analyze: bool) -> bool {
    tokens.iter().enumerate().any(|(index, token)| {
        let word = token.word.as_str();
        if word == "ANALYZE" && !include_analyze {
            return false;
        }
        if word == "FOR" {
            return tokens
                .get(index + 1)
                .is_some_and(|next| matches!(next.word.as_str(), "UPDATE" | "SHARE" | "KEY"));
        }
        let next = tokens.get(index + 1).map(|next| next.word.as_str());
        match word {
            // `SELECT … INTO tabla|OUTFILE|@var`, `INSERT/REPLACE/MERGE … INTO`.
            "INTO" => return true,
            // `REPLACE INTO t …` / `REPLACE t SET …`; `REPLACE(texto, …)` es una función de lectura.
            "REPLACE" => return index == 0 || next == Some("INTO"),
            // `LOAD DATA|XML …` de MySQL y `LOAD 'librería'` de PostgreSQL.
            "LOAD" => return index == 0 || matches!(next, Some("DATA" | "XML")),
            // `EXECUTE plan(…)` ejecuta una sentencia preparada que puede mutar.
            "EXECUTE" | "EXEC" => return index == 0,
            _ => {}
        }
        if word == "SHARE" {
            // `FOR KEY SHARE` y `FOR SHARE` bloquean filas: son escrituras conservadoras.
            return tokens[..index]
                .iter()
                .any(|previous| previous.word == "FOR");
        }
        WRITE_KEYWORDS.contains(&word)
    })
}

fn is_destructive(tokens: &[Token]) -> bool {
    let schema_change = ["DROP", "TRUNCATE", "ALTER"]
        .iter()
        .any(|word| has_word(tokens, word));
    // `DELETE`/`UPDATE` sin `WHERE` de primer nivel borran o reescriben toda la tabla. Un
    // `WHERE` solo dentro de una subconsulta no protege la sentencia principal. No cuentan las
    // cláusulas `FOR UPDATE` ni `ON DELETE/UPDATE` de una clave foránea.
    let unguarded = has_mutating_write(tokens)
        && !tokens
            .iter()
            .any(|token| token.depth == 0 && token.word == "WHERE");
    let flush = has_word(tokens, "FLUSHALL") || has_word(tokens, "FLUSHDB");
    let config_set = has_word(tokens, "CONFIG") && has_word(tokens, "SET");
    let cte_write = tokens.first().is_some_and(|token| token.word == "WITH")
        && has_write_keyword(tokens, false);
    let explain_analyze = has_word(tokens, "EXPLAIN") && has_word(tokens, "ANALYZE");
    let explain_write = explain_analyze && has_write_keyword(tokens, false);

    schema_change || unguarded || flush || config_set || cte_write || explain_write
}

/// `DELETE`/`UPDATE` que mutan filas, excluyendo `FOR UPDATE` y `ON DELETE/UPDATE`.
fn has_mutating_write(tokens: &[Token]) -> bool {
    tokens.iter().enumerate().any(|(index, token)| {
        if !matches!(token.word.as_str(), "DELETE" | "UPDATE") {
            return false;
        }
        index
            .checked_sub(1)
            .and_then(|previous| tokens.get(previous))
            .is_none_or(|previous| !matches!(previous.word.as_str(), "FOR" | "ON" | "KEY"))
    })
}

fn is_word_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_word_part(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Devuelve el índice justo después del `$tag$` de cierre, o `None` si el tag no cierra.
///
/// `start` debe apuntar a un `$`. Se usa tanto en el tokenizador como en el divisor de scripts;
/// así `$$DROP TABLE t$$` se trata como un literal y no como una escritura.
pub(crate) fn dollar_quote_end(bytes: &[u8], start: usize) -> Option<usize> {
    if bytes.get(start) != Some(&b'$') {
        return None;
    }
    let mut cursor = start + 1;
    while cursor < bytes.len() && is_word_part(bytes[cursor]) {
        cursor += 1;
    }
    if bytes.get(cursor) != Some(&b'$') {
        return None;
    }
    let tag = &bytes[start..=cursor];
    let body_start = cursor + 1;
    let mut search = body_start;
    while search + tag.len() <= bytes.len() {
        if &bytes[search..search + tag.len()] == tag {
            return Some(search + tag.len());
        }
        search += 1;
    }
    None
}

/// Trocea en palabras ignorando comentarios, literales y bloques `$tag$`; guarda la profundidad
/// de paréntesis.
fn tokenize(sql: &str) -> Vec<Token> {
    let bytes = sql.as_bytes();
    let mut tokens = Vec::new();
    let mut depth: u32 = 0;
    let mut index = 0usize;

    while index < bytes.len() {
        match bytes[index] {
            quote @ (b'\'' | b'"' | b'`') => {
                index += 1;
                while index < bytes.len() {
                    if bytes[index] == b'\\' && index + 1 < bytes.len() {
                        // Escape por barra invertida: consumir de más es conservador.
                        index += 2;
                    } else if bytes[index] == quote {
                        if index + 1 < bytes.len() && bytes[index + 1] == quote {
                            // Comilla duplicada: sigue dentro del literal.
                            index += 2;
                        } else {
                            index += 1;
                            break;
                        }
                    } else {
                        index += 1;
                    }
                }
            }
            b'$' => match dollar_quote_end(bytes, index) {
                Some(end) => index = end,
                None => index += 1,
            },
            b'-' if bytes.get(index + 1) == Some(&b'-') => {
                index += 2;
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
            }
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                index = block_comment_end(bytes, index);
            }
            b'(' => {
                depth = depth.saturating_add(1);
                index += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                index += 1;
            }
            byte if is_word_start(byte) => {
                let start = index;
                index += 1;
                while index < bytes.len() && is_word_part(bytes[index]) {
                    index += 1;
                }
                tokens.push(Token {
                    word: sql[start..index].to_ascii_uppercase(),
                    depth,
                });
            }
            _ => index += 1,
        }
    }

    tokens
}

/// Índice después del `*/` de cierre; admite comentarios de bloque anidados.
pub(crate) fn block_comment_end(bytes: &[u8], start: usize) -> usize {
    let mut depth = 1u32;
    let mut index = start + 2;
    while index + 1 < bytes.len() {
        if bytes[index] == b'/' && bytes[index + 1] == b'*' {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_06_2_classifies_statements_by_their_first_keyword() {
        let cases = [
            ("SELECT * FROM customers", StatementKind::Select),
            ("  select 1", StatementKind::Select),
            (
                "WITH active AS (SELECT 1) SELECT * FROM active",
                StatementKind::Select,
            ),
            ("SHOW TABLES", StatementKind::Select),
            ("EXPLAIN ANALYZE SELECT 1", StatementKind::Select),
            ("PRAGMA table_info(customers)", StatementKind::Select),
            ("DESCRIBE customers", StatementKind::Select),
            ("INSERT INTO customers VALUES (1)", StatementKind::Insert),
            ("UPDATE customers SET name = 'Ana'", StatementKind::Update),
            ("DELETE FROM customers", StatementKind::Delete),
            ("CREATE TABLE customers (id INT)", StatementKind::Ddl),
            (
                "ALTER TABLE customers ADD COLUMN age INT",
                StatementKind::Ddl,
            ),
            ("DROP TABLE customers", StatementKind::Ddl),
            ("TRUNCATE TABLE customers", StatementKind::Ddl),
            ("RENAME TABLE customers TO clients", StatementKind::Ddl),
            ("BEGIN", StatementKind::Other),
        ];

        for (sql, expected) in cases {
            let statement = SqlStatement::new(sql).expect("sentencia válida");
            assert_eq!(statement.kind(), expected, "SQL: {sql}");
        }
    }

    #[test]
    fn f_06_2_ignores_leading_comments_and_whitespace() {
        let statement =
            SqlStatement::new("  -- comentario de línea\n  /* y de bloque */\n\tSELECT 1")
                .expect("sentencia válida");

        assert_eq!(statement.kind(), StatementKind::Select);
        assert_eq!(
            statement.text(),
            "-- comentario de línea\n  /* y de bloque */\n\tSELECT 1"
        );
    }

    #[test]
    fn f_06_2_rejects_a_blank_statement() {
        let error = SqlStatement::new("   \n\t  ").expect_err("sentencia vacía");

        assert_eq!(error.code(), "query.empty");
    }

    #[test]
    fn f_06_2_write_kinds_are_the_mutating_ones() {
        assert!(StatementKind::Insert.is_write());
        assert!(StatementKind::Update.is_write());
        assert!(StatementKind::Delete.is_write());
        assert!(StatementKind::Ddl.is_write());
        assert!(!StatementKind::Select.is_write());
        assert!(!StatementKind::Other.is_write());
    }

    #[test]
    fn f_06_4_marks_schema_changes_and_unguarded_writes_as_destructive() {
        let destructive = [
            "DROP TABLE customers",
            "DROP INDEX customers_email",
            "TRUNCATE customers",
            "ALTER TABLE customers DROP COLUMN email",
            "DELETE FROM customers",
            "UPDATE customers SET active = false",
            "DELETE FROM customers -- sin where real",
            "FLUSHALL",
            "flushdb",
            "UPDATE customers SET name = 'where'",
            "UPDATE customers SET id = (SELECT max(id) FROM orders WHERE orders.customer_id = 1)",
        ];

        for sql in destructive {
            let statement = SqlStatement::new(sql).expect("sentencia válida");
            assert!(
                statement.is_destructive(),
                "debería pedir confirmación: {sql}"
            );
        }
    }

    #[test]
    fn f_06_4_does_not_flag_guarded_writes_or_reads() {
        let safe = [
            "SELECT * FROM customers",
            "INSERT INTO customers VALUES (1)",
            "CREATE TABLE customers (id INT)",
            "RENAME TABLE customers TO clients",
            "DELETE FROM customers WHERE id = 1",
            "UPDATE customers SET active = false WHERE id = 1",
            "DELETE FROM customers WHERE id IN (SELECT id FROM orders WHERE active)",
        ];

        for sql in safe {
            let statement = SqlStatement::new(sql).expect("sentencia válida");
            assert!(
                !statement.is_destructive(),
                "no debería pedir confirmación: {sql}"
            );
        }
    }

    #[test]
    fn f_07_8_write_scan_covers_every_keyword_not_just_the_first() {
        let writes = [
            "SELECT 1; DELETE FROM customers",
            "SELECT 1 -- x\n; DELETE FROM customers",
            "WITH removed AS (DELETE FROM customers RETURNING *) SELECT * FROM removed",
            "EXPLAIN ANALYZE DELETE FROM customers",
            "SELECT nextval('order_seq')",
            "SELECT currval('order_seq')",
            "SELECT setval('order_seq', 10)",
            "SELECT * FROM customers FOR UPDATE",
            "SELECT * FROM customers FOR SHARE",
            "SELECT pg_terminate_backend(42)",
            "SELECT pg_cancel_backend(42)",
            "GRANT ALL ON customers TO ana",
            "CALL rotate_partitions()",
            "DO $$ BEGIN DELETE FROM customers; END $$",
            "COPY customers FROM '/tmp/customers.csv'",
            "VACUUM customers",
            "CONFIG SET appendonly yes",
        ];

        for sql in writes {
            let statement = SqlStatement::new(sql).expect("sentencia válida");
            assert!(statement.is_write(), "debería ser escritura: {sql}");
        }
    }

    /// #48 · `REPLACE`, `SELECT … INTO`, `LOAD DATA` y `EXECUTE` mutan datos o archivos.
    #[test]
    fn f_07_8_write_scan_detects_replace_select_into_load_and_execute() {
        let writes = [
            "REPLACE INTO customers (id, name) VALUES (1, 'Ana')",
            "REPLACE customers SET name = 'Ana'",
            "SELECT * INTO archived_customers FROM customers",
            "SELECT * FROM customers INTO OUTFILE '/tmp/customers.csv'",
            "SELECT name INTO @name FROM customers LIMIT 1",
            "LOAD DATA INFILE '/tmp/customers.csv' INTO TABLE customers",
            "LOAD DATA LOCAL INFILE 'c.csv' REPLACE INTO TABLE customers",
            "LOAD XML INFILE '/tmp/c.xml' INTO TABLE customers",
            "LOAD 'auto_explain'",
            "EXECUTE purge_customers(1)",
            "ANALYZE customers",
        ];

        for sql in writes {
            let statement = SqlStatement::new(sql).expect("sentencia válida");
            assert!(statement.is_write(), "debería ser escritura: {sql}");
        }
    }

    /// #48 · `EXPLAIN ANALYZE SELECT` solo lee; `REPLACE(...)` como función de texto tampoco escribe.
    #[test]
    fn f_07_8_explain_analyze_select_and_replace_function_are_reads() {
        let reads = [
            "EXPLAIN ANALYZE SELECT * FROM customers",
            "EXPLAIN (ANALYZE, BUFFERS) SELECT * FROM customers",
            "EXPLAIN ANALYZE WITH active AS (SELECT 1) SELECT * FROM active",
            "SELECT REPLACE(name, 'a', 'b') FROM customers",
            "SELECT * FROM customers WHERE REPLACE(phone, ' ', '') = '600'",
            "SELECT payload FROM jobs WHERE kind = 'load'",
        ];

        for sql in reads {
            let statement = SqlStatement::new(sql).expect("sentencia válida");
            assert!(!statement.is_write(), "no debería ser escritura: {sql}");
        }
    }

    #[test]
    fn f_07_8_write_scan_ignores_strings_comments_and_dollar_blocks() {
        let reads = [
            "SELECT 'DELETE FROM customers' AS note",
            "SELECT 1 -- DELETE FROM customers",
            "SELECT 1 /* DROP TABLE customers */",
            "SELECT $$DELETE FROM customers$$",
            "SELECT $tag$ INSERT INTO customers VALUES (1) $tag$",
            "SELECT \"delete\" FROM customers",
        ];

        for sql in reads {
            let statement = SqlStatement::new(sql).expect("sentencia válida");
            assert!(!statement.is_write(), "no debería ser escritura: {sql}");
        }
    }

    #[test]
    fn f_07_8_destructive_detection_follows_writes_inside_ctes_and_explain() {
        let destructive = [
            "WITH removed AS (DELETE FROM customers WHERE id = 1 RETURNING *) SELECT * FROM removed",
            "EXPLAIN ANALYZE DELETE FROM customers WHERE id = 1",
            "EXPLAIN ANALYZE UPDATE customers SET active = false WHERE id = 1",
            "CONFIG SET appendonly yes",
            "DELETE FROM customers WHERE id = 1; DROP TABLE customers",
        ];

        for sql in destructive {
            let statement = SqlStatement::new(sql).expect("sentencia válida");
            assert!(statement.is_destructive(), "debería ser destructiva: {sql}");
        }

        let safe = [
            "EXPLAIN ANALYZE SELECT 1",
            "WITH active AS (SELECT 1) SELECT * FROM active",
            "SELECT * FROM customers FOR UPDATE",
            "SELECT * FROM customers FOR NO KEY UPDATE",
            "CREATE TABLE orders (id INT REFERENCES customers(id) ON DELETE CASCADE)",
        ];

        for sql in safe {
            let statement = SqlStatement::new(sql).expect("sentencia válida");
            assert!(
                !statement.is_destructive(),
                "no debería ser destructiva: {sql}"
            );
        }
    }

    #[test]
    fn f_07_8_statement_keeps_a_trimmed_byte_range() {
        let statement = SqlStatement::new("  SELECT 1  ").expect("sentencia");
        assert_eq!(statement.text(), "SELECT 1");
        assert_eq!(statement.range(), 2..10);
    }
}
