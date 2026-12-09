// SPDX-License-Identifier: GPL-3.0-or-later

use crate::shared::AppResult;

use super::{KeyKind, RedisKey};

/// Campo de un hash o de una entrada de stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyField {
    field: String,
    value: String,
}

impl KeyField {
    pub fn new(field: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            value: value.into(),
        }
    }

    pub fn field(&self) -> &str {
        &self.field
    }

    pub fn value(&self) -> &str {
        &self.value
    }
}

/// Miembro de un sorted set con su puntuación.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyScore {
    member: String,
    score: f64,
}

impl KeyScore {
    pub fn new(member: impl Into<String>, score: f64) -> Self {
        Self {
            member: member.into(),
            score,
        }
    }

    pub fn member(&self) -> &str {
        &self.member
    }

    pub fn score(&self) -> f64 {
        self.score
    }
}

/// Entrada de un stream, identificada por `ms-seq`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamEntry {
    id: String,
    fields: Vec<KeyField>,
}

impl StreamEntry {
    pub fn new(id: impl Into<String>, fields: Vec<KeyField>) -> Self {
        Self {
            id: id.into(),
            fields,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn fields(&self) -> &[KeyField] {
        &self.fields
    }
}

/// Valor de una clave, ya interpretado según su tipo.
#[derive(Debug, Clone, PartialEq)]
pub enum KeyValue {
    String(String),
    Hash(Vec<KeyField>),
    List(Vec<String>),
    Set(Vec<String>),
    ZSet(Vec<KeyScore>),
    Stream(Vec<StreamEntry>),
    /// Sin valor legible (comando sin respuesta, clave vacía o tipo sin vista).
    None,
}

impl KeyValue {
    pub fn kind(&self) -> KeyKind {
        match self {
            Self::String(_) => KeyKind::String,
            Self::Hash(_) => KeyKind::Hash,
            Self::List(_) => KeyKind::List,
            Self::Set(_) => KeyKind::Set,
            Self::ZSet(_) => KeyKind::ZSet,
            Self::Stream(_) => KeyKind::Stream,
            Self::None => KeyKind::None,
        }
    }
}

/// Clave inspeccionada: metadatos y valor.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyValueEntry {
    key: RedisKey,
    value: KeyValue,
}

impl KeyValueEntry {
    pub fn new(key: RedisKey, value: KeyValue) -> AppResult<Self> {
        Ok(Self { key, value })
    }

    pub fn key(&self) -> &RedisKey {
        &self.key
    }

    pub fn value(&self) -> &KeyValue {
        &self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_10_2_key_value_kind_matches_its_variant() {
        assert_eq!(KeyValue::String("x".to_owned()).kind(), KeyKind::String);
        assert_eq!(
            KeyValue::Hash(vec![KeyField::new("f", "v")]).kind(),
            KeyKind::Hash
        );
        assert_eq!(KeyValue::List(vec!["a".to_owned()]).kind(), KeyKind::List);
        assert_eq!(KeyValue::Set(Vec::new()).kind(), KeyKind::Set);
        assert_eq!(
            KeyValue::ZSet(vec![KeyScore::new("alice", 1.5)]).kind(),
            KeyKind::ZSet
        );
        assert_eq!(
            KeyValue::Stream(vec![StreamEntry::new("1-0", Vec::new())]).kind(),
            KeyKind::Stream
        );
        assert_eq!(KeyValue::None.kind(), KeyKind::None);
    }

    #[test]
    fn f_10_2_hash_fields_and_scores_keep_their_values() {
        let field = KeyField::new("name", "Arka");
        assert_eq!((field.field(), field.value()), ("name", "Arka"));

        let score = KeyScore::new("alice", 2.5);
        assert_eq!((score.member(), score.score()), ("alice", 2.5));
    }
}
