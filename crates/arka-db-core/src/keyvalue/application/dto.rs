// SPDX-License-Identifier: GPL-3.0-or-later

//! Conversiones de dominio a DTO del contrato para `keyvalue`.

use arka_db_contract::redis as redis_dto;
use redis_dto::{
    RedisFieldDto, RedisKeyDto, RedisKeyPageDto, RedisKeyValueDto, RedisReplyDto, RedisScoreDto,
    RedisStreamEntryDto, RedisValueDto,
};

use crate::keyvalue::domain::{KeyField, KeyPage, KeyScore, KeyValue, KeyValueEntry, RedisKey};

pub fn key_to_dto(key: &RedisKey) -> RedisKeyDto {
    RedisKeyDto {
        key: key.name().to_owned(),
        kind: key.kind().as_str().to_owned(),
        ttl_ms: key.ttl_ms(),
        size_bytes: key.size_bytes(),
        encoding: key.encoding().map(str::to_owned),
    }
}

pub fn page_to_dto(page: &KeyPage) -> RedisKeyPageDto {
    RedisKeyPageDto {
        cursor: page.cursor(),
        keys: page.keys().iter().map(key_to_dto).collect(),
        scanned: page.scanned(),
    }
}

pub fn key_value_to_dto(entry: &KeyValueEntry) -> RedisKeyValueDto {
    RedisKeyValueDto {
        key: entry.key().name().to_owned(),
        kind: entry.key().kind().as_str().to_owned(),
        ttl_ms: entry.key().ttl_ms(),
        value: value_to_dto(entry.value()),
    }
}

pub fn reply_to_dto(text: impl Into<String>) -> RedisReplyDto {
    RedisReplyDto { text: text.into() }
}

pub fn value_to_dto(value: &KeyValue) -> RedisValueDto {
    match value {
        KeyValue::String(value) => RedisValueDto::String(value.clone()),
        KeyValue::Hash(fields) => RedisValueDto::Hash(fields.iter().map(field_to_dto).collect()),
        KeyValue::List(items) => RedisValueDto::List(items.clone()),
        KeyValue::Set(items) => RedisValueDto::Set(items.clone()),
        KeyValue::ZSet(scores) => RedisValueDto::ZSet(scores.iter().map(score_to_dto).collect()),
        KeyValue::Stream(entries) => RedisValueDto::Stream(
            entries
                .iter()
                .map(|entry| RedisStreamEntryDto {
                    id: entry.id().to_owned(),
                    fields: entry.fields().iter().map(field_to_dto).collect(),
                })
                .collect(),
        ),
        KeyValue::None => RedisValueDto::None,
    }
}

fn field_to_dto(field: &KeyField) -> RedisFieldDto {
    RedisFieldDto {
        field: field.field().to_owned(),
        value: field.value().to_owned(),
    }
}

fn score_to_dto(score: &KeyScore) -> RedisScoreDto {
    RedisScoreDto {
        member: score.member().to_owned(),
        score: score.score(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyvalue::domain::{KeyKind, StreamEntry};

    #[test]
    fn f_10_1_key_page_maps_type_ttl_size_and_encoding() {
        let key = RedisKey::new("user:1", KeyKind::Hash)
            .with_ttl_ms(Some(1_500))
            .with_size_bytes(Some(64))
            .with_encoding(Some("listpack".to_owned()));
        let page = KeyPage::new(9, vec![key], 12);

        let dto = page_to_dto(&page);

        assert_eq!(dto.cursor, 9);
        assert_eq!(dto.scanned, 12);
        assert_eq!(dto.keys[0].kind, "hash");
        assert_eq!(dto.keys[0].ttl_ms, Some(1_500));
        assert_eq!(dto.keys[0].size_bytes, Some(64));
        assert_eq!(dto.keys[0].encoding.as_deref(), Some("listpack"));
    }

    #[test]
    fn f_10_2_every_value_kind_maps_to_its_dto() {
        let entry = KeyValueEntry::new(
            RedisKey::new("events", KeyKind::Stream),
            KeyValue::Stream(vec![StreamEntry::new(
                "1-0",
                vec![KeyField::new("kind", "click")],
            )]),
        )
        .expect("entrada");

        let dto = key_value_to_dto(&entry);
        assert_eq!(dto.kind, "stream");
        assert_eq!(
            dto.value,
            RedisValueDto::Stream(vec![RedisStreamEntryDto {
                id: "1-0".to_owned(),
                fields: vec![RedisFieldDto {
                    field: "kind".to_owned(),
                    value: "click".to_owned(),
                }],
            }])
        );
    }
}
