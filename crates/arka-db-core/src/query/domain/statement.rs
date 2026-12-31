// SPDX-License-Identifier: GPL-3.0-or-later

//! Clasificación de sentencias y detección conservadora de SQL destructivo (F-06.2, F-06.4, F-07.8).

use std::ops::Range;

use crate::shared::{AppResult, DomainError};

use super::syntax::{is_word_start, word_end, SqlSyntax};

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

/// Efecto de una sentencia sobre la transacción de la sesión (ADR-0019).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransactionControl {
    Opens,
    Closes,
}

/// Sentencia SQL ya validada y clasificada.
///
/// `range` son offsets de **bytes UTF-8** sobre el texto original del script. La UI debe usar el
/// mismo criterio al resaltar; para texto ASCII coinciden con los índices de caracteres.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlStatement {
    text: String,
    kind: StatementKind,
    write: bool,
    destructive: bool,
    transaction: Option<TransactionControl>,
    switches_database: bool,
    range: Range<usize>,
}

impl SqlStatement {
    /// Recorta la sentencia, detecta su primer keyword (ignorando comentarios y espacios) y la clasifica.
    pub fn new(text: impl Into<String>) -> AppResult<Self> {
        let raw = text.into();
        let trimmed = raw.trim();
        let start = raw.len() - raw.trim_start().len();
        let range = start..start + trimmed.len();
        Self::with_range(trimmed.to_owned(), range, SqlSyntax::Generic)
    }

    /// Construye una sentencia que ya vive dentro de un script, conservando su rango original.
    pub(crate) fn with_range(
        text: String,
        range: Range<usize>,
        syntax: SqlSyntax,
    ) -> AppResult<Self> {
        if text.trim().is_empty() {
            return Err(DomainError::new(
                "query.empty",
                "La sentencia SQL está vacía",
            ));
        }

        let tokens = tokenize(&text, syntax);
        let keyword = tokens
            .first()
            .map(|token| token.word.clone())
            .unwrap_or_default();
        let kind = classify(&keyword);
        let write = kind.is_write() || has_write_keyword(&tokens);
        let destructive = is_destructive(&tokens);
        let transaction = transaction_control(&tokens);
        let switches_database = keyword == "USE";

        Ok(Self {
            text,
            kind,
            write,
            destructive,
            transaction,
            switches_database,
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
        self.write
    }

    /// `BEGIN`/`START TRANSACTION` abren; `COMMIT`/`ROLLBACK`/`END`/`ABORT` cierran.
    pub fn transaction_control(&self) -> Option<TransactionControl> {
        self.transaction
    }

    /// `USE otra_base` (MySQL/MariaDB).
    pub fn switches_database(&self) -> bool {
        self.switches_database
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
    /// Primera palabra de una sentencia (también tras un `;` interno).
    leading: bool,
    /// Va detrás de un punto: `t.update` nombra una columna, no una sentencia.
    qualified: bool,
}

/// `true` si el texto contiene al menos una palabra SQL (ignora comentarios y literales).
pub(crate) fn has_sql_tokens(sql: &str, syntax: SqlSyntax) -> bool {
    !tokenize(sql, syntax).is_empty()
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

/// Keywords que mutan datos o esquema aparezcan donde aparezcan (CTE, `EXPLAIN ANALYZE`…).
const WRITE_ANYWHERE: &[&str] = &[
    "INSERT", "UPDATE", "DELETE", "MERGE", "CREATE", "ALTER", "DROP", "TRUNCATE",
];

/// Sentencias que mutan datos, configuración o el servidor. Solo cuentan al principio: `copy`,
/// `do` o `config` son nombres de columna habituales en una lectura.
const WRITE_LEADING: &[&str] = &[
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
    "REPLACE",
    "LOAD",
    "EXECUTE",
    "EXEC",
    "REFRESH",
    "COMMENT",
    "SECURITY",
    "REASSIGN",
    "IMPORT",
    "LOCK",
    "KILL",
    "FLUSH",
    "RESET",
    "DISCARD",
    "PURGE",
    "OPTIMIZE",
    "REPAIR",
    "INSTALL",
    "UNINSTALL",
    "ATTACH",
    "DETACH",
    "RENAME",
    "SHUTDOWN",
];

/// Funciones con efectos que se pueden llamar desde un `SELECT`.
const WRITE_FUNCTIONS: &[&str] = &[
    "NEXTVAL",
    "CURRVAL",
    "SETVAL",
    "SET_CONFIG",
    "PG_TERMINATE_BACKEND",
    "PG_CANCEL_BACKEND",
];

fn has_word(tokens: &[Token], word: &str) -> bool {
    tokens
        .iter()
        .any(|token| !token.qualified && token.word == word)
}

/// `true` si hay dos palabras seguidas, como `READ WRITE`.
fn has_pair(tokens: &[Token], first: &str, second: &str) -> bool {
    tokens
        .windows(2)
        .any(|pair| pair[0].word == first && pair[1].word == second)
}

fn has_write_keyword(tokens: &[Token]) -> bool {
    tokens.iter().enumerate().any(|(index, token)| {
        let word = token.word.as_str();
        if WRITE_FUNCTIONS.contains(&word) {
            return true;
        }
        if token.qualified {
            return false;
        }
        let next = tokens.get(index + 1).map(|next| next.word.as_str());
        if token.leading {
            if WRITE_LEADING.contains(&word) {
                return true;
            }
            if matches!(word, "SET" | "BEGIN" | "START") {
                return changes_server_or_mode(&tokens[index..]);
            }
        }
        match word {
            // `SELECT … INTO tabla|OUTFILE|@var`, `INSERT/REPLACE/MERGE … INTO`.
            "INTO" => true,
            "REPLACE" => next == Some("INTO"),
            "LOAD" => matches!(next, Some("DATA" | "XML")),
            // `FOR UPDATE|SHARE|KEY SHARE` bloquean filas: escrituras conservadoras.
            "FOR" => matches!(next, Some("UPDATE" | "SHARE" | "KEY" | "NO")),
            // `SHOW CREATE TABLE` solo describe.
            "CREATE" => !tokens[..index]
                .last()
                .is_some_and(|previous| previous.leading && previous.word == "SHOW"),
            _ => WRITE_ANYWHERE.contains(&word),
        }
    })
}

/// `SET`/`BEGIN`/`START` que tocan el servidor entero o levantan la solo lectura (ADR-0019).
///
/// `SET search_path`, `SET @x = 1` o `BEGIN` a secas solo afectan a la sesión del usuario.
fn changes_server_or_mode(tokens: &[Token]) -> bool {
    has_pair(tokens, "READ", "WRITE")
        || tokens.iter().any(|token| {
            matches!(
                token.word.as_str(),
                "GLOBAL"
                    | "PERSIST"
                    | "PERSIST_ONLY"
                    | "PASSWORD"
                    | "DEFAULT_TRANSACTION_READ_ONLY"
                    | "TRANSACTION_READ_ONLY"
                    | "TX_READ_ONLY"
            )
        })
}

fn transaction_control(tokens: &[Token]) -> Option<TransactionControl> {
    let second = tokens.get(1).map(|token| token.word.as_str());
    match tokens.first()?.word.as_str() {
        // `BEGIN NOT ATOMIC` es un bloque de MariaDB, no una transacción.
        "BEGIN" if second != Some("NOT") => Some(TransactionControl::Opens),
        "START" if second == Some("TRANSACTION") => Some(TransactionControl::Opens),
        "COMMIT" | "ROLLBACK" | "END" | "ABORT"
            if !has_word(tokens, "TO") && !has_pair(tokens, "AND", "CHAIN") =>
        {
            Some(TransactionControl::Closes)
        }
        _ => None,
    }
}

fn is_destructive(tokens: &[Token]) -> bool {
    let first = tokens.first().map(|token| token.word.as_str());
    let schema_change = first != Some("SHOW")
        && ["DROP", "TRUNCATE", "ALTER"]
            .iter()
            .any(|word| has_word(tokens, word));
    // `DELETE`/`UPDATE` sin `WHERE` de primer nivel borran o reescriben toda la tabla. Un
    // `WHERE` solo dentro de una subconsulta no protege la sentencia principal. No cuentan las
    // cláusulas `FOR UPDATE`, `ON DELETE/UPDATE` ni el cuerpo de una rutina que se está creando.
    let unguarded = first != Some("CREATE")
        && has_mutating_write(tokens)
        && !tokens
            .iter()
            .any(|token| token.depth == 0 && token.word == "WHERE");
    let flush = has_word(tokens, "FLUSHALL") || has_word(tokens, "FLUSHDB");
    let config_set = first == Some("CONFIG") && has_word(tokens, "SET");
    let cte_write = first == Some("WITH") && has_write_keyword(tokens);
    let explain_write =
        first == Some("EXPLAIN") && has_word(tokens, "ANALYZE") && has_write_keyword(tokens);

    schema_change || unguarded || flush || config_set || cte_write || explain_write
}

/// `DELETE`/`UPDATE` que mutan filas, excluyendo `FOR UPDATE`, `ON DELETE/UPDATE` y los upserts
/// (`ON CONFLICT DO UPDATE`, `ON DUPLICATE KEY UPDATE`), que solo tocan la fila en conflicto.
fn has_mutating_write(tokens: &[Token]) -> bool {
    tokens.iter().enumerate().any(|(index, token)| {
        if token.qualified || !matches!(token.word.as_str(), "DELETE" | "UPDATE") {
            return false;
        }
        index
            .checked_sub(1)
            .and_then(|previous| tokens.get(previous))
            .is_none_or(|previous| !matches!(previous.word.as_str(), "FOR" | "ON" | "KEY" | "DO"))
    })
}

/// Trocea en palabras ignorando comentarios y literales; guarda la profundidad de paréntesis.
fn tokenize(sql: &str, syntax: SqlSyntax) -> Vec<Token> {
    let bytes = sql.as_bytes();
    let mut tokens = Vec::new();
    let mut depth: u32 = 0;
    let mut leading = true;
    let mut index = 0usize;

    while index < bytes.len() {
        if let Some(end) = syntax.opaque_end(bytes, index) {
            index = end;
            continue;
        }
        match bytes[index] {
            b'(' => {
                depth = depth.saturating_add(1);
                index += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                index += 1;
            }
            b';' => {
                leading = true;
                index += 1;
            }
            byte if is_word_start(byte) => {
                let end = word_end(bytes, index);
                tokens.push(Token {
                    word: sql[index..end].to_ascii_uppercase(),
                    depth,
                    leading: std::mem::take(&mut leading),
                    qualified: index > 0 && bytes[index - 1] == b'.',
                });
                index = end;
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

    fn with(syntax: SqlSyntax, sql: &str) -> SqlStatement {
        SqlStatement::with_range(sql.to_owned(), 0..sql.len(), syntax).expect("sentencia")
    }

    /// ADR-0019 · Palabras de sentencia usadas como nombres, y descripciones, no escriben.
    #[test]
    fn f_06_4_identifiers_and_show_create_are_reads() {
        for sql in [
            "SELECT 1 AS copy",
            "SELECT config, call FROM settings",
            "SELECT t.update, t.delete FROM t",
            "SHOW CREATE TABLE customers",
            "SET @a := 5",
            "SET search_path TO ventas",
            "BEGIN",
            "SELECT @@session.transaction_read_only",
        ] {
            let statement = SqlStatement::new(sql).expect("sentencia");
            assert!(!statement.is_write(), "no debería ser escritura: {sql}");
            assert!(!statement.is_destructive(), "no es destructiva: {sql}");
        }
    }

    /// ADR-0019 · Levantar la solo lectura o tocar el servidor es una escritura.
    #[test]
    fn f_06_4_changing_the_read_only_mode_or_the_server_is_a_write() {
        for sql in [
            "SET default_transaction_read_only = off",
            "SET SESSION TRANSACTION READ WRITE",
            "SET SESSION CHARACTERISTICS AS TRANSACTION READ WRITE",
            "BEGIN READ WRITE",
            "START TRANSACTION READ WRITE",
            "SET GLOBAL max_connections = 1",
            "SELECT set_config('default_transaction_read_only', 'off', false)",
            "RESET default_transaction_read_only",
            "DISCARD ALL",
            "KILL 42",
            "REFRESH MATERIALIZED VIEW ventas",
            "SELECT pg_catalog.setval('s', 1)",
        ] {
            assert!(
                SqlStatement::new(sql).expect("sentencia").is_write(),
                "debería ser escritura: {sql}"
            );
        }
    }

    #[test]
    fn f_06_4_transaction_control_is_recognised() {
        let cases = [
            ("BEGIN", Some(TransactionControl::Opens)),
            ("-- x\nstart transaction", Some(TransactionControl::Opens)),
            ("BEGIN NOT ATOMIC SELECT 1; END", None),
            ("COMMIT", Some(TransactionControl::Closes)),
            ("ROLLBACK", Some(TransactionControl::Closes)),
            ("ROLLBACK TO SAVEPOINT a", None),
            ("COMMIT AND CHAIN", None),
            ("SELECT 1", None),
        ];
        for (sql, expected) in cases {
            let statement = SqlStatement::new(sql).expect("sentencia");
            assert_eq!(statement.transaction_control(), expected, "{sql}");
        }
        assert!(SqlStatement::new("USE ventas")
            .expect("sql")
            .switches_database());
    }

    #[test]
    fn f_06_4_upserts_do_not_ask_for_confirmation() {
        for sql in [
            "INSERT INTO t VALUES (1) ON CONFLICT (id) DO UPDATE SET v = 'z'",
            "INSERT INTO t VALUES (1) ON DUPLICATE KEY UPDATE v = 'z'",
        ] {
            let statement = SqlStatement::new(sql).expect("sentencia");
            assert!(statement.is_write() && !statement.is_destructive(), "{sql}");
        }
    }

    #[test]
    fn f_06_4_mysql_executable_comments_are_code() {
        let hidden = with(SqlSyntax::MySql, "/*!50000 DELETE */ /*M! FROM */ t");
        assert!(hidden.is_write() && hidden.is_destructive());
        assert!(!with(SqlSyntax::Postgres, "SELECT 1 /*!50000 DELETE */").is_write());
    }
}
