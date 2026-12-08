// SPDX-License-Identifier: GPL-3.0-or-later

use crate::shared::{AppResult, DomainError};

/// Tipo de una clave Redis, tal como responde `TYPE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyKind {
    String,
    Hash,
    List,
    Set,
    ZSet,
    Stream,
    /// `TYPE` respondió `none`: la clave ya no existe.
    None,
}

impl KeyKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Hash => "hash",
            Self::List => "list",
            Self::Set => "set",
            Self::ZSet => "zset",
            Self::Stream => "stream",
            Self::None => "none",
        }
    }

    /// Interpreta la respuesta de `TYPE`. Un tipo que este cliente no conoce se trata como
    /// `None` para no inventar una vista; la clave desaparecida también es `None`.
    pub fn from_type_label(label: &str) -> Self {
        match label.trim().to_ascii_lowercase().as_str() {
            "string" => Self::String,
            "hash" => Self::Hash,
            "list" => Self::List,
            "set" => Self::Set,
            "zset" => Self::ZSet,
            "stream" => Self::Stream,
            _ => Self::None,
        }
    }
}

/// Resumen de una clave. No contiene el valor: el inspector lo pide aparte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedisKey {
    name: String,
    kind: KeyKind,
    ttl_ms: Option<i64>,
    size_bytes: Option<u64>,
    encoding: Option<String>,
}

impl RedisKey {
    /// Construye el resumen. No valida el nombre: el keyspace real es binario-safe y una clave
    /// con bytes raros no debe tumbar una página; la consola valida la entrada del usuario con
    /// [`validate_key_name`].
    pub fn new(name: impl Into<String>, kind: KeyKind) -> Self {
        Self {
            name: name.into(),
            kind,
            ttl_ms: None,
            size_bytes: None,
            encoding: None,
        }
    }

    pub fn with_ttl_ms(mut self, ttl_ms: Option<i64>) -> Self {
        // Redis usa -1 (sin expiración) y -2 (no existe); ninguno es un TTL real.
        self.ttl_ms = ttl_ms.filter(|millis| *millis >= 0);
        self
    }

    pub fn with_size_bytes(mut self, size_bytes: Option<u64>) -> Self {
        self.size_bytes = size_bytes;
        self
    }

    pub fn with_encoding(mut self, encoding: Option<String>) -> Self {
        self.encoding = encoding.filter(|value| !value.trim().is_empty());
        self
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn kind(&self) -> KeyKind {
        self.kind
    }

    pub fn ttl_ms(&self) -> Option<i64> {
        self.ttl_ms
    }

    pub fn size_bytes(&self) -> Option<u64> {
        self.size_bytes
    }

    pub fn encoding(&self) -> Option<&str> {
        self.encoding.as_deref()
    }
}

/// Comprueba que una clave puede enviarse al servidor sin ambigüedad.
pub fn validate_key_name(name: &str) -> AppResult<()> {
    if name.is_empty() {
        return Err(DomainError::new(
            "redis.invalid-key",
            "La clave no puede estar vacía",
        ));
    }
    if name.contains('\0') {
        return Err(DomainError::new(
            "redis.invalid-key",
            "La clave contiene un carácter no válido",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_10_1_key_kind_round_trips_redis_type_labels() {
        for (label, kind) in [
            ("string", KeyKind::String),
            ("hash", KeyKind::Hash),
            ("list", KeyKind::List),
            ("set", KeyKind::Set),
            ("zset", KeyKind::ZSet),
            ("stream", KeyKind::Stream),
            ("none", KeyKind::None),
            ("ReJSON-RL", KeyKind::None),
        ] {
            assert_eq!(KeyKind::from_type_label(label), kind, "tipo: {label}");
            if kind != KeyKind::None {
                assert_eq!(KeyKind::from_type_label(label).as_str(), label);
            }
        }
    }

    #[test]
    fn f_10_1_negative_ttls_are_not_reported_as_real_ttls() {
        let key = RedisKey::new("user:1", KeyKind::String).with_ttl_ms(Some(-1));
        assert_eq!(key.ttl_ms(), None);

        let expiring = RedisKey::new("user:2", KeyKind::String).with_ttl_ms(Some(0));
        assert_eq!(expiring.ttl_ms(), Some(0));
    }

    #[test]
    fn f_10_1_console_input_rejects_empty_names_and_nul() {
        assert_eq!(
            validate_key_name("").expect_err("clave vacía").code(),
            "redis.invalid-key"
        );
        assert!(validate_key_name("a\0b").is_err());
        assert!(validate_key_name("user:1").is_ok());
    }
}
