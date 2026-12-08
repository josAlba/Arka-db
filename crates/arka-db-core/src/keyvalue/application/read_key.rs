// SPDX-License-Identifier: GPL-3.0-or-later

//! Inspeccionar una clave concreta (F-10.2).

use std::sync::Arc;

use arka_db_contract::redis as redis_dto;

use crate::connections::application::{ConnectionReader, SecretReader};
use crate::connections::domain::ConnectionId;
use crate::keyvalue::application::{key_value_to_dto, KeyValueReader};
use crate::keyvalue::domain::validate_key_name;
use crate::shared::{AppResult, Ctx, DomainError, Handler};

pub struct ReadRedisKeyHandler {
    repository: Arc<dyn ConnectionReader>,
    secrets: Arc<dyn SecretReader>,
    reader: Arc<dyn KeyValueReader>,
}

impl ReadRedisKeyHandler {
    pub fn new(
        repository: Arc<dyn ConnectionReader>,
        secrets: Arc<dyn SecretReader>,
        reader: Arc<dyn KeyValueReader>,
    ) -> Self {
        Self {
            repository,
            secrets,
            reader,
        }
    }
}

#[async_trait::async_trait]
impl Handler<redis_dto::ReadRedisKey> for ReadRedisKeyHandler {
    async fn handle(
        &self,
        message: redis_dto::ReadRedisKey,
        ctx: &Ctx,
    ) -> AppResult<redis_dto::RedisKeyValueDto> {
        validate_key_name(&message.key)?;
        let connection = ConnectionId::new(message.connection)?;
        let profile = self.repository.find(&connection)?.ok_or_else(|| {
            DomainError::new("redis.connection-not-found", "La conexión no existe")
                .with_detail("connection", connection.as_str())
        })?;

        let secrets = self.secrets.resolve(&profile)?;
        let entry = self
            .reader
            .key(&profile, &secrets, &message.key, ctx)
            .await?;
        Ok(key_value_to_dto(&entry))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Mutex;

    use crate::connections::application::fakes::{FakeRepository, FakeSecrets};
    use crate::connections::application::ConnectionWriter;
    use crate::connections::domain::{
        ConnectionName, ConnectionProfile, ConnectionSecrets, Environment, ServerTarget,
    };
    use crate::keyvalue::domain::{KeyPage, KeyScan, KeyValue, KeyValueEntry, RedisKey};

    #[derive(Default)]
    struct FakeReader {
        keys: Mutex<Vec<String>>,
        value: Option<KeyValue>,
    }

    impl FakeReader {
        fn returning(value: KeyValue) -> Self {
            Self {
                keys: Mutex::new(Vec::new()),
                value: Some(value),
            }
        }
    }

    #[async_trait::async_trait]
    impl KeyValueReader for FakeReader {
        async fn scan(
            &self,
            _profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            _scan: &KeyScan,
            _ctx: &Ctx,
        ) -> AppResult<KeyPage> {
            Ok(KeyPage::new(0, Vec::new(), 0))
        }

        async fn key(
            &self,
            _profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            key: &str,
            _ctx: &Ctx,
        ) -> AppResult<KeyValueEntry> {
            self.keys.lock().expect("lock").push(key.to_owned());
            let value = self
                .value
                .clone()
                .ok_or_else(|| DomainError::new("redis.key-not-found", "La clave no existe"))?;
            let summary = RedisKey::new(key, value.kind())
                .with_ttl_ms(Some(60_000))
                .with_size_bytes(Some(12))
                .with_encoding(Some("embstr".to_owned()));
            KeyValueEntry::new(summary, value)
        }
    }

    fn handler(reader: Arc<FakeReader>) -> ReadRedisKeyHandler {
        let repository = Arc::new(FakeRepository::default());
        let target = ServerTarget::new("127.0.0.1", 6379, None, None).expect("destino");
        let profile = ConnectionProfile::redis(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Cache").expect("nombre"),
            target,
            Environment::Dev,
        )
        .expect("perfil");
        repository.save(&profile).expect("guardar");
        ReadRedisKeyHandler::new(repository, Arc::new(FakeSecrets::default()), reader)
    }

    #[test]
    fn f_10_2_read_key_maps_the_value_and_metadata() {
        let reader = Arc::new(FakeReader::returning(KeyValue::String("hola".to_owned())));
        let handler = handler(Arc::clone(&reader));

        let dto = pollster::block_on(handler.handle(
            redis_dto::ReadRedisKey {
                connection: "conn-1".to_owned(),
                key: "greeting".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect("clave");

        assert_eq!(dto.key, "greeting");
        assert_eq!(dto.kind, "string");
        assert_eq!(dto.ttl_ms, Some(60_000));
        assert_eq!(
            dto.value,
            redis_dto::RedisValueDto::String("hola".to_owned())
        );
        assert_eq!(
            reader.keys.lock().expect("lock").clone(),
            vec!["greeting".to_owned()]
        );
    }

    #[test]
    fn f_10_2_inspector_rejects_empty_keys_before_reading() {
        let reader = Arc::new(FakeReader::returning(KeyValue::None));
        let handler = handler(Arc::clone(&reader));

        let error = pollster::block_on(handler.handle(
            redis_dto::ReadRedisKey {
                connection: "conn-1".to_owned(),
                key: String::new(),
            },
            &Ctx::new(),
        ))
        .expect_err("clave vacía");

        assert_eq!(error.code(), "redis.invalid-key");
        assert!(reader.keys.lock().expect("lock").is_empty());
    }

    #[test]
    fn f_10_2_missing_keys_keep_the_adapter_code() {
        let reader = Arc::new(FakeReader::default());
        let handler = handler(reader);

        let error = pollster::block_on(handler.handle(
            redis_dto::ReadRedisKey {
                connection: "conn-1".to_owned(),
                key: "missing".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect_err("no existe");

        assert_eq!(error.code(), "redis.key-not-found");
    }

    #[test]
    fn f_10_2_unknown_connection_is_reported() {
        let handler = handler(Arc::new(FakeReader::returning(KeyValue::None)));

        let error = pollster::block_on(handler.handle(
            redis_dto::ReadRedisKey {
                connection: "conn-404".to_owned(),
                key: "x".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect_err("sin conexión");

        assert_eq!(error.code(), "redis.connection-not-found");
    }
}
