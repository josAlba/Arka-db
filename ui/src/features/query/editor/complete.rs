// SPDX-License-Identifier: GPL-3.0-or-later

//! Autocompletado SQL puro: recibe el catálogo ya cargado y devuelve sugerencias.
//!
//! No conoce Tauri ni el motor y nunca inventa tablas: sin catálogo solo ofrece palabras clave,
//! funciones y tipos del dialecto.

use std::collections::{HashMap, HashSet};

use arka_db_contract::catalog::{DatabaseDto, TableDto, TableKindDto};

use super::dialect::SqlDialect;
use crate::features::query::model::{utf16_len, utf16_to_byte};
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
    search: String,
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
    let prefix = &sql[start..cursor];
    let qualifier = qualifier_before(sql, start);
    let context = context_before(sql, start);

    let mut candidates = Vec::new();

    if let Some(qualifier) = qualifier {
        if let Some(database) = database {
            if let Some(schema) = find_schema(database, &qualifier) {
                push_tables(database, Some(schema), 0, &mut candidates);
            } else if let Some(table) = resolve_table(database, &qualifier, sql) {
                push_columns_of(table, 0, &mut candidates);
            }
        }
    } else {
        if let Some(database) = database {
            push_tables(database, None, context.table_rank(), &mut candidates);
            push_columns(database, context.column_rank(), &mut candidates);
        }
        push_words(
            dialect.keywords(),
            SuggestionKind::Keyword,
            context.keyword_rank(),
            &mut candidates,
        );
        push_words(
            dialect.functions(),
            SuggestionKind::Function,
            context.function_rank(),
            &mut candidates,
        );
        push_words(
            dialect.types(),
            SuggestionKind::Type,
            context.type_rank(),
            &mut candidates,
        );
    }

    rank(candidates, prefix)
}

/// Aplica una sugerencia en el rango del prefijo y devuelve el texto y el caret (UTF-16).
pub fn apply_suggestion(
    sql: &str,
    cursor_utf16: usize,
    suggestion: &Suggestion,
) -> (String, usize) {
    let cursor = utf16_to_byte(sql, cursor_utf16).min(sql.len());
    let start = prefix_start(sql, cursor);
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

fn push_tables(
    database: &DatabaseDto,
    only_schema: Option<&str>,
    rank: u8,
    candidates: &mut Vec<Candidate>,
) {
    let multiple_schemas = database.schemas.len() > 1;
    for schema in &database.schemas {
        if only_schema.is_some_and(|name| schema.name != name) {
            continue;
        }
        for table in &schema.tables {
            let label = if multiple_schemas {
                format!("{}.{}", schema.name, table.name)
            } else {
                table.name.clone()
            };
            let (kind, kind_label) = match table.kind {
                TableKindDto::Table => (SuggestionKind::Table, t("editor.kind.table")),
                TableKindDto::View => (SuggestionKind::View, t("editor.kind.view")),
            };
            candidates.push(Candidate {
                suggestion: Suggestion {
                    label: label.clone(),
                    kind,
                    insert: label,
                    detail: tf(
                        "editor.table_detail",
                        &[
                            ("kind", kind_label),
                            ("columns", &table.columns.len().to_string()),
                        ],
                    ),
                },
                search: table.name.clone(),
                rank,
                order: 0,
            });
        }
    }
}

fn push_columns(database: &DatabaseDto, rank: u8, candidates: &mut Vec<Candidate>) {
    let multiple_schemas = database.schemas.len() > 1;
    for schema in &database.schemas {
        for table in &schema.tables {
            for column in &table.columns {
                let owner = if multiple_schemas {
                    format!("{}.{}", schema.name, table.name)
                } else {
                    table.name.clone()
                };
                candidates.push(Candidate {
                    suggestion: Suggestion {
                        label: column.name.clone(),
                        kind: SuggestionKind::Column,
                        insert: column.name.clone(),
                        detail: format!("{owner}.{} · {}", column.name, column.data_type),
                    },
                    search: column.name.clone(),
                    rank,
                    order: 0,
                });
            }
        }
    }
}

fn push_columns_of(table: &TableDto, rank: u8, candidates: &mut Vec<Candidate>) {
    for column in &table.columns {
        let detail = if column.is_primary_key {
            format!("{} · PK", column.data_type)
        } else {
            column.data_type.clone()
        };
        candidates.push(Candidate {
            suggestion: Suggestion {
                label: column.name.clone(),
                kind: SuggestionKind::Column,
                insert: column.name.clone(),
                detail,
            },
            search: column.name.clone(),
            rank,
            order: 0,
        });
    }
}

fn push_words(
    words: &'static [&'static str],
    kind: SuggestionKind,
    rank: u8,
    candidates: &mut Vec<Candidate>,
) {
    for (order, word) in words.iter().enumerate() {
        let label = if kind == SuggestionKind::Keyword {
            word.to_uppercase()
        } else {
            (*word).to_owned()
        };
        candidates.push(Candidate {
            suggestion: Suggestion {
                label: label.clone(),
                kind,
                insert: label.clone(),
                detail: kind.label().to_owned(),
            },
            search: label,
            rank,
            order: order as u32,
        });
    }
}

fn rank(candidates: Vec<Candidate>, prefix: &str) -> Vec<Suggestion> {
    let mut ranked: Vec<(u8, Candidate)> = candidates
        .into_iter()
        .filter_map(|candidate| {
            let match_rank = match_rank(prefix, &candidate.search)?;
            Some((match_rank, candidate))
        })
        .collect();

    ranked.sort_by(|(left_match, left), (right_match, right)| {
        left_match
            .cmp(right_match)
            .then_with(|| left.rank.cmp(&right.rank))
            .then_with(|| left.order.cmp(&right.order))
            .then_with(|| {
                left.suggestion
                    .label
                    .to_lowercase()
                    .cmp(&right.suggestion.label.to_lowercase())
            })
            .then_with(|| left.suggestion.detail.cmp(&right.suggestion.detail))
    });

    let mut seen = HashSet::new();
    ranked
        .into_iter()
        .filter_map(|(_, candidate)| {
            let key = candidate.suggestion.label.to_lowercase();
            seen.insert(key).then_some(candidate.suggestion)
        })
        .take(MAX_SUGGESTIONS)
        .collect()
}

fn match_rank(prefix: &str, text: &str) -> Option<u8> {
    if prefix.is_empty() {
        return Some(0);
    }
    let prefix = prefix.to_lowercase();
    let text = text.to_lowercase();
    if text == prefix {
        Some(0)
    } else if text.starts_with(&prefix) {
        Some(1)
    } else if text.contains(&prefix) {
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
            index = skip_quoted(sql, index, character);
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

    #[test]
    fn f_06_2_aliases_are_resolved_from_from_and_join() {
        let map =
            aliases("SELECT * FROM public.orders AS o JOIN customers c ON c.id = o.customer_id");
        assert_eq!(map.get("o").map(String::as_str), Some("orders"));
        assert_eq!(map.get("c").map(String::as_str), Some("customers"));
    }
}
