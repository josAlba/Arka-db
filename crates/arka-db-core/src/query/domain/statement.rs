// SPDX-License-Identifier: GPL-3.0-or-later

//! Clasificación de sentencias y detección conservadora de SQL destructivo (F-06.2, F-06.4).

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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlStatement {
    text: String,
    kind: StatementKind,
    destructive: bool,
}

impl SqlStatement {
    /// Recorta la sentencia, detecta su primer keyword (ignorando comentarios y espacios) y la clasifica.
    pub fn new(text: impl Into<String>) -> AppResult<Self> {
        let text = text.into();
        let trimmed = text.trim();

        if trimmed.is_empty() {
            return Err(DomainError::new(
                "query.empty",
                "La sentencia SQL está vacía",
            ));
        }

        let tokens = tokenize(trimmed);
        let keyword = tokens
            .first()
            .map(|token| token.word.clone())
            .unwrap_or_default();
        let kind = classify(&keyword);
        let destructive = is_destructive(kind, &keyword, &tokens);

        Ok(Self {
            text: trimmed.to_owned(),
            kind,
            destructive,
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn kind(&self) -> StatementKind {
        self.kind
    }

    pub fn is_write(&self) -> bool {
        self.kind.is_write()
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

fn is_destructive(kind: StatementKind, keyword: &str, tokens: &[Token]) -> bool {
    match kind {
        // Un DDL conocido y no destructivo (`CREATE`, `RENAME`) no pide confirmación.
        StatementKind::Ddl => match keyword {
            "DROP" | "TRUNCATE" | "ALTER" => true,
            "CREATE" | "RENAME" => false,
            _ => true,
        },
        // `DELETE`/`UPDATE` sin `WHERE` de primer nivel borran o reescriben toda la tabla.
        StatementKind::Delete | StatementKind::Update => !tokens
            .iter()
            .any(|token| token.depth == 0 && token.word == "WHERE"),
        StatementKind::Other => matches!(keyword, "FLUSHALL" | "FLUSHDB"),
        StatementKind::Select | StatementKind::Insert => false,
    }
}

fn is_word_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_word_part(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Trocea en palabras ignorando comentarios y literales; guarda la profundidad de paréntesis.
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
            b'-' if bytes.get(index + 1) == Some(&b'-') => {
                index += 2;
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
            }
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                index += 2;
                while index + 1 < bytes.len() && !(bytes[index] == b'*' && bytes[index + 1] == b'/')
                {
                    index += 1;
                }
                index = (index + 2).min(bytes.len());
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
}
