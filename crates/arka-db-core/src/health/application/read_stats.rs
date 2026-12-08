// SPDX-License-Identifier: GPL-3.0-or-later

//! Leer consultas recientes, lentas, frecuentes o con más filas (F-15.2).

use std::sync::Arc;

use arka_db_contract::health::{QueryStatOrderDto, QueryStatPageDto, ReadQueryStats};

use crate::connections::application::{ConnectionReader, SecretReader};
use crate::connections::domain::ConnectionId;
use crate::health::application::{page_to_dto, QueryStatsReader};
use crate::health::domain::{QueryStatOrder, QueryStatsFilter};
use crate::shared::{AppResult, Ctx, DomainError, Handler};

pub struct ReadQueryStatsHandler {
    repository: Arc<dyn ConnectionReader>,
    secrets: Arc<dyn SecretReader>,
    reader: Arc<dyn QueryStatsReader>,
}

impl ReadQueryStatsHandler {
    pub fn new(
        repository: Arc<dyn ConnectionReader>,
        secrets: Arc<dyn SecretReader>,
        reader: Arc<dyn QueryStatsReader>,
    ) -> Self {
        Self {
            repository,
            secrets,
            reader,
        }
    }
}

#[async_trait::async_trait]
impl Handler<ReadQueryStats> for ReadQueryStatsHandler {
    async fn handle(&self, message: ReadQueryStats, ctx: &Ctx) -> AppResult<QueryStatPageDto> {
        let connection = ConnectionId::new(message.connection)?;
        let profile = self.repository.find(&connection)?.ok_or_else(|| {
            DomainError::new(
                "health.connection-not-found",
                "La conexión no existe en el espacio de trabajo",
            )
            .with_detail("connection", connection.as_str())
        })?;

        let filter = QueryStatsFilter::new(
            message.window_minutes,
            order_from_dto(message.order),
            message.limit,
            message.offset,
        );
        let secrets = self.secrets.resolve(&profile)?;
        let page = self.reader.page(&profile, &secrets, &filter, ctx).await?;
        Ok(page_to_dto(&page))
    }
}

fn order_from_dto(order: QueryStatOrderDto) -> QueryStatOrder {
    match order {
        QueryStatOrderDto::Recent => QueryStatOrder::Recent,
        QueryStatOrderDto::Slowest => QueryStatOrder::Slowest,
        QueryStatOrderDto::Frequent => QueryStatOrder::Frequent,
        QueryStatOrderDto::Rows => QueryStatOrder::Rows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Mutex;

    use arka_db_contract::health::{QueryStatDto, QueryStatSourceDto};
    use arka_db_contract::Message;

    use crate::connections::application::fakes::{FakeRepository, FakeSecrets};
    use crate::connections::application::ConnectionWriter;
    use crate::connections::domain::{
        ConnectionName, ConnectionProfile, ConnectionSecrets, Environment, SqlitePath,
    };
    use crate::health::domain::{QueryStat, QueryStatPage, QueryStatSource};
    use crate::shared::Timestamp;

    struct FixedStats {
        page: QueryStatPage,
        filters: Mutex<Vec<QueryStatsFilter>>,
    }

    #[async_trait::async_trait]
    impl QueryStatsReader for FixedStats {
        async fn page(
            &self,
            _profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            filter: &QueryStatsFilter,
            _ctx: &Ctx,
        ) -> AppResult<QueryStatPage> {
            self.filters.lock().expect("lock").push(*filter);
            Ok(self.page.clone())
        }
    }

    struct UnavailableStats;

    #[async_trait::async_trait]
    impl QueryStatsReader for UnavailableStats {
        async fn page(
            &self,
            _profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            _filter: &QueryStatsFilter,
            _ctx: &Ctx,
        ) -> AppResult<QueryStatPage> {
            Err(
                DomainError::new("health.unavailable", "pg_stat_statements no está instalado")
                    .with_detail("reason", "unsupported"),
            )
        }
    }

    fn page() -> QueryStatPage {
        let stat = QueryStat::new(
            "query-1",
            "SELECT * FROM orders WHERE id = ?",
            3,
            30.0,
            Some(10.0),
            20.0,
            12,
            Some("arka".to_owned()),
            Some("shop".to_owned()),
            Some(Timestamp::from_unix_millis(1_000)),
            Some(Timestamp::from_unix_millis(2_000)),
            QueryStatSource::Statements,
        )
        .expect("consulta");
        QueryStatPage::new(vec![stat], 1)
    }

    fn handler(reader: Arc<dyn QueryStatsReader>) -> ReadQueryStatsHandler {
        let repository = Arc::new(FakeRepository::default());
        let profile = ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            SqlitePath::new("/tmp/shop.db").expect("ruta"),
            Environment::Dev,
        )
        .expect("perfil");
        repository.save(&profile).expect("guardar perfil");
        ReadQueryStatsHandler::new(repository, Arc::new(FakeSecrets::default()), reader)
    }

    fn message(order: QueryStatOrderDto) -> ReadQueryStats {
        ReadQueryStats {
            connection: "conn-1".to_owned(),
            window_minutes: 15,
            order,
            limit: 50,
            offset: 10,
        }
    }

    #[test]
    fn f_15_2_page_maps_queries_and_passes_the_normalized_filter() {
        let reader = Arc::new(FixedStats {
            page: page(),
            filters: Mutex::new(Vec::new()),
        });
        let handler = handler(reader.clone());

        let dto =
            pollster::block_on(handler.handle(message(QueryStatOrderDto::Slowest), &Ctx::new()))
                .expect("página válida");

        assert_eq!(dto.total, 1);
        assert_eq!(dto.items.len(), 1);
        let stat: &QueryStatDto = &dto.items[0];
        assert_eq!(stat.fingerprint, "query-1");
        assert_eq!(stat.sql_redacted, "SELECT * FROM orders WHERE id = ?");
        assert_eq!(stat.calls, 3);
        assert!((stat.mean_ms - 10.0).abs() < f64::EPSILON);
        assert_eq!(stat.first_seen, Some(1_000));
        assert_eq!(stat.last_seen, Some(2_000));
        assert_eq!(stat.source, QueryStatSourceDto::Statements);

        let filters = reader.filters.lock().expect("lock");
        assert_eq!(filters.len(), 1);
        assert_eq!(filters[0].window_minutes(), 15);
        assert_eq!(filters[0].order(), QueryStatOrder::Slowest);
        assert_eq!(filters[0].limit(), 50);
        assert_eq!(filters[0].offset(), 10);
    }

    #[test]
    fn f_15_2_a_missing_connection_fails_before_reading_the_engine() {
        let handler = handler(Arc::new(FixedStats {
            page: page(),
            filters: Mutex::new(Vec::new()),
        }));

        let error = pollster::block_on(handler.handle(
            ReadQueryStats {
                connection: "conn-404".to_owned(),
                window_minutes: 0,
                order: QueryStatOrderDto::Recent,
                limit: 10,
                offset: 0,
            },
            &Ctx::new(),
        ))
        .expect_err("la conexión no existe");

        assert_eq!(error.code(), "health.connection-not-found");
    }

    #[test]
    fn f_15_2_unavailable_keeps_the_reason_and_does_not_invent_zeros() {
        let handler = handler(Arc::new(UnavailableStats));

        let error =
            pollster::block_on(handler.handle(message(QueryStatOrderDto::Recent), &Ctx::new()))
                .expect_err("sin permiso o sin extensión");

        assert_eq!(error.code(), "health.unavailable");
        assert_eq!(
            error.details().get("reason").map(String::as_str),
            Some("unsupported")
        );
    }

    #[test]
    fn f_15_2_query_stats_is_a_query_message() {
        assert_eq!(ReadQueryStats::KIND, arka_db_contract::MessageKind::Query);
        assert_eq!(ReadQueryStats::TYPE, "health.queries");
    }
}
