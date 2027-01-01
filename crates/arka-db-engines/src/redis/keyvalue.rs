// SPDX-License-Identifier: GPL-3.0-or-later

//! Keyspace, inspector de claves y consola Redis (F-10.1, F-10.2, F-10.3).
//!
//! `scan` usa `SCAN` por cursor con metadatos en un pipeline por clave; nunca `KEYS *`. `key`
//! lee el valor según `TYPE` y `command` ejecuta un comando ya tokenizado por el dominio.
//! Todas las escrituras se rechazan en conexiones bloqueadas y los comandos destructivos exigen
//! confirmación; los adaptadores no confían en la UI.

use std::collections::HashSet;
use std::time::Duration;

use arka_db_core::connections::{ConnectionProfile, ConnectionSecrets};
use arka_db_core::keyvalue::application::{KeyValueReader, RedisCommandExecutor};
use arka_db_core::keyvalue::domain::{
    KeyField, KeyKind, KeyPage, KeyScan, KeyScore, KeyValue, KeyValueEntry, RedisCommand, RedisKey,
    StreamEntry,
};
use arka_db_core::shared::{AppResult, Ctx, DomainError};
use redis::Value;

use super::connect::{command_error, connect, redis_error};

/// Tope de elementos que el inspector devuelve por colección.
///
/// Un list/set/zset de millones de entradas no cabe en una vista de escritorio; el corte es
/// explícito en la documentación de la feature, no un valor inventado del servidor.
const MAX_COLLECTION_ITEMS: usize = 10_000;
/// Entradas de stream por inspección. Los streams crecen sin límite por diseño.
const MAX_STREAM_ENTRIES: usize = 1_000;
/// Elementos que se piden por página de `HSCAN`/`SSCAN`.
const SCAN_PAGE_COUNT: usize = 500;
/// Límite de una operación corta de keyspace/consola.
const OPERATION_TIMEOUT: Duration = Duration::from_secs(15);

pub struct RedisKeyValueReader;

impl RedisKeyValueReader {
    pub fn new() -> Self {
        Self
    }

    fn ensure_active(ctx: &Ctx) -> AppResult<()> {
        if ctx.is_cancelled() {
            return Err(DomainError::new(
                "redis.cancelled",
                "La lectura del keyspace se canceló",
            ));
        }
        Ok(())
    }
}

impl Default for RedisKeyValueReader {
    fn default() -> Self {
        Self::new()
    }
}

pub struct RedisCommandRunner;

impl RedisCommandRunner {
    pub fn new() -> Self {
        Self
    }
}

impl Default for RedisCommandRunner {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl KeyValueReader for RedisKeyValueReader {
    async fn scan(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        scan: &KeyScan,
        ctx: &Ctx,
    ) -> AppResult<KeyPage> {
        Self::ensure_active(ctx)?;
        let (mut connection, _) = connect_with_timeout(profile, secrets).await?;
        Self::ensure_active(ctx)?;

        let mut command = redis::cmd("SCAN");
        command.arg(scan.cursor());
        if let Some(pattern) = scan.pattern() {
            command.arg("MATCH").arg(pattern);
        }
        command.arg("COUNT").arg(scan.count());

        let reply: Value = timeout(command.query_async(&mut connection)).await?;
        let (cursor, scanned, _) = parse_scan_reply(&reply)?;
        let mut names = raw_key_names(&reply);
        // `SCAN` puede repetir una clave entre páginas (y dentro de una); no se duplica la fila.
        let mut seen = HashSet::new();
        names.retain(|name| seen.insert(name.clone()));
        Self::ensure_active(ctx)?;

        let mut keys = Vec::with_capacity(names.len());
        if !names.is_empty() {
            let mut pipeline = redis::pipe();
            for name in &names {
                pipeline.cmd("TYPE").arg(name);
                pipeline.cmd("PTTL").arg(name);
                pipeline.cmd("MEMORY").arg("USAGE").arg(name);
                pipeline.cmd("OBJECT").arg("ENCODING").arg(name);
            }
            // `ignore_errors` deja que una clave borrada entre `SCAN` y los metadatos no tumbe
            // la página entera.
            let values: Vec<Value> =
                timeout(pipeline.ignore_errors().query_async(&mut connection)).await?;

            for (index, name) in names.iter().enumerate() {
                Self::ensure_active(ctx)?;
                let chunk = values.get(index * 4..index * 4 + 4).unwrap_or_default();
                let Some(kind_label) = chunk.first().and_then(value_to_string) else {
                    continue;
                };
                let kind = KeyKind::from_type_label(&kind_label);
                if kind == KeyKind::None {
                    // La clave desapareció entre SCAN y TYPE: no se inventa una fila.
                    continue;
                }
                let key = RedisKey::new(displayed_key(name), kind)
                    .with_ttl_ms(chunk.get(1).and_then(value_to_i64))
                    .with_size_bytes(
                        chunk
                            .get(2)
                            .and_then(value_to_i64)
                            .and_then(|bytes| u64::try_from(bytes).ok()),
                    )
                    .with_encoding(chunk.get(3).and_then(value_to_string));
                keys.push(key);
            }
        }

        Ok(KeyPage::new(cursor, keys, scanned))
    }

    async fn key(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        key: &str,
        ctx: &Ctx,
    ) -> AppResult<KeyValueEntry> {
        Self::ensure_active(ctx)?;
        let (mut connection, _) = connect_with_timeout(profile, secrets).await?;
        Self::ensure_active(ctx)?;

        let name = key;
        let mut key = name.as_bytes().to_vec();
        let mut kind = read_kind(&mut connection, &key).await?;
        // El nombre literal manda; si no existe, puede ser una clave binaria mostrada escapada.
        if let (KeyKind::None, Some(binary)) = (kind, binary_key(name)) {
            kind = read_kind(&mut connection, &binary).await?;
            key = binary;
        }
        let key = key.as_slice();
        if kind == KeyKind::None {
            return Err(key_not_found(name));
        }

        let ttl: Value = timeout(redis::cmd("PTTL").arg(key).query_async(&mut connection)).await?;
        Self::ensure_active(ctx)?;

        // Memoria y encoding son metadatos opcionales: si el servidor no los da, se omiten.
        let size = optional_metadata(&mut connection, &[b"MEMORY", b"USAGE", key])
            .await
            .and_then(|value| value_to_i64(&value))
            .and_then(|bytes| u64::try_from(bytes).ok());
        let encoding = optional_metadata(&mut connection, &[b"OBJECT", b"ENCODING", key])
            .await
            .and_then(|value| value_to_string(&value));

        let value = read_value(&mut connection, key, kind, ctx).await?;
        Self::ensure_active(ctx)?;

        let summary = RedisKey::new(name, kind)
            .with_ttl_ms(value_to_i64(&ttl))
            .with_size_bytes(size)
            .with_encoding(encoding);
        KeyValueEntry::new(summary, value)
    }
}

#[async_trait::async_trait]
impl RedisCommandExecutor for RedisCommandRunner {
    async fn run(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        command: &RedisCommand,
        confirm_destructive: bool,
        ctx: &Ctx,
    ) -> AppResult<String> {
        if ctx.is_cancelled() {
            return Err(DomainError::new(
                "redis.cancelled",
                "El comando se canceló antes de ejecutarse",
            ));
        }
        if command.is_forbidden() {
            return Err(DomainError::new(
                "redis.command-not-allowed",
                "Este comando no se permite en la consola: scripting, bloqueantes o modos de conexión",
            )
            .with_detail("command", command.name()));
        }
        if profile.read_only().is_locked() && command.is_write() {
            return Err(read_only());
        }
        if command.is_destructive() && !confirm_destructive {
            return Err(DomainError::new(
                "redis.confirmation-required",
                "El comando es destructivo: revisa su impacto y confirma antes de ejecutarlo",
            )
            .with_detail("command", command.name()));
        }

        let (mut connection, _) = connect_with_timeout(profile, secrets).await?;
        let mut cmd = redis::cmd(command.name());
        for argument in command.args() {
            cmd.arg(argument);
        }
        let reply: Value = timeout_command(cmd.query_async(&mut connection)).await?;
        Ok(format_reply(&reply))
    }
}

async fn connect_with_timeout(
    profile: &ConnectionProfile,
    secrets: &ConnectionSecrets,
) -> AppResult<(redis::aio::MultiplexedConnection, u32)> {
    match tokio::time::timeout(OPERATION_TIMEOUT, connect(profile, secrets)).await {
        Ok(result) => result,
        Err(_) => Err(DomainError::new(
            "redis.timeout",
            "Redis no respondió a tiempo",
        )),
    }
}

async fn timeout<T>(
    future: impl std::future::Future<Output = redis::RedisResult<T>>,
) -> AppResult<T> {
    match tokio::time::timeout(OPERATION_TIMEOUT, future).await {
        Ok(result) => result.map_err(redis_error),
        Err(_) => Err(DomainError::new(
            "redis.timeout",
            "Redis no respondió a tiempo",
        )),
    }
}

async fn timeout_command<T>(
    future: impl std::future::Future<Output = redis::RedisResult<T>>,
) -> AppResult<T> {
    match tokio::time::timeout(OPERATION_TIMEOUT, future).await {
        Ok(result) => result.map_err(command_error),
        Err(_) => Err(DomainError::new(
            "redis.timeout",
            "Redis no respondió a tiempo",
        )),
    }
}

async fn optional_metadata(
    connection: &mut redis::aio::MultiplexedConnection,
    parts: &[&[u8]],
) -> Option<Value> {
    let mut command = redis::Cmd::new();
    for part in parts {
        command.arg(*part);
    }
    command.query_async(connection).await.ok()
}

async fn read_kind(
    connection: &mut redis::aio::MultiplexedConnection,
    key: &[u8],
) -> AppResult<KeyKind> {
    let label: Value = timeout(redis::cmd("TYPE").arg(key).query_async(connection)).await?;
    Ok(value_to_string(&label)
        .map(|label| KeyKind::from_type_label(&label))
        .unwrap_or(KeyKind::None))
}

/// Nombre visible de una clave. Los nombres son binarios: si no es texto se muestra como
/// `redis-cli`, con `\\xNN` y las barras duplicadas, y [`binary_key`] lo deshace.
fn displayed_key(name: &[u8]) -> String {
    match std::str::from_utf8(name) {
        Ok(text) if !text.contains('\0') => text.to_owned(),
        _ => name
            .iter()
            .map(|byte| match byte {
                b'\\' => "\\\\".to_owned(),
                0x20..=0x7e => char::from(*byte).to_string(),
                _ => format!("\\x{byte:02x}"),
            })
            .collect(),
    }
}

/// Bytes de un nombre escapado por [`displayed_key`]; `None` si no es uno.
fn binary_key(name: &str) -> Option<Vec<u8>> {
    if !name.contains("\\x") || !name.is_ascii() {
        return None;
    }
    let mut bytes = Vec::with_capacity(name.len());
    let mut rest = name.as_bytes();
    while let Some((first, tail)) = rest.split_first() {
        rest = match (first, tail) {
            (b'\\', [b'\\', tail @ ..]) => {
                bytes.push(b'\\');
                tail
            }
            (b'\\', [b'x', high, low, tail @ ..]) => {
                let hex = [*high, *low];
                bytes.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
                tail
            }
            (b'\\', _) => return None,
            (byte, tail) => {
                bytes.push(*byte);
                tail
            }
        };
    }
    Some(bytes)
}

fn raw_key_names(reply: &Value) -> Vec<Vec<u8>> {
    let Value::Array(parts) = reply else {
        return Vec::new();
    };
    match parts.get(1) {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| match item {
                Value::BulkString(bytes) => Some(bytes.clone()),
                other => value_to_string(other).map(String::into_bytes),
            })
            .collect(),
        _ => Vec::new(),
    }
}

async fn read_value(
    connection: &mut redis::aio::MultiplexedConnection,
    key: &[u8],
    kind: KeyKind,
    ctx: &Ctx,
) -> AppResult<KeyValue> {
    let value = match kind {
        KeyKind::String => {
            let reply: Value = timeout(redis::cmd("GET").arg(key).query_async(connection)).await?;
            match &reply {
                Value::Nil => return Err(key_not_found(&displayed_key(key))),
                other => KeyValue::String(value_to_string(other).unwrap_or_default()),
            }
        }
        KeyKind::Hash => {
            let flat = scan_collection(connection, key, kind, ctx).await?;
            KeyValue::Hash(
                flat.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|[field, value]| KeyField::new(field.clone(), value.clone()))
                    .collect(),
            )
        }
        KeyKind::Set => KeyValue::Set(scan_collection(connection, key, kind, ctx).await?),
        KeyKind::List => {
            let reply: Value = timeout(
                collection_range_command(kind, key, MAX_COLLECTION_ITEMS).query_async(connection),
            )
            .await?;
            KeyValue::List(truncated(strings(&reply)))
        }
        KeyKind::ZSet => {
            let reply: Value = timeout(
                collection_range_command(kind, key, MAX_COLLECTION_ITEMS).query_async(connection),
            )
            .await?;
            KeyValue::ZSet(truncated(pairs_to_scores(&reply)))
        }
        KeyKind::Stream => {
            let reply: Value = timeout(
                redis::cmd("XRANGE")
                    .arg(key)
                    .arg("-")
                    .arg("+")
                    .arg("COUNT")
                    .arg(MAX_STREAM_ENTRIES)
                    .query_async(connection),
            )
            .await?;
            KeyValue::Stream(stream_entries(&reply))
        }
        KeyKind::None => return Err(key_not_found(&displayed_key(key))),
    };
    Ok(value)
}

/// Rango de lista o zset ya limitado en el servidor (#62): nunca `0 -1`.
fn collection_range_command(kind: KeyKind, key: &[u8], limit: usize) -> redis::Cmd {
    let last = i64::try_from(limit.saturating_sub(1)).unwrap_or(i64::MAX);
    let mut command = match kind {
        KeyKind::ZSet => redis::cmd("ZRANGE"),
        _ => redis::cmd("LRANGE"),
    };
    command.arg(key).arg(0).arg(last);
    if kind == KeyKind::ZSet {
        command.arg("WITHSCORES");
    }
    command
}

/// Página `HSCAN`/`SSCAN` de una colección sin orden (#62).
fn collection_scan_command(kind: KeyKind, key: &[u8], cursor: u64, count: usize) -> redis::Cmd {
    let mut command = match kind {
        KeyKind::Hash => redis::cmd("HSCAN"),
        _ => redis::cmd("SSCAN"),
    };
    command.arg(key).arg(cursor).arg("COUNT").arg(count);
    command
}

/// Recorre un hash o set con cursor y corta al llegar al tope del inspector, de modo que el
/// proceso nunca materializa la colección entera.
async fn scan_collection(
    connection: &mut redis::aio::MultiplexedConnection,
    key: &[u8],
    kind: KeyKind,
    ctx: &Ctx,
) -> AppResult<Vec<String>> {
    let width = if kind == KeyKind::Hash { 2 } else { 1 };
    let mut pager = CollectionPager::new(MAX_COLLECTION_ITEMS, width);
    loop {
        RedisKeyValueReader::ensure_active(ctx)?;
        let command = collection_scan_command(kind, key, pager.cursor(), SCAN_PAGE_COUNT);
        let reply: Value = timeout(command.query_async(connection)).await?;
        if !pager.absorb(&reply)? {
            return Ok(pager.into_items());
        }
    }
}

/// Acumulador de páginas `HSCAN`/`SSCAN`: deduplica (el cursor puede repetir elementos),
/// conserva pares campo/valor completos y deja de pedir páginas al llegar al límite.
struct CollectionPager {
    limit: usize,
    width: usize,
    cursor: u64,
    seen: HashSet<String>,
    items: Vec<String>,
}

impl CollectionPager {
    fn new(limit: usize, width: usize) -> Self {
        Self {
            limit,
            width: width.max(1),
            cursor: 0,
            seen: HashSet::new(),
            items: Vec::new(),
        }
    }

    fn cursor(&self) -> u64 {
        self.cursor
    }

    fn entries(&self) -> usize {
        self.items.len() / self.width
    }

    /// Incorpora una página. Devuelve `true` si hay que pedir la siguiente.
    fn absorb(&mut self, reply: &Value) -> AppResult<bool> {
        let (cursor, _, flat) = parse_scan_reply(reply)?;
        self.cursor = cursor;
        for entry in flat.chunks_exact(self.width) {
            if self.entries() >= self.limit {
                break;
            }
            if self.seen.insert(entry[0].clone()) {
                self.items.extend_from_slice(entry);
            }
        }
        Ok(cursor != 0 && self.entries() < self.limit)
    }

    fn into_items(self) -> Vec<String> {
        self.items
    }
}

/// Recorta una colección al tope del inspector como red de seguridad: el servidor ya limita
/// list y zset con el rango, y hash/set se paginan con cursor.
fn truncated<T>(mut items: Vec<T>) -> Vec<T> {
    items.truncate(MAX_COLLECTION_ITEMS);
    items
}

fn key_not_found(key: &str) -> DomainError {
    DomainError::new("redis.key-not-found", "La clave no existe")
        .with_detail("key", redacted_key(key))
}

fn read_only() -> DomainError {
    DomainError::new(
        "redis.read-only",
        "La conexión está en solo lectura: desbloquea la sesión para ejecutar escrituras",
    )
}

fn redacted_key(key: &str) -> String {
    // La clave puede contener datos personales; el detalle usa una versión corta y truncada.
    const LIMIT: usize = 64;
    if key.chars().count() <= LIMIT {
        key.to_owned()
    } else {
        let head: String = key.chars().take(LIMIT).collect();
        format!("{head}…")
    }
}

fn parse_scan_reply(value: &Value) -> AppResult<(u64, u64, Vec<String>)> {
    let Value::Array(parts) = value else {
        return Err(scan_failed());
    };
    let Some(cursor) = parts.first().and_then(value_to_string) else {
        return Err(scan_failed());
    };
    let cursor = cursor
        .parse::<u64>()
        .map_err(|_| DomainError::new("redis.scan-failed", "Redis devolvió un cursor ilegible"))?;
    let names = parts.get(1).map(strings).unwrap_or_default();
    let scanned = u64::try_from(names.len()).unwrap_or(u64::MAX);
    Ok((cursor, scanned, names))
}

fn scan_failed() -> DomainError {
    DomainError::new(
        "redis.scan-failed",
        "Redis devolvió una página de SCAN inesperada",
    )
}

fn strings(value: &Value) -> Vec<String> {
    match value {
        Value::Array(items) | Value::Set(items) => {
            items.iter().filter_map(value_to_string).collect()
        }
        Value::Nil => Vec::new(),
        other => value_to_string(other).into_iter().collect(),
    }
}

fn value_to_string(value: &Value) -> Option<String> {
    match value {
        Value::BulkString(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        Value::SimpleString(text) => Some(text.clone()),
        Value::VerbatimString { text, .. } => Some(text.clone()),
        Value::Int(number) => Some(number.to_string()),
        Value::Double(number) => Some(number.to_string()),
        Value::Boolean(flag) => Some(flag.to_string()),
        Value::Okay => Some("OK".to_owned()),
        _ => None,
    }
}

fn value_to_i64(value: &Value) -> Option<i64> {
    match value {
        Value::Int(number) => Some(*number),
        Value::BulkString(bytes) => std::str::from_utf8(bytes).ok()?.trim().parse().ok(),
        Value::SimpleString(text) => text.trim().parse().ok(),
        Value::Double(number) if number.fract() == 0.0 => Some(*number as i64),
        _ => None,
    }
}

fn pairs_to_fields(value: &Value) -> Vec<KeyField> {
    match value {
        Value::Map(pairs) => pairs
            .iter()
            .filter_map(|(field, value)| {
                Some(KeyField::new(
                    value_to_string(field)?,
                    value_to_string(value)?,
                ))
            })
            .collect(),
        Value::Array(items) => items
            .as_chunks::<2>()
            .0
            .iter()
            .filter_map(|pair| {
                Some(KeyField::new(
                    value_to_string(&pair[0])?,
                    value_to_string(&pair[1])?,
                ))
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn pairs_to_scores(value: &Value) -> Vec<KeyScore> {
    let items = match value {
        Value::Array(items) => items.as_slice(),
        _ => return Vec::new(),
    };
    items
        .as_chunks::<2>()
        .0
        .iter()
        .filter_map(|pair| {
            let member = value_to_string(&pair[0])?;
            let score = value_to_string(&pair[1])?.parse::<f64>().ok()?;
            Some(KeyScore::new(member, score))
        })
        .collect()
}

fn stream_entries(value: &Value) -> Vec<StreamEntry> {
    let Value::Array(entries) = value else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|entry| {
            let Value::Array(parts) = entry else {
                return None;
            };
            let id = value_to_string(parts.first()?)?;
            let fields = parts.get(1).map(pairs_to_fields).unwrap_or_default();
            Some(StreamEntry::new(id, fields))
        })
        .collect()
}

/// Representación de texto legible de una respuesta, como la consola de `redis-cli`.
pub fn format_reply(value: &Value) -> String {
    match value {
        Value::Nil => "(nil)".to_owned(),
        Value::Int(number) => format!("(integer) {number}"),
        Value::Double(number) => format!("(double) {number}"),
        Value::Boolean(flag) => format!("(boolean) {flag}"),
        Value::Okay => "OK".to_owned(),
        Value::SimpleString(text) => text.clone(),
        Value::BulkString(bytes) => format_bulk(&String::from_utf8_lossy(bytes)),
        Value::VerbatimString { text, .. } => format_bulk(text),
        Value::Array(items) | Value::Set(items) => {
            if items.is_empty() {
                "(empty array)".to_owned()
            } else {
                items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| format!("{}) {}", index + 1, format_nested(item)))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        Value::Map(pairs) => {
            if pairs.is_empty() {
                "(empty map)".to_owned()
            } else {
                pairs
                    .iter()
                    .enumerate()
                    .map(|(index, (key, value))| {
                        format!(
                            "{}) {} => {}",
                            index + 1,
                            format_nested(key),
                            format_nested(value)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        Value::ServerError(error) => format!("(error) {error}"),
        other => format!("{other:?}"),
    }
}

fn format_nested(value: &Value) -> String {
    match value {
        Value::Array(items) if !items.is_empty() => {
            let inner = items
                .iter()
                .map(format_nested)
                .collect::<Vec<_>>()
                .join(", ");
            format!("[{inner}]")
        }
        Value::Map(pairs) if !pairs.is_empty() => {
            let inner = pairs
                .iter()
                .map(|(key, value)| format!("{}: {}", format_nested(key), format_nested(value)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{{{inner}}}")
        }
        other => format_reply(other),
    }
}

fn format_bulk(text: &str) -> String {
    format!("\"{}\"", text.escape_debug())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packed(command: &redis::Cmd) -> String {
        String::from_utf8_lossy(&command.get_packed_command()).into_owned()
    }

    fn scan_page(cursor: &str, items: &[&str]) -> Value {
        Value::Array(vec![
            Value::BulkString(cursor.as_bytes().to_vec()),
            Value::Array(
                items
                    .iter()
                    .map(|item| Value::BulkString(item.as_bytes().to_vec()))
                    .collect(),
            ),
        ])
    }

    #[test]
    fn f_10_2_issue_62_zset_and_list_are_limited_on_the_server() {
        let zset = packed(&collection_range_command(KeyKind::ZSet, b"z", 3));
        assert!(zset.contains("ZRANGE"), "{zset}");
        assert!(
            zset.contains("\r\n0\r\n") && zset.contains("\r\n2\r\n"),
            "{zset}"
        );
        assert!(
            !zset.contains("-1"),
            "nunca pide la colección entera: {zset}"
        );

        let list = packed(&collection_range_command(KeyKind::List, b"l", 3));
        assert!(
            list.contains("LRANGE") && list.contains("\r\n2\r\n"),
            "{list}"
        );
    }

    #[test]
    fn f_10_2_issue_62_hash_and_set_are_paged_with_a_cursor() {
        let hash = packed(&collection_scan_command(KeyKind::Hash, b"h", 0, 10));
        assert!(hash.contains("HSCAN") && hash.contains("COUNT"), "{hash}");
        let set = packed(&collection_scan_command(KeyKind::Set, b"s", 7, 10));
        assert!(set.contains("SSCAN") && set.contains("\r\n7\r\n"), "{set}");
    }

    #[test]
    fn f_10_2_issue_62_cursor_pager_stops_at_the_limit_and_deduplicates() {
        let mut pager = CollectionPager::new(3, 1);
        assert_eq!(pager.cursor(), 0);

        let more = pager
            .absorb(&scan_page("5", &["a", "b", "a"]))
            .expect("página");
        assert!(more, "el cursor no ha terminado y falta llegar al límite");
        assert_eq!(pager.cursor(), 5);

        let more = pager
            .absorb(&scan_page("9", &["b", "c", "d", "e"]))
            .expect("página");
        assert!(!more, "alcanzado el límite no se piden más páginas");
        assert_eq!(pager.into_items(), vec!["a", "b", "c"]);
    }

    #[test]
    fn f_10_2_issue_62_hash_pager_keeps_whole_field_value_pairs() {
        let mut pager = CollectionPager::new(2, 2);
        let more = pager
            .absorb(&scan_page("0", &["f1", "v1", "f2", "v2", "f3", "v3"]))
            .expect("página");
        assert!(!more, "cursor 0: el recorrido ha terminado");
        assert_eq!(pager.into_items(), vec!["f1", "v1", "f2", "v2"]);
    }

    #[test]
    fn f_10_1_scan_reply_parses_cursor_and_keys() {
        let value = Value::Array(vec![
            Value::BulkString(b"42".to_vec()),
            Value::Array(vec![
                Value::BulkString(b"user:1".to_vec()),
                Value::BulkString(b"user:2".to_vec()),
            ]),
        ]);

        let (cursor, scanned, names) = parse_scan_reply(&value).expect("página");
        assert_eq!(cursor, 42);
        assert_eq!(scanned, 2);
        assert_eq!(names, vec!["user:1".to_owned(), "user:2".to_owned()]);
    }

    #[test]
    fn f_10_1_binary_key_names_are_shown_escaped_and_can_be_opened() {
        for name in [&b"rt:\xff\\x\n"[..], b"a\0b", b"\xc3"] {
            let shown = displayed_key(name);
            assert!(shown.is_ascii() && !shown.contains('\0'), "{shown}");
            assert_eq!(binary_key(&shown).as_deref(), Some(name), "{shown}");
        }
        assert_eq!(displayed_key("niño:\\x".as_bytes()), "niño:\\x");
        assert_eq!(binary_key("user:1"), None);
        assert_eq!(binary_key("mal\\xZZ"), None);
    }

    #[test]
    fn f_10_1_scan_reply_rejects_unexpected_shapes() {
        let error = parse_scan_reply(&Value::Int(1)).expect_err("forma inesperada");
        assert_eq!(error.code(), "redis.scan-failed");

        let error = parse_scan_reply(&Value::Array(vec![Value::BulkString(b"x".to_vec())]))
            .expect_err("cursor ilegible");
        assert_eq!(error.code(), "redis.scan-failed");
    }

    #[test]
    fn f_10_2_hash_list_set_zset_and_stream_values_are_parsed() {
        let hash = Value::Array(vec![
            Value::BulkString(b"name".to_vec()),
            Value::BulkString(b"Arka".to_vec()),
        ]);
        assert_eq!(pairs_to_fields(&hash), vec![KeyField::new("name", "Arka")]);

        let zset = Value::Array(vec![
            Value::BulkString(b"alice".to_vec()),
            Value::BulkString(b"1.5".to_vec()),
            Value::BulkString(b"bob".to_vec()),
            Value::BulkString(b"2".to_vec()),
        ]);
        assert_eq!(
            pairs_to_scores(&zset),
            vec![KeyScore::new("alice", 1.5), KeyScore::new("bob", 2.0)]
        );

        let stream = Value::Array(vec![Value::Array(vec![
            Value::BulkString(b"1-0".to_vec()),
            Value::Array(vec![
                Value::BulkString(b"kind".to_vec()),
                Value::BulkString(b"click".to_vec()),
            ]),
        ])]);
        assert_eq!(
            stream_entries(&stream),
            vec![StreamEntry::new(
                "1-0",
                vec![KeyField::new("kind", "click")]
            )]
        );

        let list = Value::Array(vec![
            Value::BulkString(b"a".to_vec()),
            Value::BulkString(b"b".to_vec()),
        ]);
        assert_eq!(strings(&list), vec!["a".to_owned(), "b".to_owned()]);
    }

    #[test]
    fn f_10_3_reply_formatting_covers_nil_ints_bulk_arrays_and_errors() {
        assert_eq!(format_reply(&Value::Nil), "(nil)");
        assert_eq!(format_reply(&Value::Int(7)), "(integer) 7");
        assert_eq!(
            format_reply(&Value::BulkString(b"hello".to_vec())),
            "\"hello\""
        );
        assert_eq!(format_reply(&Value::Okay), "OK");
        assert_eq!(
            format_reply(&Value::Array(vec![
                Value::BulkString(b"a".to_vec()),
                Value::Int(2),
            ])),
            "1) \"a\"\n2) (integer) 2"
        );
    }

    #[test]
    fn f_10_3_command_errors_have_stable_codes() {
        let wrong = redis::RedisError::from((
            redis::ErrorKind::Server(redis::ServerErrorKind::ResponseError),
            "WRONGTYPE Operation",
        ));
        assert_eq!(command_error(wrong).code(), "redis.wrong-type");

        let unknown = redis::RedisError::from((
            redis::ErrorKind::Server(redis::ServerErrorKind::ResponseError),
            "ERR unknown command 'NOPE'",
        ));
        assert_eq!(command_error(unknown).code(), "redis.unknown-command");

        let permission = redis::RedisError::from((
            redis::ErrorKind::Server(redis::ServerErrorKind::NoPerm),
            "NOPERM this user has no permissions",
        ));
        assert_eq!(command_error(permission).code(), "redis.permission-denied");
    }
}
