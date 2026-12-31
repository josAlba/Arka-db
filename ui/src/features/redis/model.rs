// SPDX-License-Identifier: GPL-3.0-or-later

//! Lógica pura de la vista Redis (F-10): formato, parser de respuesta, guardias de la consola
//! y acumulación de páginas de `SCAN`. Sin señales ni E/S para poder probarla con tests puros
//! de Rust (`cargo test --lib`).

use std::collections::HashSet;

use arka_db_contract::redis::{RedisKeyDto, RedisKeyPageDto};

use crate::i18n::t;

/// El historial de la consola conserva los últimos comandos, no todos.
pub const MAX_HISTORY: usize = 50;

/// Filas de valor que se pintan por clave. Las estructuras mayores se truncan en la vista.
pub const VALUE_ROWS: usize = 500;

/// Texto máximo de un valor dentro de una tabla, chip o string.
pub const VALUE_CHARS: usize = 400;

/// TTL legible. `None` y cualquier valor negativo significan «sin caducidad» (Redis usa -1/-2).
pub fn format_ttl(ttl_ms: Option<i64>) -> String {
    let Some(ms) = ttl_ms.filter(|ms| *ms >= 0) else {
        return t("redis.no_ttl").to_owned();
    };
    if ms < 1_000 {
        return format!("{ms} ms");
    }

    let seconds = ms / 1_000;
    if seconds < 60 {
        return format!("{seconds} s");
    }
    if seconds < 3_600 {
        let (minutes, rest) = (seconds / 60, seconds % 60);
        return if rest == 0 {
            format!("{minutes} min")
        } else {
            format!("{minutes} min {rest} s")
        };
    }
    if seconds < 86_400 {
        let (hours, rest) = (seconds / 3_600, (seconds % 3_600) / 60);
        return if rest == 0 {
            format!("{hours} h")
        } else {
            format!("{hours} h {rest} min")
        };
    }

    let (days, rest) = (seconds / 86_400, (seconds % 86_400) / 3_600);
    if rest == 0 {
        format!("{days} d")
    } else {
        format!("{days} d {rest} h")
    }
}

/// Tamaño legible; `None` es un hueco honesto, no un cero.
pub fn format_size(size: Option<u64>) -> String {
    size.map_or_else(|| "—".to_owned(), crate::features::tree::model::format_size)
}

/// Etiqueta humana del tipo que devuelve `TYPE`.
pub fn kind_label(kind: &str) -> &'static str {
    match kind.to_ascii_lowercase().as_str() {
        "string" => "String",
        "hash" => "Hash",
        "list" => t("redis.type.list"),
        "set" => "Set",
        "zset" => "ZSet",
        "stream" => "Stream",
        "none" => t("redis.type.none"),
        _ => t("redis.type.unknown"),
    }
}

/// Clase estable para el distintivo de tipo (el color no es el único indicador).
pub fn kind_class(kind: &str) -> &'static str {
    match kind.to_ascii_lowercase().as_str() {
        "string" => "redis-badge--string",
        "hash" => "redis-badge--hash",
        "list" => "redis-badge--list",
        "set" => "redis-badge--set",
        "zset" => "redis-badge--zset",
        "stream" => "redis-badge--stream",
        _ => "redis-badge--none",
    }
}

/// Recorta por caracteres (no bytes) y añade elipsis solo si ha truncado.
pub fn truncate(value: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let mut out = String::new();
    for (index, character) in value.chars().enumerate() {
        if index >= max {
            out.push('…');
            break;
        }
        out.push(character);
    }
    out
}

/// Score de un ZSet sin ruido de coma flotante en los enteros.
pub fn format_score(score: f64) -> String {
    if score.fract() == 0.0 && score.abs() < 1e15 {
        format!("{score:.0}")
    } else {
        score.to_string()
    }
}

/// Patrón que se envía con una búsqueda; vacío equivale a no filtrar.
pub fn submitted_pattern(typed: &str) -> Option<String> {
    let typed = typed.trim();
    (!typed.is_empty()).then(|| typed.to_owned())
}

/// Acumula páginas de `SCAN` sin duplicar claves (el servidor puede repetirlas entre páginas).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyList {
    pub keys: Vec<RedisKeyDto>,
    pub cursor: u64,
    /// `true` cuando el servidor devolvió cursor 0: no queda nada por recorrer.
    pub done: bool,
    /// Claves examinadas por el servidor, sumando todas las páginas pedidas.
    pub scanned: u64,
    /// Claves repetidas descartadas; se muestra como dato, no como error.
    pub duplicates: u64,
}

impl KeyList {
    pub fn new() -> Self {
        Self {
            keys: Vec::new(),
            cursor: 0,
            done: true,
            scanned: 0,
            duplicates: 0,
        }
    }

    /// Vacía la lista antes de un recorrido nuevo desde el cursor 0.
    pub fn clear(&mut self) {
        self.keys.clear();
        self.cursor = 0;
        self.done = false;
        self.scanned = 0;
        self.duplicates = 0;
    }

    /// Incorpora una página. El cursor 0 marca el final del recorrido.
    pub fn apply(&mut self, page: RedisKeyPageDto) {
        let mut known: HashSet<String> = self.keys.iter().map(|key| key.key.clone()).collect();
        for key in page.keys {
            if known.insert(key.key.clone()) {
                self.keys.push(key);
            } else {
                self.duplicates = self.duplicates.saturating_add(1);
            }
        }
        self.cursor = page.cursor;
        self.done = page.cursor == 0;
        self.scanned = self.scanned.saturating_add(page.scanned);
    }

    /// Solo se ofrece «Cargar más» si el servidor dejó un cursor distinto de cero.
    pub fn can_load_more(&self) -> bool {
        !self.done
    }

    pub fn position(&self, key: &str) -> Option<usize> {
        self.keys.iter().position(|known| known.key == key)
    }
}

/// Tipo visual de una línea de la consola.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyKind {
    Error,
    Nil,
    Integer,
    Text,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyLine {
    pub kind: ReplyKind,
    pub text: String,
}

/// Convierte la respuesta textual del motor en líneas clasificadas para el `<pre>`.
pub fn parse_reply(text: &str) -> Vec<ReplyLine> {
    text.lines()
        .map(|line| {
            let trimmed = line.trim();
            let kind = if trimmed.starts_with("(error)")
                || trimmed.starts_with("ERR")
                || trimmed.starts_with("WRONGTYPE")
                || trimmed.starts_with("NOAUTH")
                || trimmed.starts_with("NOPERM")
                || trimmed.starts_with("MISCONF")
            {
                ReplyKind::Error
            } else if trimmed == "(nil)" || trimmed.eq_ignore_ascii_case("nil") {
                ReplyKind::Nil
            } else if trimmed.starts_with("(integer)") || trimmed.parse::<i64>().is_ok() {
                ReplyKind::Integer
            } else {
                ReplyKind::Text
            };
            ReplyLine {
                kind,
                text: line.to_owned(),
            }
        })
        .collect()
}

/// `true` si la respuesta contiene un error que debe anunciarse con `role=alert`.
pub fn reply_is_error(text: &str) -> bool {
    parse_reply(text)
        .iter()
        .any(|line| line.kind == ReplyKind::Error)
}

fn first_token(command: &str) -> &str {
    command.split_whitespace().next().unwrap_or("")
}

fn second_token(command: &str) -> &str {
    command.split_whitespace().nth(1).unwrap_or("")
}

fn any(verb: &str, candidates: &[&str]) -> bool {
    candidates
        .iter()
        .any(|candidate| verb.eq_ignore_ascii_case(candidate))
}

/// Subcomandos que, aun compartiendo verbo, son de lectura.
fn read_only_subcommand(verb: &str, subcommand: &str) -> bool {
    if verb.eq_ignore_ascii_case("CONFIG") {
        return subcommand.eq_ignore_ascii_case("GET");
    }
    if verb.eq_ignore_ascii_case("SCRIPT") {
        return subcommand.eq_ignore_ascii_case("EXISTS");
    }
    if verb.eq_ignore_ascii_case("CLIENT") {
        return any(subcommand, &["INFO", "LIST", "GETNAME", "ID"]);
    }
    if verb.eq_ignore_ascii_case("ACL") {
        return any(subcommand, &["WHOAMI", "GETUSER", "LIST", "CAT"]);
    }
    if verb.eq_ignore_ascii_case("FUNCTION") {
        return any(subcommand, &["LIST", "STATS", "DUMP"]);
    }
    false
}

/// Comandos de lectura que la consola puede enviar incluso con el perfil bloqueado.
///
/// La lista es deliberadamente conservadora: lo que no está aquí se trata como escritura y la
/// UI lo bloquea, aunque el motor sea la última autoridad.
const READ_ONLY_COMMANDS: &[&str] = &[
    "GET",
    "MGET",
    "STRLEN",
    "GETRANGE",
    "SUBSTR",
    "EXISTS",
    "TYPE",
    "TTL",
    "PTTL",
    "EXPIRETIME",
    "PEXPIRETIME",
    "SCAN",
    "HGET",
    "HMGET",
    "HGETALL",
    "HKEYS",
    "HVALS",
    "HLEN",
    "HEXISTS",
    "HSCAN",
    "LLEN",
    "LRANGE",
    "LINDEX",
    "LPOS",
    "SMEMBERS",
    "SISMEMBER",
    "SMISMEMBER",
    "SCARD",
    "SSCAN",
    "ZRANGE",
    "ZRANGEBYSCORE",
    "ZREVRANGE",
    "ZREVRANGEBYSCORE",
    "ZRANGEBYLEX",
    "ZREVRANGEBYLEX",
    "ZSCORE",
    "ZMSCORE",
    "ZCARD",
    "ZCOUNT",
    "ZSCAN",
    "ZRANK",
    "ZREVRANK",
    "XRANGE",
    "XREVRANGE",
    "XLEN",
    "XINFO",
    "XPENDING",
    "PING",
    "ECHO",
    "INFO",
    "DBSIZE",
    "TIME",
    "SELECT",
    "COMMAND",
    "MEMORY",
    "OBJECT",
    "RANDOMKEY",
    "KEYS",
    "LASTSAVE",
    "ROLE",
    "WAIT",
    "DUMP",
];

/// `true` si el comando no muta datos. La consola lo usa para dejar pasar lecturas en modo
/// solo lectura; el motor vuelve a decidir.
pub fn command_is_read_only(command: &str) -> bool {
    let command = command.trim();
    if command.is_empty() {
        return false;
    }
    let verb = first_token(command);
    if read_only_subcommand(verb, second_token(command)) {
        return true;
    }
    any(verb, READ_ONLY_COMMANDS)
}

/// Comandos con impacto irreversible o global que exigen confirmación explícita.
///
/// Es una lista conservadora: ante la duda se pide confirmación. El backend mantiene su propia
/// guardia y puede devolver `redis.confirmation-required` incluso si la UI no lo detectó.
const DESTRUCTIVE_COMMANDS: &[&str] = &[
    "FLUSHALL", "FLUSHDB", "SHUTDOWN", "DEBUG", "DEL", "UNLINK", "RENAME", "RENAMENX", "MOVE",
    "MIGRATE", "RESTORE", "SWAPDB", "EVAL", "EVALSHA", "FCALL", "FCALL_RO", "FUNCTION", "MODULE",
    "ACL", "CLIENT", "SCRIPT", "CONFIG", "XGROUP", "XTRIM", "XDEL", "SORT", "BITOP",
];

/// `true` si hay que pedir confirmación antes de enviar `confirm_destructive = true`.
pub fn is_destructive_command(command: &str) -> bool {
    let command = command.trim();
    if command.is_empty() {
        return false;
    }
    let verb = first_token(command);
    let subcommand = second_token(command);
    if read_only_subcommand(verb, subcommand) {
        return false;
    }
    any(verb, DESTRUCTIVE_COMMANDS)
}

/// Añade un comando al historial: sin vacíos, sin duplicado consecutivo y con tope de 50.
pub fn push_history(history: &mut Vec<String>, command: &str) {
    let command = command.trim();
    if command.is_empty() {
        return;
    }
    if history.last().map(String::as_str) == Some(command) {
        return;
    }
    history.push(command.to_owned());
    let excess = history.len().saturating_sub(MAX_HISTORY);
    if excess > 0 {
        history.drain(0..excess);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: &str) -> RedisKeyDto {
        RedisKeyDto {
            key: key.to_owned(),
            kind: "string".to_owned(),
            ttl_ms: None,
            size_bytes: Some(12),
            encoding: Some("embstr".to_owned()),
        }
    }

    fn page(cursor: u64, keys: &[&str], scanned: u64) -> RedisKeyPageDto {
        RedisKeyPageDto {
            cursor,
            keys: keys.iter().map(|key| self::key(key)).collect(),
            scanned,
        }
    }

    #[test]
    fn f_10_1_the_submitted_pattern_is_trimmed_and_blank_means_everything() {
        assert_eq!(submitted_pattern(" user:* "), Some("user:*".to_owned()));
        assert_eq!(submitted_pattern("  "), None);
    }

    #[test]
    fn f_10_1_ttl_is_human_readable() {
        assert_eq!(format_ttl(None), "sin TTL");
        assert_eq!(format_ttl(Some(-1)), "sin TTL");
        assert_eq!(format_ttl(Some(-2)), "sin TTL");
        assert_eq!(format_ttl(Some(250)), "250 ms");
        assert_eq!(format_ttl(Some(12_000)), "12 s");
        assert_eq!(format_ttl(Some(90_000)), "1 min 30 s");
        assert_eq!(format_ttl(Some(7_200_000)), "2 h");
        assert_eq!(format_ttl(Some(90_000_000)), "1 d 1 h");
    }

    #[test]
    fn f_10_1_size_has_an_honest_empty_value() {
        assert_eq!(format_size(None), "—");
        assert_eq!(format_size(Some(900)), "900B");
        assert_eq!(format_size(Some(16 * 1024)), "16K");
    }

    #[test]
    fn f_10_2_kind_labels_cover_every_redis_type() {
        assert_eq!(kind_label("string"), "String");
        assert_eq!(kind_label("HASH"), "Hash");
        assert_eq!(kind_label("list"), "Lista");
        assert_eq!(kind_label("zset"), "ZSet");
        assert_eq!(kind_label("stream"), "Stream");
        assert_eq!(kind_label("none"), "Ninguna");
        assert_eq!(kind_label("mystery"), "Desconocido");
        assert_eq!(kind_class("zset"), "redis-badge--zset");
    }

    #[test]
    fn f_10_2_values_are_truncated_by_characters() {
        assert_eq!(truncate("corto", 10), "corto");
        assert_eq!(truncate("abcdef", 3), "abc…");
        assert_eq!(truncate("año", 2), "añ…");
        assert_eq!(truncate("", 0), "");
        assert_eq!(format_score(2.0), "2");
        assert_eq!(format_score(1.5), "1.5");
    }

    #[test]
    fn f_10_3_console_parser_marks_errors_integers_and_nil() {
        let lines = parse_reply("(integer) 42\n(nil)\nERR unknown command\nhola");
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].kind, ReplyKind::Integer);
        assert_eq!(lines[1].kind, ReplyKind::Nil);
        assert_eq!(lines[2].kind, ReplyKind::Error);
        assert_eq!(lines[3].kind, ReplyKind::Text);
        assert!(reply_is_error(
            "(error) WRONGTYPE Operation against a wrong type"
        ));
        assert!(!reply_is_error("OK"));
        assert!(!reply_is_error(""));
    }

    #[test]
    fn f_10_3_destructive_and_read_only_guards_are_conservative() {
        assert!(is_destructive_command("FLUSHALL"));
        assert!(is_destructive_command("  del user:1  "));
        assert!(is_destructive_command("CONFIG SET maxmemory 1gb"));
        assert!(!is_destructive_command("CONFIG GET maxmemory"));
        assert!(!is_destructive_command("SCRIPT EXISTS abc"));
        assert!(!is_destructive_command("GET user:1"));

        assert!(command_is_read_only("GET user:1"));
        assert!(command_is_read_only("hgetall usuarios"));
        assert!(command_is_read_only("CONFIG GET maxmemory"));
        assert!(command_is_read_only("SCRIPT EXISTS abc"));
        assert!(!command_is_read_only("SET user:1 ana"));
        assert!(!command_is_read_only("CONFIG SET maxmemory 1gb"));
        assert!(!command_is_read_only(""));
    }

    #[test]
    fn f_10_3_history_keeps_the_last_fifty_and_skips_repeats() {
        let mut history = Vec::new();
        for index in 0..60 {
            push_history(&mut history, &format!("GET key:{index}"));
        }
        assert_eq!(history.len(), MAX_HISTORY);
        assert_eq!(history.first().map(String::as_str), Some("GET key:10"));

        push_history(&mut history, "GET key:59");
        assert_eq!(history.len(), MAX_HISTORY);
        assert_eq!(history.last().map(String::as_str), Some("GET key:59"));

        push_history(&mut history, "   ");
        assert_eq!(history.len(), MAX_HISTORY);
    }

    #[test]
    fn f_10_1_scan_pages_accumulate_with_a_cursor_and_drop_duplicates() {
        let mut list = KeyList::new();
        assert!(!list.can_load_more());

        list.clear();
        assert!(list.can_load_more());

        list.apply(page(7, &["a", "b"], 40));
        assert_eq!(list.cursor, 7);
        assert!(list.can_load_more());
        assert_eq!(list.scanned, 40);

        // SCAN puede repetir una clave entre páginas; el cursor 0 cierra el recorrido.
        list.apply(page(0, &["b", "c"], 25));
        let keys: Vec<_> = list.keys.iter().map(|key| key.key.as_str()).collect();
        assert_eq!(keys, ["a", "b", "c"]);
        assert_eq!(list.cursor, 0);
        assert!(!list.can_load_more());
        assert_eq!(list.scanned, 65);
        assert_eq!(list.duplicates, 1);
        assert_eq!(list.position("c"), Some(2));

        list.clear();
        assert!(list.keys.is_empty());
        assert_eq!(list.scanned, 0);
    }
}
