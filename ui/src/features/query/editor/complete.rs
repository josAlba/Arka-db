// SPDX-License-Identifier: GPL-3.0-or-later

//! Autocompletado SQL puro: recibe el catálogo ya cargado y devuelve sugerencias.
//!
//! No conoce Tauri ni el motor y nunca inventa tablas: sin catálogo solo ofrece palabras clave,
//! funciones y tipos del dialecto.

use std::collections::{HashMap, HashSet};

use arka_db_contract::catalog::{DatabaseDto, TableDto, TableKindDto};

use super::dialect::SqlDialect;
use crate::features::query::model::{utf16_len, utf16_to_byte};
use crate::features::query::sql_text::{identifier, identifier_quote, quote_identifier};
use crate::i18n::{t, tf};

/// Número máximo de sugerencias que se pintan a la vez.
pub const MAX_SUGGESTIONS: usize = 50;

/// Tipo de objeto sugerido; decide el icono y el detalle del popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SuggestionKind {
    Table,
    View,
    Column,
    Keyword,
    Function,
    Type,
}

impl SuggestionKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Table => t("editor.kind.table"),
            Self::View => t("editor.kind.view"),
            Self::Column => t("editor.kind.column"),
            Self::Keyword => t("editor.kind.keyword"),
            Self::Function => t("editor.kind.function"),
            Self::Type => t("editor.kind.type"),
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Table => "▦",
            Self::View => "▤",
            Self::Column => "•",
            Self::Keyword => "K",
            Self::Function => "ƒ",
            Self::Type => "T",
        }
    }
}

/// Sugerencia lista para insertar; `insert` es el texto que sustituye al prefijo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub label: String,
    pub kind: SuggestionKind,
    pub insert: String,
    pub detail: String,
}

struct Candidate {
    suggestion: Suggestion,
    matched: u8,
    rank: u8,
    order: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Context {
    Tables,
    Columns,
    Everything,
}

impl Context {
    fn table_rank(self) -> u8 {
        match self {
            Self::Tables => 0,
            Self::Columns => 2,
            Self::Everything => 0,
        }
    }

    fn column_rank(self) -> u8 {
        match self {
            Self::Tables => 2,
            Self::Columns => 0,
            Self::Everything => 1,
        }
    }

    fn keyword_rank(self) -> u8 {
        match self {
            Self::Tables | Self::Columns => 3,
            Self::Everything => 2,
        }
    }

    fn function_rank(self) -> u8 {
        match self {
            Self::Tables => 4,
            Self::Columns => 1,
            Self::Everything => 3,
        }
    }

    fn type_rank(self) -> u8 {
        match self {
            Self::Tables | Self::Columns => 5,
            Self::Everything => 4,
        }
    }
}

/// Texto del prefijo que se está completando (identificadores `[A-Za-z0-9_$]`).
pub fn completion_prefix(sql: &str, cursor_utf16: usize) -> &str {
    let cursor = utf16_to_byte(sql, cursor_utf16).min(sql.len());
    let start = prefix_start(sql, cursor);
    &sql[start..cursor]
}

/// Sugerencias para el cursor, ordenadas por coincidencia y contexto.
pub fn suggest(
    sql: &str,
    cursor_utf16: usize,
    database: Option<&DatabaseDto>,
    dialect: SqlDialect,
) -> Vec<Suggestion> {
    let cursor = utf16_to_byte(sql, cursor_utf16).min(sql.len());
    let start = prefix_start(sql, cursor);
    // Con la comilla ya abierta (`"Ord`) solo caben identificadores.
    let quoted = sql[..start].ends_with(identifier_quote(dialect));
    let name_start = start - usize::from(quoted);
    let mut out = Candidates {
        prefix: sql[start..cursor].to_lowercase(),
        dialect,
        quoted,
        items: Vec::new(),
    };
    let qualifier = qualifier_before(sql, name_start);
    let context = context_before(sql, name_start);

    if let Some(qualifier) = qualifier {
        if let Some(database) = database {
            if let Some(schema) = find_schema(database, &qualifier) {
                out.push_tables(database, Some(schema), 0);
            } else if let Some(table) = resolve_table(database, &qualifier, sql) {
                out.push_columns_of(table, 0);
            }
        }
    } else {
        if let Some(database) = database {
            out.push_tables(database, None, context.table_rank());
            out.push_columns(database, context.column_rank());
        }
        if !quoted {
            out.push_words(
                dialect.keywords(),
                SuggestionKind::Keyword,
                context.keyword_rank(),
            );
            out.push_words(
                dialect.functions(),
                SuggestionKind::Function,
                context.function_rank(),
            );
            out.push_words(dialect.types(), SuggestionKind::Type, context.type_rank());
        }
    }

    rank(out.items)
}

/// `true` si aceptar la sugerencia no cambiaría nada: la palabra ya está escrita entera. En ese
/// caso `Enter` es un salto de línea, no una aceptación.
pub fn already_written(sql: &str, cursor_utf16: usize, suggestion: &Suggestion) -> bool {
    completion_prefix(sql, cursor_utf16).eq_ignore_ascii_case(&suggestion.insert)
}

/// Aplica una sugerencia en el rango del prefijo y devuelve el texto y el caret (UTF-16).
pub fn apply_suggestion(
    sql: &str,
    cursor_utf16: usize,
    suggestion: &Suggestion,
) -> (String, usize) {
    let cursor = utf16_to_byte(sql, cursor_utf16).min(sql.len());
    let mut start = prefix_start(sql, cursor);
    // La comilla que ya había abierto la persona forma parte de lo que se sustituye.
    if let Some(quote) = suggestion
        .insert
        .chars()
        .next()
        .filter(|c| "\"`".contains(*c))
    {
        if sql[..start].ends_with(quote) {
            start -= quote.len_utf8();
        }
    }
    let prefix = utf16_len(&sql[..start]);

    let mut next = String::with_capacity(sql.len() + suggestion.insert.len());
    next.push_str(&sql[..start]);
    next.push_str(&suggestion.insert);
    next.push_str(&sql[cursor..]);

    let caret = prefix + utf16_len(&suggestion.insert);
    (next, caret)
}

fn prefix_start(sql: &str, cursor: usize) -> usize {
    let mut start = cursor;
    for (index, character) in sql[..cursor].char_indices().rev() {
        if is_word(character) {
            start = index;
        } else {
            break;
        }
    }
    start
}

fn is_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_' || character == '$'
}

fn qualifier_before(sql: &str, prefix_start: usize) -> Option<String> {
    let before = sql[..prefix_start].strip_suffix('.')?;
    if let Some(quote) = before.chars().next_back().filter(|c| "\"`".contains(*c)) {
        let inner = &before[..before.len() - 1];
        let open = inner.rfind(quote)?;
        return Some(inner[open + 1..].to_owned());
    }
    let start = before
        .char_indices()
        .rev()
        .take_while(|(_, character)| is_word(*character))
        .last()
        .map(|(index, _)| index)?;
    let qualifier = &before[start..];
    (!qualifier.is_empty()).then(|| qualifier.to_owned())
}

fn context_before(sql: &str, prefix_start: usize) -> Context {
    let tokens = scan_tokens(&sql[..prefix_start]);
    let last = tokens.iter().rev().find_map(|token| match token {
        SqlToken::Word(word) => Some(word.to_ascii_lowercase()),
        _ => None,
    });

    match last.as_deref() {
        Some("from" | "join" | "into" | "update" | "table") => Context::Tables,
        Some("select" | "where" | "having" | "by" | "on" | "set" | "and" | "or") => {
            Context::Columns
        }
        _ => Context::Everything,
    }
}

fn find_schema<'a>(database: &'a DatabaseDto, name: &str) -> Option<&'a str> {
    database
        .schemas
        .iter()
        .find(|schema| schema.name.eq_ignore_ascii_case(name))
        .map(|schema| schema.name.as_str())
}

fn resolve_table<'a>(
    database: &'a DatabaseDto,
    qualifier: &str,
    sql: &str,
) -> Option<&'a TableDto> {
    let aliases = aliases(sql);
    let key = qualifier.to_ascii_lowercase();
    let table = aliases.get(&key).cloned().unwrap_or(key);
    let name = table.rsplit('.').next().unwrap_or(&table);

    database
        .schemas
        .iter()
        .flat_map(|schema| &schema.tables)
        .find(|table| table.name.eq_ignore_ascii_case(name))
}

/// Sugerencias que casan con el prefijo. Filtrar al añadir evita formatear y ordenar miles de
/// columnas que se descartarían después.
struct Candidates {
    /// Prefijo en minúsculas.
    prefix: String,
    dialect: SqlDialect,
    /// La persona ya abrió la comilla: el identificador se inserta citado.
    quoted: bool,
    items: Vec<Candidate>,
}

impl Candidates {
    fn identifier(&self, name: &str) -> String {
        if self.quoted {
            quote_identifier(name, self.dialect)
        } else {
            identifier(name, self.dialect)
        }
    }

    fn push_tables(&mut self, database: &DatabaseDto, only_schema: Option<&str>, rank: u8) {
        // Tras `public.` el esquema ya está escrito: repetirlo daría `public.public.x`.
        let with_schema = only_schema.is_none() && !self.quoted && database.schemas.len() > 1;
        for schema in &database.schemas {
            if only_schema.is_some_and(|name| schema.name != name) {
                continue;
            }
            for table in &schema.tables {
                let Some(matched) = match_rank(&self.prefix, &table.name) else {
                    continue;
                };
                let name = self.identifier(&table.name);
                let (label, insert) = if with_schema {
                    (
                        format!("{}.{}", schema.name, table.name),
                        format!("{}.{name}", self.identifier(&schema.name)),
                    )
                } else {
                    (table.name.clone(), name)
                };
                let (kind, kind_label) = match table.kind {
                    TableKindDto::Table => (SuggestionKind::Table, t("editor.kind.table")),
                    TableKindDto::View => (SuggestionKind::View, t("editor.kind.view")),
                };
                self.items.push(Candidate {
                    suggestion: Suggestion {
                        label,
                        kind,
                        insert,
                        detail: tf(
                            "editor.table_detail",
                            &[
                                ("kind", kind_label),
                                ("columns", &table.columns.len().to_string()),
                            ],
                        ),
                    },
                    matched,
                    rank,
                    order: 0,
                });
            }
        }
    }

    fn push_columns(&mut self, database: &DatabaseDto, rank: u8) {
        let multiple_schemas = database.schemas.len() > 1;
        for schema in &database.schemas {
            for table in &schema.tables {
                for column in &table.columns {
                    let Some(matched) = match_rank(&self.prefix, &column.name) else {
                        continue;
                    };
                    let owner = if multiple_schemas {
                        format!("{}.{}", schema.name, table.name)
                    } else {
                        table.name.clone()
                    };
                    self.items.push(Candidate {
                        suggestion: Suggestion {
                            label: column.name.clone(),
                            kind: SuggestionKind::Column,
                            insert: self.identifier(&column.name),
                            detail: format!("{owner}.{} · {}", column.name, column.data_type),
                        },
                        matched,
                        rank,
                        order: 0,
                    });
                }
            }
        }
    }

    fn push_columns_of(&mut self, table: &TableDto, rank: u8) {
        for column in &table.columns {
            let Some(matched) = match_rank(&self.prefix, &column.name) else {
                continue;
            };
            let detail = if column.is_primary_key {
                format!("{} · PK", column.data_type)
            } else {
                column.data_type.clone()
            };
            self.items.push(Candidate {
                suggestion: Suggestion {
                    label: column.name.clone(),
                    kind: SuggestionKind::Column,
                    insert: self.identifier(&column.name),
                    detail,
                },
                matched,
                rank,
                order: 0,
            });
        }
    }

    fn push_words(&mut self, words: &'static [&'static str], kind: SuggestionKind, rank: u8) {
        for (order, word) in words.iter().enumerate() {
            let Some(matched) = match_rank(&self.prefix, word) else {
                continue;
            };
            let label = if kind == SuggestionKind::Keyword {
                word.to_uppercase()
            } else {
                (*word).to_owned()
            };
            self.items.push(Candidate {
                suggestion: Suggestion {
                    label: label.clone(),
                    kind,
                    insert: label,
                    detail: kind.label().to_owned(),
                },
                matched,
                rank,
                order: order as u32,
            });
        }
    }
}

fn rank(mut candidates: Vec<Candidate>) -> Vec<Suggestion> {
    candidates.sort_by_cached_key(|candidate| {
        (
            candidate.matched,
            candidate.rank,
            candidate.order,
            candidate.suggestion.label.to_lowercase(),
            candidate.suggestion.detail.clone(),
        )
    });

    let mut seen = HashSet::new();
    candidates
        .into_iter()
        .filter_map(|candidate| {
            let key = candidate.suggestion.label.to_lowercase();
            seen.insert(key).then_some(candidate.suggestion)
        })
        .take(MAX_SUGGESTIONS)
        .collect()
}

/// Calidad de la coincidencia con un prefijo ya en minúsculas: exacta, prefijo o contenida.
fn match_rank(prefix: &str, text: &str) -> Option<u8> {
    if prefix.is_empty() {
        return Some(0);
    }
    let text = text.to_lowercase();
    if text == prefix {
        Some(0)
    } else if text.starts_with(prefix) {
        Some(1)
    } else if text.contains(prefix) {
        Some(2)
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SqlToken {
    Word(String),
    Dot,
    Comma,
    LParen,
    RParen,
    SemiColon,
}

fn scan_tokens(sql: &str) -> Vec<SqlToken> {
    let mut tokens = Vec::new();
    let mut index = 0;

    while index < sql.len() {
        let character = sql[index..].chars().next().unwrap_or('\0');

        if character.is_whitespace() {
            index += character.len_utf8();
        } else if sql[index..].starts_with("--") {
            index = sql[index..]
                .find('\n')
                .map_or(sql.len(), |offset| index + offset);
        } else if sql[index..].starts_with("/*") {
            index = sql[index + 2..]
                .find("*/")
                .map_or(sql.len(), |offset| index + 2 + offset + 2);
        } else if matches!(character, '\'' | '"' | '`') {
            let end = skip_quoted(sql, index, character);
            // `"Pedidos"` nombra una tabla igual que `pedidos`; `'texto'` no.
            if character != '\'' && end > index + 2 {
                tokens.push(SqlToken::Word(sql[index + 1..end - 1].to_owned()));
            }
            index = end;
        } else if is_word(character) {
            let start = index;
            index += character.len_utf8();
            while index < sql.len() {
                let next = sql[index..].chars().next().unwrap_or('\0');
                if !is_word(next) {
                    break;
                }
                index += next.len_utf8();
            }
            tokens.push(SqlToken::Word(sql[start..index].to_owned()));
        } else {
            index += character.len_utf8();
            match character {
                '.' => tokens.push(SqlToken::Dot),
                ',' => tokens.push(SqlToken::Comma),
                '(' => tokens.push(SqlToken::LParen),
                ')' => tokens.push(SqlToken::RParen),
                ';' => tokens.push(SqlToken::SemiColon),
                _ => {}
            }
        }
    }

    tokens
}

fn skip_quoted(sql: &str, start: usize, quote: char) -> usize {
    let mut index = start + quote.len_utf8();
    while index < sql.len() {
        let character = sql[index..].chars().next().unwrap_or('\0');
        index += character.len_utf8();
        if character == quote {
            if sql[index..].starts_with(quote) {
                index += quote.len_utf8();
            } else {
                return index;
            }
        }
    }
    sql.len()
}

fn aliases(sql: &str) -> HashMap<String, String> {
    let tokens = scan_tokens(sql);
    let mut aliases = HashMap::new();
    let mut index = 0;

    while index < tokens.len() {
        let is_source = matches!(
            tokens.get(index),
            Some(SqlToken::Word(word))
                if word.eq_ignore_ascii_case("from") || word.eq_ignore_ascii_case("join")
        );
        if !is_source {
            index += 1;
            continue;
        }

        index += 1;
        let mut table: Option<String> = None;
        while let Some(SqlToken::Word(name)) = tokens.get(index) {
            table = Some(name.clone());
            index += 1;
            if !matches!(tokens.get(index), Some(SqlToken::Dot)) {
                break;
            }
            index += 1;
        }

        let Some(table) = table else {
            continue;
        };
        let table = table.to_ascii_lowercase();
        aliases
            .entry(table.clone())
            .or_insert_with(|| table.clone());

        if matches!(
            tokens.get(index),
            Some(SqlToken::Word(word)) if word.eq_ignore_ascii_case("as")
        ) {
            index += 1;
        }
        if let Some(SqlToken::Word(alias)) = tokens.get(index) {
            if !is_clause_word(alias) {
                aliases.insert(alias.to_ascii_lowercase(), table);
                index += 1;
            }
        }
    }

    aliases
}

fn is_clause_word(word: &str) -> bool {
    matches!(
        word.to_ascii_lowercase().as_str(),
        "where"
            | "join"
            | "left"
            | "right"
            | "inner"
            | "outer"
            | "full"
            | "cross"
            | "on"
            | "using"
            | "group"
            | "order"
            | "having"
            | "limit"
            | "offset"
            | "union"
            | "set"
            | "values"
            | "returning"
            | "natural"
            | "lateral"
            | "window"
            | "fetch"
            | "for"
            | "with"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::fixtures::shop;

    fn database() -> DatabaseDto {
        shop()
    }

    fn has(suggestions: &[Suggestion], label: &str, kind: SuggestionKind) -> bool {
        suggestions
            .iter()
            .any(|suggestion| suggestion.label == label && suggestion.kind == kind)
    }

    #[test]
    fn f_06_2_from_suggests_tables_and_views() {
        let database = database();
        let suggestions = suggest("SELECT * FROM ", 14, Some(&database), SqlDialect::Postgres);

        assert!(has(&suggestions, "orders", SuggestionKind::Table));
        assert!(has(&suggestions, "customers", SuggestionKind::Table));
        // `shop` tiene un solo esquema: no se antepone `main.`.
        assert!(!has(&suggestions, "main.orders", SuggestionKind::Table));
    }

    #[test]
    fn f_06_2_alias_suggests_only_that_table_columns() {
        let database = database();
        let sql = "SELECT * FROM orders o WHERE o.";
        let suggestions = suggest(sql, sql.len(), Some(&database), SqlDialect::Postgres);

        assert!(has(&suggestions, "id", SuggestionKind::Column));
        assert!(has(&suggestions, "customer_id", SuggestionKind::Column));
        assert!(suggestions
            .iter()
            .all(|suggestion| suggestion.kind == SuggestionKind::Column));
        assert!(suggestions
            .iter()
            .any(|suggestion| suggestion.detail.contains("int")));
    }

    #[test]
    fn f_06_2_without_catalog_only_offers_language_words() {
        let suggestions = suggest("SELECT * FROM ", 14, None, SqlDialect::Postgres);
        assert!(!suggestions.iter().any(|suggestion| matches!(
            suggestion.kind,
            SuggestionKind::Table | SuggestionKind::View | SuggestionKind::Column
        )));
        assert!(has(&suggestions, "SELECT", SuggestionKind::Keyword));

        let functions = suggest("SELECT cou", 10, None, SqlDialect::Postgres);
        assert!(has(&functions, "count", SuggestionKind::Function));
    }

    #[test]
    fn f_06_2_ranking_prefers_exact_prefix() {
        let database = database();
        let sql = "SELECT * FROM orders";
        let suggestions = suggest(sql, sql.len(), Some(&database), SqlDialect::Postgres);
        assert_eq!(suggestions[0].label, "orders");
    }

    #[test]
    fn f_06_2_insertion_replaces_the_prefix_without_duplicating_it() {
        let sql = "SELECT * FROM ord";
        let cursor = sql.len();
        let suggestion = Suggestion {
            label: "orders".to_owned(),
            kind: SuggestionKind::Table,
            insert: "orders".to_owned(),
            detail: "Tabla".to_owned(),
        };
        let (next, caret) = apply_suggestion(sql, cursor, &suggestion);
        assert_eq!(next, "SELECT * FROM orders");
        assert_eq!(caret, next.len());
        assert_eq!(completion_prefix(sql, cursor), "ord");
    }

    /// Dos esquemas y nombres que PostgreSQL obliga a citar.
    fn mixed() -> DatabaseDto {
        let mut database = shop();
        let mut other = database.schemas[0].clone();
        database.schemas[0].name = "public".to_owned();
        other.name = "Ventas".to_owned();
        other.tables.truncate(1);
        other.tables[0].name = "Order".to_owned();
        database.schemas.push(other);
        database
    }

    fn inserts(sql: &str, dialect: SqlDialect) -> Vec<String> {
        let database = mixed();
        suggest(sql, utf16_len(sql), Some(&database), dialect)
            .into_iter()
            .map(|suggestion| suggestion.insert)
            .collect()
    }

    #[test]
    fn f_06_2_a_written_schema_is_not_repeated() {
        assert!(inserts("SELECT * FROM public.ord", SqlDialect::Postgres)
            .contains(&"orders".to_owned()));
        assert!(inserts("SELECT * FROM ord", SqlDialect::Postgres)
            .contains(&"public.orders".to_owned()));
        assert!(inserts("SELECT * FROM \"Ventas\".", SqlDialect::Postgres)
            .contains(&"\"Order\"".to_owned()));
    }

    #[test]
    fn f_06_2_identifiers_are_quoted_per_dialect() {
        assert!(inserts("SELECT * FROM Ord", SqlDialect::Postgres)
            .contains(&"\"Ventas\".\"Order\"".to_owned()));
        assert!(
            inserts("SELECT * FROM Ord", SqlDialect::MySql).contains(&"Ventas.`Order`".to_owned())
        );

        // La comilla ya abierta no se duplica.
        let sql = "SELECT * FROM Ventas.\"Ord";
        let suggestion = suggest(sql, sql.len(), Some(&mixed()), SqlDialect::Postgres).remove(0);
        let (next, _) = apply_suggestion(sql, sql.len(), &suggestion);
        assert_eq!(next, "SELECT * FROM Ventas.\"Order\"");
    }

    #[test]
    fn f_06_2_a_word_already_written_does_not_capture_enter() {
        let database = database();
        let sql = "SELECT * FROM orders";
        let list = suggest(sql, sql.len(), Some(&database), SqlDialect::Postgres);
        assert!(already_written(sql, sql.len(), &list[0]));
        assert!(!already_written("SELECT * FROM ord", 17, &list[0]));
    }

    #[test]
    fn f_06_2_aliases_are_resolved_from_from_and_join() {
        let map =
            aliases("SELECT * FROM public.orders AS o JOIN customers c ON c.id = o.customer_id");
        assert_eq!(map.get("o").map(String::as_str), Some("orders"));
        assert_eq!(map.get("c").map(String::as_str), Some("customers"));
    }
}
