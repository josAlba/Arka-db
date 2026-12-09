// SPDX-License-Identifier: GPL-3.0-or-later

//! Recorrer el keyspace con `SCAN` (F-10.1).

use std::sync::Arc;

use arka_db_contract::redis as redis_dto;

use crate::connections::application::{ConnectionReader, SecretReader};
use crate::connections::domain::ConnectionId;
use crate::keyvalue::application::{page_to_dto, KeyValueReader};
use crate::keyvalue::domain::KeyScan;
use crate::shared::{AppResult, Ctx, DomainError, Handler};

pub struct ScanRedisKeysHandler {
    repository: Arc<dyn ConnectionReader>,
    secrets: Arc<dyn SecretReader>,
    reader: Arc<dyn KeyValueReader>,
}

impl ScanRedisKeysHandler {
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
impl Handler<redis_dto::RedisScan> for ScanRedisKeysHandler {
    async fn handle(
        &self,
        message: redis_dto::RedisScan,
        ctx: &Ctx,
    ) -> AppResult<redis_dto::RedisKeyPageDto> {
        let connection = ConnectionId::new(message.connection)?;
        let profile = self.repository.find(&connection)?.ok_or_else(|| {
            DomainError::new("redis.connection-not-found", "La conexión no existe")
                .with_detail("connection", connection.as_str())
        })?;

        let scan = KeyScan::new(message.cursor, message.pattern, message.count);
        let secrets = self.secrets.resolve(&profile)?;
        let page = self.reader.scan(&profile, &secrets, &scan, ctx).await?;
        Ok(page_to_dto(&page))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Mutex;

    use crate::keyvalue::domain::{KeyKind, RedisKey};

    use crate::connections::application::fakes::{FakeRepository, FakeSecrets};
    use crate::connections::application::ConnectionWriter;
    use crate::connections::domain::{
        ConnectionName, ConnectionProfile, ConnectionSecrets, Environment, ServerTarget,
    };
    use crate::keyvalue::domain::{KeyPage, KeyValueEntry};

    #[derive(Default)]
    struct FakeReader {
        scans: Mutex<Vec<KeyScan>>,
    }

    #[async_trait::async_trait]
    impl KeyValueReader for FakeReader {
        async fn scan(
            &self,
            _profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            scan: &KeyScan,
            _ctx: &Ctx,
        ) -> AppResult<KeyPage> {
            self.scans.lock().expect("lock").push(scan.clone());
            let key = RedisKey::new("user:1", KeyKind::String);
            Ok(KeyPage::new(7, vec![key], 3))
        }

        async fn key(
            &self,
            _profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            _key: &str,
            _ctx: &Ctx,
        ) -> AppResult<KeyValueEntry> {
            Err(DomainError::new("test.unused", "no se usa"))
        }
    }

    fn handler(reader: Arc<FakeReader>) -> ScanRedisKeysHandler {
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
        ScanRedisKeysHandler::new(repository, Arc::new(FakeSecrets::default()), reader)
    }

    #[test]
    fn f_10_1_scan_normalizes_the_request_and_maps_the_page() {
        let reader = Arc::new(FakeReader::default());
        let handler = handler(Arc::clone(&reader));

        let dto = pollster::block_on(handler.handle(
            redis_dto::RedisScan {
                connection: "conn-1".to_owned(),
                cursor: 4,
                pattern: Some("  user:*  ".to_owned()),
                count: 0,
            },
            &Ctx::new(),
        ))
        .expect("página");

        assert_eq!(dto.cursor, 7);
        assert_eq!(dto.scanned, 3);
        assert_eq!(dto.keys[0].key, "user:1");
        assert_eq!(dto.keys[0].kind, "string");

        let scans = reader.scans.lock().expect("lock").clone();
        assert_eq!(scans.len(), 1);
        assert_eq!(scans[0].cursor(), 4);
        assert_eq!(scans[0].pattern(), Some("user:*"));
        assert_eq!(scans[0].count(), KeyScan::DEFAULT_COUNT);
    }

    #[test]
    fn f_10_1_scan_reports_a_missing_connection_with_a_stable_code() {
        let handler = handler(Arc::new(FakeReader::default()));

        let error = pollster::block_on(handler.handle(
            redis_dto::RedisScan {
                connection: "conn-404".to_owned(),
                cursor: 0,
                pattern: None,
                count: 100,
            },
            &Ctx::new(),
        ))
        .expect_err("no existe");

        assert_eq!(error.code(), "redis.connection-not-found");
    }
}
