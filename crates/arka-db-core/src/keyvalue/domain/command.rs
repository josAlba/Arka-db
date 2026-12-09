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

/// Comandos que mutan datos o configuración. Se bloquean en conexiones de solo lectura.
const WRITE_COMMANDS: &[&str] = &[
    "APPEND",
    "BITFIELD",
    "BITOP",
    "COPY",
    "DECR",
    "DECRBY",
    "DEL",
    "EXPIRE",
    "EXPIREAT",
    "FLUSHALL",
    "FLUSHDB",
    "GEOADD",
    "GETDEL",
    "GETEX",
    "GETSET",
    "HDEL",
    "HINCRBY",
    "HINCRBYFLOAT",
    "HMSET",
    "HSET",
    "HSETNX",
    "INCR",
    "INCRBY",
    "INCRBYFLOAT",
    "LINSERT",
    "LMOVE",
    "LPOP",
    "LPUSH",
    "LPUSHX",
    "LREM",
    "LSET",
    "LTRIM",
    "MIGRATE",
    "MOVE",
    "MSET",
    "MSETNX",
    "PERSIST",
    "PEXPIRE",
    "PEXPIREAT",
    "PFADD",
    "PFMERGE",
    "PSETEX",
    "PUBLISH",
    "RENAME",
    "RENAMENX",
    "RESTORE",
    "RPOP",
    "RPOPLPUSH",
    "RPUSH",
    "RPUSHX",
    "SADD",
    "SDIFFSTORE",
    "SET",
    "SETBIT",
    "SETEX",
    "SETNX",
    "SETRANGE",
    "SHUTDOWN",
    "SINTERSTORE",
    "SMOVE",
    "SPOP",
    "SPUBLISH",
    "SREM",
    "SUNIONSTORE",
    "SWAPDB",
    "UNLINK",
    "XACK",
    "XADD",
    "XAUTOCLAIM",
    "XCLAIM",
    "XDEL",
    "XGROUP",
    "XSETID",
    "XTRIM",
    "ZADD",
    "ZDIFFSTORE",
    "ZINCRBY",
    "ZINTERSTORE",
    "ZPOPMAX",
    "ZPOPMIN",
    "ZRANGESTORE",
    "ZREM",
    "ZREMRANGEBYLEX",
    "ZREMRANGEBYRANK",
    "ZREMRANGEBYSCORE",
    "ZUNIONSTORE",
];

/// Comandos que este cliente no ejecuta en v1: scripting arbitrario, modos de conexión que
/// romperían la multiplexación y comandos bloqueantes.
const FORBIDDEN_COMMANDS: &[&str] = &[
    "BLMOVE",
    "BLPOP",
    "BRPOP",
    "BRPOPLPUSH",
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

    /// `true` si el comando puede modificar datos o configuración.
    pub fn is_write(&self) -> bool {
        match self.name.as_str() {
            "CONFIG" => matches!(self.subcommand().as_str(), "SET" | "RESETSTAT"),
            "CLIENT" => self.subcommand() == "KILL",
            "SCRIPT" => matches!(self.subcommand().as_str(), "FLUSH" | "LOAD"),
            other => WRITE_COMMANDS.contains(&other),
        }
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
