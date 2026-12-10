// SPDX-License-Identifier: GPL-3.0-or-later

use std::iter::Peekable;
use std::str::Chars;

use crate::shared::{AppResult, DomainError};

/// Comando de la consola Redis ya tokenizado.
///
/// Respeta comillas simples y dobles, escapes con `\` y argumentos vacíos (`""`). El nombre
/// se normaliza a mayúsculas; los argumentos conservan mayúsculas, espacios y bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedisCommand {
    name: String,
    args: Vec<String>,
}

/// Allowlist de comandos que solo leen (#60). Redis no tiene sesión de solo lectura, así que la
/// clasificación es conservadora: cualquier comando que no esté aquí (o en
/// [`read_only_subcommand`]) se trata como escritura y se bloquea en conexiones bloqueadas.
const READ_COMMANDS: &[&str] = &[
    "BITCOUNT",
    "BITFIELD_RO",
    "BITPOS",
    "COMMAND",
    "DBSIZE",
    "DUMP",
    "ECHO",
    "EXISTS",
    "EXPIRETIME",
    "GEODIST",
    "GEOHASH",
    "GEOPOS",
    "GEORADIUSBYMEMBER_RO",
    "GEORADIUS_RO",
    "GEOSEARCH",
    "GET",
    "GETBIT",
    "GETRANGE",
    "HEXISTS",
    "HGET",
    "HGETALL",
    "HKEYS",
    "HLEN",
    "HMGET",
    "HRANDFIELD",
    "HSCAN",
    "HSTRLEN",
    "HVALS",
    "INFO",
    "KEYS",
    "LASTSAVE",
    "LCS",
    "LINDEX",
    "LLEN",
    "LPOS",
    "LRANGE",
    "MGET",
    "PEXPIRETIME",
    "PFCOUNT",
    "PING",
    "PTTL",
    "RANDOMKEY",
    "ROLE",
    "SCAN",
    "SCARD",
    "SDIFF",
    "SINTER",
    "SINTERCARD",
    "SISMEMBER",
    "SMEMBERS",
    "SMISMEMBER",
    "SORT_RO",
    "SRANDMEMBER",
    "SSCAN",
    "STRLEN",
    "SUBSTR",
    "SUNION",
    "TIME",
    "TTL",
    "TYPE",
    "XINFO",
    "XLEN",
    "XPENDING",
    "XRANGE",
    "XREAD",
    "XREVRANGE",
    "ZCARD",
    "ZCOUNT",
    "ZDIFF",
    "ZINTER",
    "ZINTERCARD",
    "ZLEXCOUNT",
    "ZMSCORE",
    "ZRANDMEMBER",
    "ZRANGE",
    "ZRANGEBYLEX",
    "ZRANGEBYSCORE",
    "ZRANK",
    "ZREVRANGE",
    "ZREVRANGEBYLEX",
    "ZREVRANGEBYSCORE",
    "ZREVRANK",
    "ZSCAN",
    "ZSCORE",
    "ZUNION",
];

/// Subcomandos de lectura de los comandos contenedores (`CONFIG GET`, `ACL WHOAMI`…). Para
/// estos comandos, cualquier subcomando ausente se considera escritura.
fn read_only_subcommand(name: &str, subcommand: &str) -> Option<bool> {
    let allowed: &[&str] = match name {
        "ACL" => &[
            "CAT", "DRYRUN", "GENPASS", "GETUSER", "HELP", "LIST", "USERS", "WHOAMI",
        ],
        "CLIENT" => &[
            "GETNAME",
            "GETREDIR",
            "HELP",
            "ID",
            "INFO",
            "LIST",
            "TRACKINGINFO",
        ],
        "CLUSTER" => &[
            "COUNTKEYSINSLOT",
            "GETKEYSINSLOT",
            "HELP",
            "INFO",
            "KEYSLOT",
            "LINKS",
            "MYID",
            "MYSHARDID",
            "NODES",
            "REPLICAS",
            "SHARDS",
            "SLAVES",
            "SLOTS",
        ],
        "CONFIG" => &["GET", "HELP"],
        "LATENCY" => &["DOCTOR", "GRAPH", "HELP", "HISTOGRAM", "HISTORY", "LATEST"],
        "MEMORY" => &["DOCTOR", "HELP", "MALLOC-STATS", "STATS", "USAGE"],
        "MODULE" => &["HELP", "LIST"],
        "OBJECT" => &["ENCODING", "FREQ", "HELP", "IDLETIME", "REFCOUNT"],
        "PUBSUB" => &[
            "CHANNELS",
            "HELP",
            "NUMPAT",
            "NUMSUB",
            "SHARDCHANNELS",
            "SHARDNUMSUB",
        ],
        "SCRIPT" => &["EXISTS", "HELP"],
        "SLOWLOG" => &["GET", "HELP", "LEN"],
        _ => return None,
    };
    Some(allowed.contains(&subcommand))
}

/// Comandos que este cliente no ejecuta en v1: scripting arbitrario, modos de conexión que
/// romperían la multiplexación y comandos bloqueantes.
const FORBIDDEN_COMMANDS: &[&str] = &[
    "BLMOVE",
    "BLMPOP",
    "BLPOP",
    "BRPOP",
    "BRPOPLPUSH",
    "BZMPOP",
    "BZPOPMAX",
    "BZPOPMIN",
    "EVAL",
    "EVALSHA",
    "EVALSHA_RO",
    "EVAL_RO",
    "FCALL",
    "FCALL_RO",
    "FUNCTION",
    "MONITOR",
    "PSUBSCRIBE",
    "SSUBSCRIBE",
    "SUBSCRIBE",
    "UNSUBSCRIBE",
    "WAIT",
];

impl RedisCommand {
    /// Divide el texto en nombre y argumentos. Un texto vacío o una comilla sin cerrar son
    /// errores estables: la consola nunca envía un comando a medias.
    pub fn parse(input: &str) -> AppResult<Self> {
        let tokens = tokenize(input)?;
        let mut tokens = tokens.into_iter();
        let name = tokens
            .next()
            .ok_or_else(|| DomainError::new("redis.empty-command", "El comando está vacío"))?;
        Ok(Self {
            name: name.to_ascii_uppercase(),
            args: tokens.collect(),
        })
    }

    /// Nombre en mayúsculas, sin argumentos.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn args(&self) -> &[String] {
        &self.args
    }

    /// Primer argumento en mayúsculas, útil para subcomandos (`CONFIG SET`, `SCRIPT FLUSH`).
    fn subcommand(&self) -> String {
        self.args
            .first()
            .map(|arg| arg.to_ascii_uppercase())
            .unwrap_or_default()
    }

    /// `true` si el comando puede modificar datos, configuración o el estado del servidor.
    ///
    /// Es el complemento de una allowlist (#60): todo lo que no se sabe que solo lee se trata
    /// como escritura, incluidos los comandos desconocidos.
    pub fn is_write(&self) -> bool {
        !self.is_read_only()
    }

    fn is_read_only(&self) -> bool {
        let name = self.name.as_str();
        if let Some(read) = read_only_subcommand(name, &self.subcommand()) {
            return read;
        }
        match name {
            // `SORT ... STORE` y `GEORADIUS* ... STORE|STOREDIST` escriben en otra clave.
            "SORT" | "GEORADIUS" | "GEORADIUSBYMEMBER" => !self.has_store_option(),
            other => READ_COMMANDS.contains(&other),
        }
    }

    fn has_store_option(&self) -> bool {
        self.args
            .iter()
            .any(|arg| arg.eq_ignore_ascii_case("STORE") || arg.eq_ignore_ascii_case("STOREDIST"))
    }

    /// `true` si el comando exige confirmación explícita además del desbloqueo.
    ///
    /// Se incluyen los borrados masivos (`DEL`/`UNLINK` con 10 claves o más) para que una
    /// pulsación accidental no arrase el keyspace.
    pub fn is_destructive(&self) -> bool {
        match self.name.as_str() {
            "FLUSHALL" | "FLUSHDB" | "SHUTDOWN" => true,
            "CONFIG" => self.subcommand() == "SET",
            "SCRIPT" => self.subcommand() == "FLUSH",
            "DEL" | "UNLINK" => self.args.len() >= 10,
            _ => false,
        }
    }

    /// `true` si el adaptador debe rechazarlo sin llegar al servidor.
    pub fn is_forbidden(&self) -> bool {
        match self.name.as_str() {
            "SCRIPT" => matches!(self.subcommand().as_str(), "LOAD" | "DEBUG" | "KILL"),
            other => FORBIDDEN_COMMANDS.contains(&other),
        }
    }
}

fn tokenize(input: &str) -> AppResult<Vec<String>> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut chars = input.chars().peekable();

    while let Some(character) = chars.next() {
        match character {
            character if character.is_whitespace() => {
                if in_token {
                    tokens.push(std::mem::take(&mut current));
                    in_token = false;
                }
            }
            '\'' => {
                in_token = true;
                read_single_quoted(&mut chars, &mut current)?;
            }
            '"' => {
                in_token = true;
                read_double_quoted(&mut chars, &mut current)?;
            }
            '\\' => {
                in_token = true;
                read_escape(&mut chars, &mut current)?;
            }
            other => {
                in_token = true;
                current.push(other);
            }
        }
    }

    if in_token {
        tokens.push(current);
    }
    Ok(tokens)
}

fn read_single_quoted(chars: &mut Peekable<Chars<'_>>, current: &mut String) -> AppResult<()> {
    loop {
        match chars.next() {
            None => return Err(unterminated()),
            Some('\'') => return Ok(()),
            Some('\\') => read_escape(chars, current)?,
            Some(other) => current.push(other),
        }
    }
}

fn read_double_quoted(chars: &mut Peekable<Chars<'_>>, current: &mut String) -> AppResult<()> {
    loop {
        match chars.next() {
            None => return Err(unterminated()),
            Some('"') => return Ok(()),
            Some('\\') => read_escape(chars, current)?,
            Some(other) => current.push(other),
        }
    }
}

fn read_escape(chars: &mut Peekable<Chars<'_>>, current: &mut String) -> AppResult<()> {
    let escaped = chars
        .next()
        .ok_or_else(|| DomainError::new("redis.invalid-command", "Escape sin carácter"))?;
    match escaped {
        'n' => current.push('\n'),
        'r' => current.push('\r'),
        't' => current.push('\t'),
        'b' => current.push('\u{8}'),
        'a' => current.push('\u{7}'),
        '0' => current.push('\0'),
        'x' => {
            let high = chars
                .next()
                .and_then(|character| character.to_digit(16))
                .ok_or_else(invalid_escape)?;
            let low = chars
                .next()
                .and_then(|character| character.to_digit(16))
                .ok_or_else(invalid_escape)?;
            let byte = u8::try_from(high * 16 + low).map_err(|_| invalid_escape())?;
            current.push(char::from(byte));
        }
        other => current.push(other),
    }
    Ok(())
}

fn unterminated() -> DomainError {
    DomainError::new(
        "redis.invalid-command",
        "Hay una comilla sin cerrar en el comando",
    )
}

fn invalid_escape() -> DomainError {
    DomainError::new(
        "redis.invalid-command",
        "El escape hexadecimal no es válido (usa \\xHH)",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> RedisCommand {
        RedisCommand::parse(input).expect("comando válido")
    }

    #[test]
    fn f_10_3_parser_splits_arguments_and_respects_both_quote_styles() {
        let command = parse(r#"SET greeting "hello world" 'otra cosa'"#);
        assert_eq!(command.name(), "SET");
        assert_eq!(
            command.args(),
            &[
                "greeting".to_owned(),
                "hello world".to_owned(),
                "otra cosa".to_owned()
            ]
        );

        let quoted = parse(r#"SET k "a\"b" 'c\'d'"#);
        assert_eq!(
            quoted.args(),
            &["k".to_owned(), "a\"b".to_owned(), "c'd".to_owned()]
        );
    }

    #[test]
    fn f_10_3_parser_supports_escapes_and_empty_arguments() {
        let command = parse(r#"SET "k" "" "a\nb\tc\x41""#);
        assert_eq!(
            command.args(),
            &["k".to_owned(), String::new(), "a\nb\tcA".to_owned()]
        );

        let adjacent = parse(r#"SET foo"bar"baz"#);
        assert_eq!(adjacent.args(), &["foobarbaz".to_owned()]);
    }

    #[test]
    fn f_10_3_parser_rejects_empty_and_unterminated_commands() {
        assert_eq!(
            RedisCommand::parse("   ").expect_err("vacío").code(),
            "redis.empty-command"
        );
        assert_eq!(
            RedisCommand::parse(r#"SET "sin cerrar"#)
                .expect_err("comilla")
                .code(),
            "redis.invalid-command"
        );
        assert_eq!(
            RedisCommand::parse(r#"SET k "x\"#)
                .expect_err("escape")
                .code(),
            "redis.invalid-command"
        );
    }

    #[test]
    fn f_10_3_write_classification_covers_the_keyspace_and_configuration() {
        for input in [
            "SET k v",
            "DEL k",
            "EXPIRE k 10",
            "PERSIST k",
            "RENAME a b",
            "MOVE a 1",
            "INCR counter",
            "HSET h f v",
            "LPUSH l a",
            "SADD s a",
            "ZADD z 1 a",
            "XADD st * f v",
            "FLUSHALL",
            "CONFIG SET maxmemory 0",
            "CLIENT KILL ID 7",
        ] {
            assert!(parse(input).is_write(), "debería ser escritura: {input}");
        }

        for input in [
            "GET k",
            "HGETALL h",
            "LRANGE l 0 -1",
            "SMEMBERS s",
            "ZRANGE z 0 -1",
            "XRANGE st - +",
            "SCAN 0",
            "CONFIG GET maxmemory",
            "PING",
        ] {
            assert!(
                !parse(input).is_write(),
                "no debería ser escritura: {input}"
            );
        }
    }

    #[test]
    fn f_10_3_issue_60_known_writes_missing_from_the_old_denylist_are_writes() {
        for input in [
            "SORT lista STORE destino",
            "sort lista by peso_* store destino",
            "LMPOP 1 l LEFT",
            "ZMPOP 1 z MIN",
            "GEORADIUS g 0 0 10 km STORE destino",
            "GEORADIUSBYMEMBER g m 10 km STOREDIST destino",
            "GEOSEARCHSTORE d g FROMMEMBER m BYRADIUS 1 km",
            "ACL SETUSER mallory on >pwd +@all",
            "ACL DELUSER alice",
            "REPLICAOF host 6379",
            "SLAVEOF host 6379",
            "SAVE",
            "BGSAVE",
            "BGREWRITEAOF",
            "MODULE LOAD /tmp/x.so",
            "SLOWLOG RESET",
            "LATENCY RESET",
            "MEMORY PURGE",
            "CLIENT PAUSE 1000",
            "CLUSTER RESET",
            "COMANDO_DESCONOCIDO k",
        ] {
            assert!(parse(input).is_write(), "debería ser escritura: {input}");
        }

        for input in [
            "SORT lista",
            "SORT lista BY peso_* LIMIT 0 10",
            "SORT_RO lista",
            "GEORADIUS g 0 0 10 km",
            "GEOSEARCH g FROMMEMBER m BYRADIUS 1 km",
            "ACL WHOAMI",
            "ACL LIST",
            "SLOWLOG GET 10",
            "MEMORY USAGE k",
            "CLIENT LIST",
            "INFO memory",
            "TTL k",
            "TYPE k",
            "OBJECT ENCODING k",
            "XINFO STREAM st",
            "MODULE LIST",
        ] {
            assert!(
                !parse(input).is_write(),
                "no debería ser escritura: {input}"
            );
        }
    }

    #[test]
    fn f_10_3_issue_60_blocking_multi_pop_variants_are_forbidden() {
        for input in ["BLMPOP 0 1 l LEFT", "BZMPOP 0 1 z MIN"] {
            assert!(parse(input).is_forbidden(), "debería rechazarse: {input}");
        }
    }

    #[test]
    fn f_10_3_destructive_requires_confirmation_for_flush_mass_delete_and_config_set() {
        for input in [
            "FLUSHALL",
            "FLUSHDB",
            "CONFIG SET maxmemory 0",
            "SCRIPT FLUSH",
            "SHUTDOWN",
            "DEL 1 2 3 4 5 6 7 8 9 10",
            "UNLINK 1 2 3 4 5 6 7 8 9 10",
        ] {
            assert!(
                parse(input).is_destructive(),
                "debería ser destructivo: {input}"
            );
        }

        for input in [
            "DEL 1 2 3 4 5 6 7 8 9",
            "CONFIG GET maxmemory",
            "SCRIPT LOAD 'return 1'",
            "GET k",
        ] {
            assert!(
                !parse(input).is_destructive(),
                "no debería ser destructivo: {input}"
            );
        }
    }

    #[test]
    fn f_10_3_scripting_and_connection_modes_are_forbidden_in_v1() {
        for input in [
            "EVAL 'return 1' 0",
            "EVALSHA abc 0",
            "FCALL f 0",
            "SCRIPT LOAD 'return 1'",
            "SUBSCRIBE channel",
            "MONITOR",
            "BLPOP queue 0",
        ] {
            assert!(parse(input).is_forbidden(), "debería rechazarse: {input}");
        }

        for input in ["PING", "GET k", "SCRIPT FLUSH", "CONFIG SET a b"] {
            assert!(!parse(input).is_forbidden(), "debería permitirse: {input}");
        }
    }
}
