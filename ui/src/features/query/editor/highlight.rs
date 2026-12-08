// SPDX-License-Identifier: GPL-3.0-or-later

//! Resaltado de SQL sin tocar el texto original.
//!
//! `sqlparser` tokeniza y da posiciones; se corta el SQL exacto por esos rangos para que el
//! overlay del editor coincida con el `<textarea>` incluso con espacios y comentarios. Si la
//! tokenización falla (por ejemplo, una cadena sin cerrar mientras se escribe), se usa un lexer
//! propio de reserva: la UI nunca recibe un error.

use std::ops::Range;

use sqlparser::dialect::{Dialect, GenericDialect, MySqlDialect, PostgreSqlDialect, SQLiteDialect};
use sqlparser::tokenizer::{Location, Token, TokenWithSpan, Tokenizer, Whitespace};

use super::dialect::{contains, SqlDialect};

/// Clase visual de un fragmento de SQL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenClass {
    Plain,
    Keyword,
    Function,
    Type,
    String,
    Number,
    Comment,
    Operator,
    Punctuation,
    Identifier,
}

impl TokenClass {
    /// Clases CSS que pinta el overlay del editor.
    pub fn css_class(self) -> &'static str {
        match self {
            Self::Plain => "sql-token",
            Self::Keyword => "sql-token sql-token--keyword",
            Self::Function => "sql-token sql-token--function",
            Self::Type => "sql-token sql-token--type",
            Self::String => "sql-token sql-token--string",
            Self::Number => "sql-token sql-token--number",
            Self::Comment => "sql-token sql-token--comment",
            Self::Operator => "sql-token sql-token--operator",
            Self::Punctuation => "sql-token sql-token--punctuation",
            Self::Identifier => "sql-token sql-token--identifier",
        }
    }
}

/// Fragmento de SQL con su clase. La concatenación de todos los `text` es el SQL original.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub text: String,
    pub class: TokenClass,
}

/// Resalta `sql` para el dialecto indicado. Nunca falla ni pierde caracteres.
pub fn highlight(sql: &str, dialect: SqlDialect) -> Vec<Segment> {
    if sql.is_empty() {
        return Vec::new();
    }

    if dialect.is_redis() {
        return assemble(sql, redis_ranges(sql, dialect));
    }

    sqlparser_ranges(sql, dialect)
        .map(|ranges| assemble(sql, ranges))
        .unwrap_or_else(|| assemble(sql, fallback_ranges(sql, dialect)))
}

fn dialect_object(dialect: SqlDialect) -> Box<dyn Dialect> {
    match dialect {
        SqlDialect::Postgres => Box::new(PostgreSqlDialect {}),
        SqlDialect::MySql | SqlDialect::MariaDb => Box::new(MySqlDialect {}),
        SqlDialect::Sqlite => Box::new(SQLiteDialect {}),
        SqlDialect::Redis | SqlDialect::Generic => Box::new(GenericDialect {}),
    }
}

fn sqlparser_ranges(sql: &str, dialect: SqlDialect) -> Option<Vec<(Range<usize>, TokenClass)>> {
    let dialect_object = dialect_object(dialect);
    let mut tokenizer = Tokenizer::new(dialect_object.as_ref(), sql);
    let tokens = tokenizer.tokenize_with_location().ok()?;
    let line_starts = line_starts(sql);

    let mut ranges = Vec::with_capacity(tokens.len());
    for (index, token) in tokens.iter().enumerate() {
        if matches!(token.token, Token::EOF) {
            continue;
        }
        let start = offset_of(sql, &line_starts, token.span.start)?;
        let end = offset_of(sql, &line_starts, token.span.end)?;
        if start >= end
            || end > sql.len()
            || !sql.is_char_boundary(start)
            || !sql.is_char_boundary(end)
        {
            continue;
        }
        let class = token_class(&token.token, next_is_lparen(&tokens, index), dialect);
        ranges.push((start..end, class));
    }

    Some(ranges)
}

fn line_starts(sql: &str) -> Vec<usize> {
    let mut starts = vec![0];
    starts.extend(
        sql.char_indices()
            .filter_map(|(index, character)| (character == '\n').then_some(index + 1)),
    );
    starts
}

fn offset_of(sql: &str, line_starts: &[usize], location: Location) -> Option<usize> {
    if location.line == 0 || location.column == 0 {
        return None;
    }
    let start = *line_starts.get(location.line as usize - 1)?;
    let mut column = 1;
    for (offset, character) in sql[start..].char_indices() {
        if column == location.column {
            return Some(start + offset);
        }
        if character == '\n' {
            break;
        }
        column += 1;
    }
    if column == location.column {
        Some(sql.len())
    } else {
        None
    }
}

fn next_is_lparen(tokens: &[TokenWithSpan], index: usize) -> bool {
    tokens[index + 1..]
        .iter()
        .find(|token| !matches!(token.token, Token::Whitespace(_) | Token::EOF))
        .is_some_and(|token| matches!(token.token, Token::LParen))
}

fn token_class(token: &Token, next_is_lparen: bool, dialect: SqlDialect) -> TokenClass {
    match token {
        Token::Word(word) => {
            if word.quote_style.is_some() {
                TokenClass::Identifier
            } else {
                classify_word(&word.value, next_is_lparen, dialect)
            }
        }
        Token::Number(_, _) => TokenClass::Number,
        Token::SingleQuotedString(_)
        | Token::DoubleQuotedString(_)
        | Token::TripleSingleQuotedString(_)
        | Token::TripleDoubleQuotedString(_)
        | Token::DollarQuotedString(_)
        | Token::SingleQuotedByteStringLiteral(_)
        | Token::DoubleQuotedByteStringLiteral(_)
        | Token::TripleSingleQuotedByteStringLiteral(_)
        | Token::TripleDoubleQuotedByteStringLiteral(_)
        | Token::SingleQuotedRawStringLiteral(_)
        | Token::DoubleQuotedRawStringLiteral(_)
        | Token::TripleSingleQuotedRawStringLiteral(_)
        | Token::TripleDoubleQuotedRawStringLiteral(_)
        | Token::NationalStringLiteral(_)
        | Token::QuoteDelimitedStringLiteral(_)
        | Token::NationalQuoteDelimitedStringLiteral(_)
        | Token::EscapedStringLiteral(_)
        | Token::UnicodeStringLiteral(_)
        | Token::HexStringLiteral(_) => TokenClass::String,
        Token::Whitespace(Whitespace::SingleLineComment { .. })
        | Token::Whitespace(Whitespace::MultiLineComment(_)) => TokenClass::Comment,
        Token::Whitespace(_) | Token::EOF | Token::Char(_) => TokenClass::Plain,
        Token::Comma
        | Token::LParen
        | Token::RParen
        | Token::Period
        | Token::SemiColon
        | Token::Colon
        | Token::LBracket
        | Token::RBracket
        | Token::LBrace
        | Token::RBrace => TokenClass::Punctuation,
        Token::DoubleEq
        | Token::Eq
        | Token::Neq
        | Token::Lt
        | Token::Gt
        | Token::LtEq
        | Token::GtEq
        | Token::Spaceship
        | Token::Plus
        | Token::Minus
        | Token::Mul
        | Token::Div
        | Token::DuckIntDiv
        | Token::Mod
        | Token::StringConcat
        | Token::DoubleColon
        | Token::Assignment
        | Token::Backslash
        | Token::Ampersand
        | Token::Pipe
        | Token::Caret
        | Token::RArrow
        | Token::Sharp
        | Token::DoubleSharp
        | Token::Tilde
        | Token::TildeAsterisk
        | Token::ExclamationMarkTilde
        | Token::ExclamationMarkTildeAsterisk
        | Token::DoubleTilde
        | Token::DoubleTildeAsterisk
        | Token::ExclamationMarkDoubleTilde
        | Token::ExclamationMarkDoubleTildeAsterisk
        | Token::ShiftLeft
        | Token::ShiftRight
        | Token::Overlap
        | Token::ExclamationMark
        | Token::DoubleExclamationMark
        | Token::AtSign
        | Token::CaretAt
        | Token::PGSquareRoot
        | Token::PGCubeRoot
        | Token::Arrow
        | Token::LongArrow
        | Token::HashArrow
        | Token::AtDashAt
        | Token::QuestionMarkDash
        | Token::AmpersandLeftAngleBracket
        | Token::AmpersandRightAngleBracket
        | Token::AmpersandLeftAngleBracketVerticalBar
        | Token::VerticalBarAmpersandRightAngleBracket
        | Token::TwoWayArrow
        | Token::LeftAngleBracketCaret
        | Token::RightAngleBracketCaret
        | Token::QuestionMarkSharp
        | Token::QuestionMarkDashVerticalBar
        | Token::QuestionMarkDoubleVerticalBar
        | Token::TildeEqual
        | Token::ShiftLeftVerticalBar
        | Token::VerticalBarShiftRight
        | Token::VerticalBarRightAngleBracket
        | Token::HashLongArrow
        | Token::AtArrow
        | Token::ArrowAt
        | Token::HashMinus
        | Token::AtQuestion
        | Token::AtAt
        | Token::Question
        | Token::QuestionAnd
        | Token::QuestionPipe
        | Token::CustomBinaryOperator(_) => TokenClass::Operator,
        _ => TokenClass::Plain,
    }
}

fn classify_word(word: &str, next_is_lparen: bool, dialect: SqlDialect) -> TokenClass {
    if contains(dialect.keywords(), word) {
        TokenClass::Keyword
    } else if contains(dialect.types(), word) {
        TokenClass::Type
    } else if next_is_lparen || contains(dialect.functions(), word) {
        TokenClass::Function
    } else {
        TokenClass::Identifier
    }
}

fn assemble(sql: &str, ranges: Vec<(Range<usize>, TokenClass)>) -> Vec<Segment> {
    let mut segments = Vec::new();
    let mut cursor = 0;

    for (range, class) in ranges {
        if range.start < cursor || range.end > sql.len() {
            continue;
        }
        if range.start > cursor {
            push_segment(&mut segments, &sql[cursor..range.start], TokenClass::Plain);
        }
        push_segment(&mut segments, &sql[range.start..range.end], class);
        cursor = range.end;
    }

    if cursor < sql.len() {
        push_segment(&mut segments, &sql[cursor..], TokenClass::Plain);
    }
    segments
}

fn push_segment(segments: &mut Vec<Segment>, text: &str, class: TokenClass) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = segments.last_mut() {
        if last.class == class {
            last.text.push_str(text);
            return;
        }
    }
    segments.push(Segment {
        text: text.to_owned(),
        class,
    });
}

fn redis_ranges(sql: &str, dialect: SqlDialect) -> Vec<(Range<usize>, TokenClass)> {
    let mut ranges = fallback_ranges(sql, dialect);
    let mut command_seen = false;
    for (_, class) in &mut ranges {
        if matches!(
            *class,
            TokenClass::Keyword | TokenClass::Identifier | TokenClass::Type | TokenClass::Function
        ) {
            if command_seen {
                *class = TokenClass::Identifier;
            } else {
                *class = TokenClass::Keyword;
                command_seen = true;
            }
        }
    }
    ranges
}

fn fallback_ranges(sql: &str, dialect: SqlDialect) -> Vec<(Range<usize>, TokenClass)> {
    let mut ranges = Vec::new();
    let mut index = 0;

    while index < sql.len() {
        let character = sql[index..].chars().next().unwrap_or('\0');
        let start = index;

        if character.is_whitespace() {
            index += character.len_utf8();
            while index < sql.len() {
                let next = sql[index..].chars().next().unwrap_or('\0');
                if !next.is_whitespace() {
                    break;
                }
                index += next.len_utf8();
            }
            ranges.push((start..index, TokenClass::Plain));
        } else if sql[index..].starts_with("--") {
            index = sql[index..]
                .find('\n')
                .map_or(sql.len(), |offset| index + offset);
            ranges.push((start..index, TokenClass::Comment));
        } else if sql[index..].starts_with("/*") {
            index = sql[index + 2..]
                .find("*/")
                .map_or(sql.len(), |offset| index + 2 + offset + 2);
            ranges.push((start..index, TokenClass::Comment));
        } else if matches!(character, '\'' | '"' | '`') {
            index = scan_quoted(sql, index, character);
            let class = if character == '\'' {
                TokenClass::String
            } else {
                TokenClass::Identifier
            };
            ranges.push((start..index, class));
        } else if is_word_start(character) {
            index += character.len_utf8();
            while index < sql.len() {
                let next = sql[index..].chars().next().unwrap_or('\0');
                if !is_word_continue(next) {
                    break;
                }
                index += next.len_utf8();
            }
            let word = &sql[start..index];
            let next_is_lparen = sql[index..]
                .chars()
                .find(|next| !next.is_whitespace())
                .is_some_and(|next| next == '(');
            ranges.push((start..index, classify_word(word, next_is_lparen, dialect)));
        } else if character.is_ascii_digit() {
            index += character.len_utf8();
            while index < sql.len() {
                let next = sql[index..].chars().next().unwrap_or('\0');
                if !(next.is_ascii_digit() || next == '.') {
                    break;
                }
                index += next.len_utf8();
            }
            ranges.push((start..index, TokenClass::Number));
        } else if is_operator(character) {
            index += character.len_utf8();
            ranges.push((start..index, TokenClass::Operator));
        } else if is_punctuation(character) {
            index += character.len_utf8();
            ranges.push((start..index, TokenClass::Punctuation));
        } else {
            index += character.len_utf8();
            ranges.push((start..index, TokenClass::Plain));
        }
    }

    ranges
}

fn scan_quoted(sql: &str, start: usize, quote: char) -> usize {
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

fn is_word_start(character: char) -> bool {
    character.is_alphabetic() || character == '_' || character == '$'
}

fn is_word_continue(character: char) -> bool {
    character.is_alphanumeric() || character == '_' || character == '$'
}

fn is_operator(character: char) -> bool {
    matches!(
        character,
        '+' | '-' | '*' | '/' | '%' | '=' | '<' | '>' | '!' | '|' | '&' | '^' | '~' | '?' | '@'
    )
}

fn is_punctuation(character: char) -> bool {
    matches!(
        character,
        ',' | ';' | '.' | '(' | ')' | '[' | ']' | '{' | '}' | ':'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class_of(segments: &[Segment], text: &str) -> Option<TokenClass> {
        segments
            .iter()
            .find(|segment| segment.text == text)
            .map(|segment| segment.class)
    }

    fn joined(segments: &[Segment]) -> String {
        segments
            .iter()
            .map(|segment| segment.text.as_str())
            .collect()
    }

    #[test]
    fn f_06_1_highlights_keywords_functions_strings_numbers_and_comments() {
        let sql = "SELECT count(*) FROM orders WHERE note = 'hola' AND id = 42 -- nota";
        let segments = highlight(sql, SqlDialect::Generic);

        assert_eq!(joined(&segments), sql);
        assert_eq!(class_of(&segments, "SELECT"), Some(TokenClass::Keyword));
        assert_eq!(class_of(&segments, "FROM"), Some(TokenClass::Keyword));
        assert_eq!(class_of(&segments, "count"), Some(TokenClass::Function));
        assert_eq!(class_of(&segments, "'hola'"), Some(TokenClass::String));
        assert_eq!(class_of(&segments, "42"), Some(TokenClass::Number));
        assert_eq!(class_of(&segments, "-- nota"), Some(TokenClass::Comment));
        assert_eq!(class_of(&segments, "orders"), Some(TokenClass::Identifier));
    }

    #[test]
    fn f_06_1_incomplete_sql_never_breaks_and_keeps_every_character() {
        let sql = "SELECT * FROM ( 'sin cerrar";
        let segments = highlight(sql, SqlDialect::Postgres);
        assert_eq!(joined(&segments), sql);
        assert!(!segments.is_empty());
    }

    #[test]
    fn f_06_1_ilike_is_postgres_only() {
        let sql = "SELECT * FROM users WHERE name ILIKE 'a%'";
        let postgres = highlight(sql, SqlDialect::Postgres);
        let mysql = highlight(sql, SqlDialect::MySql);

        assert_eq!(class_of(&postgres, "ILIKE"), Some(TokenClass::Keyword));
        assert_ne!(class_of(&mysql, "ILIKE"), Some(TokenClass::Keyword));
    }

    #[test]
    fn f_06_1_redis_marks_only_the_first_command() {
        let sql = "SET user:1 GET";
        let segments = highlight(sql, SqlDialect::Redis);
        assert_eq!(class_of(&segments, "SET"), Some(TokenClass::Keyword));
        assert_eq!(class_of(&segments, "GET"), Some(TokenClass::Identifier));
    }
}
