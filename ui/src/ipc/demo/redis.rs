// SPDX-License-Identifier: GPL-3.0-or-later

//! Keyspace Redis sintético: sesiones, carritos, colas, rankings y un stream de pedidos.

use arka_db_contract::redis::{
    RedisFieldDto, RedisKeyDto, RedisKeyPageDto, RedisKeyValueDto, RedisReplyDto, RedisScan,
    RedisScoreDto, RedisStreamEntryDto, RedisValueDto,
};

use super::{catalog, noise, now_ms, IpcError};

/// Claves que dice tener `db0`; el `SCAN` solo recorre las [`listed`] para no generar miles.
pub const KEYSPACE_SIZE: u64 = 48_213;

fn listed() -> Vec<String> {
    let mut keys = vec![
        "feature_flags".to_owned(),
        "online_users".to_owned(),
        "leaderboard:semanal".to_owned(),
        "queue:emails".to_owned(),
        "queue:webhooks".to_owned(),
        "stream:pedidos".to_owned(),
        "config:checkout".to_owned(),
    ];
    for n in 0..120_u64 {
        keys.push(format!("session:{:016x}", noise(n)));
    }
    for n in 0..60_u64 {
        keys.push(format!("cart:{}", 900_000 + noise(n + 500) % 99_999));
    }
    for n in 0..40_u64 {
        keys.push(format!("user:{}:profile", 1_000 + noise(n + 900) % 180_000));
    }
    for n in 0..40_u64 {
        keys.push(format!("cache:product:{}", noise(n + 1_300) % 12_480 + 1));
    }
    for n in 0..30_u64 {
        let ip = noise(n + 2_000);
        keys.push(format!(
            "rate:api:10.{}.{}.{}",
            ip % 255,
            ip / 3 % 255,
            ip / 7 % 255
        ));
    }
    // Orden de `SCAN`: estable pero no alfabético.
    keys.sort_by_key(|key| super::rows::hash(key));
    keys
}

fn kind_of(key: &str) -> &'static str {
    match key {
        "feature_flags" | "config:checkout" => "hash",
        "online_users" => "set",
        "leaderboard:semanal" => "zset",
        "stream:pedidos" => "stream",
        k if k.starts_with("queue:") => "list",
        k if k.starts_with("cart:") || k.ends_with(":profile") => "hash",
        _ => "string",
    }
}

fn ttl_of(key: &str) -> Option<i64> {
    let seed = super::rows::hash(key);
    if key.starts_with("session:") {
        Some(60_000 + (seed % 1_800_000) as i64)
    } else if key.starts_with("rate:") {
        Some(1_000 + (seed % 59_000) as i64)
    } else if key.starts_with("cache:") || key.starts_with("cart:") {
        Some(3_600_000 + (seed % 82_800_000) as i64)
    } else {
        None
    }
}

/// Glob de Redis con `*` y `?` (suficiente para la búsqueda del keyspace).
fn glob(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn ensure_redis(connection: &str) -> Result<(), IpcError> {
    let server = catalog::online(connection)?;
    if server.engine != arka_db_contract::connection::EngineKindDto::Redis {
        return Err(IpcError::new("redis.not-redis", "La conexión no es Redis"));
    }
    Ok(())
}

pub fn scan(message: &RedisScan) -> Result<RedisKeyPageDto, IpcError> {
    ensure_redis(&message.connection)?;
    let keys = listed();
    let count = message.count.clamp(10, 1_000) as usize;
    let start = (message.cursor as usize).min(keys.len());
    let end = (start + count).min(keys.len());
    let pattern = message
        .pattern
        .as_deref()
        .filter(|p| !p.is_empty())
        .unwrap_or("*");
    Ok(RedisKeyPageDto {
        cursor: if end >= keys.len() { 0 } else { end as u64 },
        keys: keys[start..end]
            .iter()
            .filter(|key| glob(pattern, key))
            .map(|key| RedisKeyDto {
                key: key.clone(),
                kind: kind_of(key).to_owned(),
                ttl_ms: ttl_of(key),
                size_bytes: Some(48 + super::rows::hash(key) % 2_400),
                encoding: Some(
                    match kind_of(key) {
                        "hash" => "listpack",
                        "set" => "hashtable",
                        "zset" => "skiplist",
                        "list" => "quicklist",
                        "stream" => "stream",
                        _ => "embstr",
                    }
                    .to_owned(),
                ),
            })
            .collect(),
        scanned: (end - start) as u64,
    })
}

fn field(field: &str, value: impl Into<String>) -> RedisFieldDto {
    RedisFieldDto {
        field: field.to_owned(),
        value: value.into(),
    }
}

pub fn key(connection: &str, key: &str) -> Result<RedisKeyValueDto, IpcError> {
    ensure_redis(connection)?;
    let seed = super::rows::hash(key);
    let value = match key {
        "feature_flags" => RedisValueDto::Hash(vec![
            field("checkout_v2", "on"),
            field("bizum", "on"),
            field("recomendaciones_ia", "10%"),
            field("nuevo_buscador", "off"),
            field("envio_gratis_umbral", "49"),
        ]),
        "config:checkout" => RedisValueDto::Hash(vec![
            field("max_items", "50"),
            field("timeout_ms", "8000"),
            field("proveedor_pago", "stripe"),
        ]),
        "online_users" => RedisValueDto::Set(
            (0..24)
                .map(|n| format!("user:{}", 1_000 + noise(n) % 180_000))
                .collect(),
        ),
        "leaderboard:semanal" => RedisValueDto::ZSet(
            (0..15)
                .map(|n| RedisScoreDto {
                    member: format!("user:{}", 1_000 + noise(n + 40) % 180_000),
                    score: (9_800 - n * 431) as f64 + 0.5,
                })
                .collect(),
        ),
        "stream:pedidos" => {
            let now = now_ms();
            RedisValueDto::Stream(
                (0..12)
                    .map(|n| RedisStreamEntryDto {
                        id: format!("{}-0", now - (n as i64) * 47_000),
                        fields: vec![
                            field("order_id", (1_248_903 - n).to_string()),
                            field(
                                "evento",
                                if n % 3 == 0 {
                                    "order.paid"
                                } else {
                                    "order.created"
                                },
                            ),
                            field(
                                "importe",
                                format!("{}.{:02}", 20 + noise(n) % 300, noise(n) % 100),
                            ),
                        ],
                    })
                    .collect(),
            )
        }
        k if k.starts_with("queue:") => RedisValueDto::List(
            (0..18)
                .map(|n| {
                    format!(
                        "{{\"id\":\"job-{:06}\",\"intentos\":{}}}",
                        noise(n + seed) % 1_000_000,
                        n % 3
                    )
                })
                .collect(),
        ),
        k if k.starts_with("cart:") => RedisValueDto::Hash(
            (0..(seed % 5 + 1))
                .map(|n| {
                    field(
                        &format!("variant:{}", noise(n + seed) % 58_330 + 1),
                        (n % 3 + 1).to_string(),
                    )
                })
                .collect(),
        ),
        k if k.ends_with(":profile") => RedisValueDto::Hash(vec![
            field("nombre", "Lucía Ortega"),
            field("idioma", "es"),
            field("nivel", "oro"),
            field(
                "ultimo_acceso",
                super::rows::timestamp(now_ms() - (seed % 86_400_000) as i64),
            ),
        ]),
        k if k.starts_with("cache:product:") => RedisValueDto::String(format!(
            "{{\"id\":{},\"precio\":\"{}.{:02}\",\"stock\":{}}}",
            k.trim_start_matches("cache:product:"),
            10 + seed % 200,
            seed % 100,
            seed % 400
        )),
        k if k.starts_with("rate:") => RedisValueDto::String((seed % 120).to_string()),
        k if k.starts_with("session:") => RedisValueDto::String(format!(
            "{{\"user_id\":{},\"csrf\":\"{:x}\",\"ua\":\"Firefox/132\"}}",
            1_000 + seed % 180_000,
            noise(seed)
        )),
        _ => RedisValueDto::None,
    };
    Ok(RedisKeyValueDto {
        key: key.to_owned(),
        kind: kind_of(key).to_owned(),
        ttl_ms: ttl_of(key),
        value,
    })
}

pub fn command(connection: &str, command: &str, confirm: bool) -> Result<RedisReplyDto, IpcError> {
    ensure_redis(connection)?;
    let parts: Vec<&str> = command.split_whitespace().collect();
    let verb = parts
        .first()
        .map(|v| v.to_ascii_uppercase())
        .unwrap_or_default();
    let text = match verb.as_str() {
        "" => return Err(IpcError::new("redis.empty", "Escribe un comando")),
        "PING" => "PONG".to_owned(),
        "DBSIZE" => format!("(integer) {KEYSPACE_SIZE}"),
        "TTL" | "PTTL" => match parts.get(1).and_then(|k| ttl_of(k)) {
            Some(ms) if verb == "TTL" => format!("(integer) {}", ms / 1_000),
            Some(ms) => format!("(integer) {ms}"),
            None => "(integer) -1".to_owned(),
        },
        "TYPE" => parts.get(1).map_or("none", |k| kind_of(k)).to_owned(),
        "GET" => match parts.get(1).map(|k| key(connection, k)) {
            Some(Ok(RedisKeyValueDto { value: RedisValueDto::String(text), .. })) => format!("\"{text}\""),
            Some(Ok(_)) => "(error) WRONGTYPE Operation against a key holding the wrong kind of value".to_owned(),
            _ => "(nil)".to_owned(),
        },
        "INFO" => "# Server\nredis_version:7.2.5\nredis_mode:standalone\nuptime_in_days:41\n# Clients\nconnected_clients:212\n# Memory\nused_memory_human:1.84G\nmaxmemory_human:4.00G\n# Keyspace\ndb0:keys=48213,expires=41877,avg_ttl=1203554".to_owned(),
        "SET" | "DEL" | "EXPIRE" | "HSET" | "LPUSH" | "FLUSHDB" | "FLUSHALL" | "UNLINK" => {
            let _ = confirm;
            return Err(IpcError::new(
                "connection.read-only",
                "«Caché de sesiones» es de producción y está en solo lectura",
            ));
        }
        _ => format!("(error) ERR el modo demo no simula «{verb}»"),
    };
    Ok(RedisReplyDto { text })
}
