// SPDX-License-Identifier: GPL-3.0-or-later

//! Leer una página de datos (F-08.1).

use std::sync::Arc;

use arka_db_contract::data as data_dto;

use crate::connections::application::{ConnectionReader, SecretReader};
use crate::connections::domain::ConnectionId;
use crate::data::application::{page_to_dto, DataReader};
use crate::data::domain::PageRequest;
use crate::shared::{AppResult, Ctx, DomainError, Handler};

pub struct ReadDataPageHandler {
    repository: Arc<dyn ConnectionReader>,
    secrets: Arc<dyn SecretReader>,
    reader: Arc<dyn DataReader>,
}

impl ReadDataPageHandler {
    pub fn new(
        repository: Arc<dyn ConnectionReader>,
        secrets: Arc<dyn SecretReader>,
        reader: Arc<dyn DataReader>,
    ) -> Self {
        Self {
            repository,
            secrets,
            reader,
        }
    }
}

#[async_trait::async_trait]
impl Handler<data_dto::DataPageQuery> for ReadDataPageHandler {
    async fn handle(
        &self,
        message: data_dto::DataPageQuery,
        ctx: &Ctx,
    ) -> AppResult<data_dto::DataPageDto> {
        let connection = ConnectionId::new(message.connection)?;
        let profile = self.repository.find(&connection)?.ok_or_else(|| {
            DomainError::new("data.connection-not-found", "La conexión no existe")
                .with_detail("connection", connection.as_str())
        })?;

        let request = PageRequest::new(
            message.database,
            message.schema,
            message.table,
            message.limit,
            message.offset,
            message.order_by,
            message.descending,
        )?;

        let secrets = self.secrets.resolve(&profile)?;
        let page = self.reader.page(&profile, &secrets, &request, ctx).await?;
        Ok(page_to_dto(&page))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Mutex;

    use crate::connections::application::fakes::{FakeRepository, FakeSecrets};
    use crate::connections::application::ConnectionWriter;
    use crate::connections::domain::{
        ConnectionName, ConnectionProfile, ConnectionSecrets, Environment, SqlitePath,
    };
    use crate::data::domain::{DataPage, PageRequest as DomainPageRequest};
    use crate::query::CellValue;

    #[derive(Default)]
    struct FakeReader {
        requests: Mutex<Vec<DomainPageRequest>>,
    }

    #[async_trait::async_trait]
    impl DataReader for FakeReader {
        async fn page(
            &self,
            _profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            request: &DomainPageRequest,
            _ctx: &Ctx,
        ) -> AppResult<DataPage> {
            self.requests.lock().expect("lock").push(request.clone());
            let column = crate::query::ColumnMeta::new("id", "INTEGER", false).expect("columna");
            DataPage::new(
                vec![column],
                vec![vec![CellValue::Int(1)], vec![CellValue::Null]],
                Some(2),
                None,
            )
        }
    }

    fn handler(reader: Arc<FakeReader>) -> ReadDataPageHandler {
        let repository = Arc::new(FakeRepository::default());
        let profile = ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            SqlitePath::new("/tmp/shop.db").expect("ruta"),
            Environment::Dev,
        )
        .expect("perfil");
        repository.save(&profile).expect("guardar");
        ReadDataPageHandler::new(repository, Arc::new(FakeSecrets::default()), reader)
    }

    #[test]
    fn f_08_1_read_page_maps_the_page_and_keeps_the_request() {
        let reader = Arc::new(FakeReader::default());
        let handler = handler(Arc::clone(&reader));

        let dto = pollster::block_on(handler.handle(
            data_dto::DataPageQuery {
                connection: "conn-1".to_owned(),
                database: "shop".to_owned(),
                schema: "public".to_owned(),
                table: "customers".to_owned(),
                limit: 50,
                offset: 100,
                order_by: Some("name".to_owned()),
                descending: true,
            },
            &Ctx::new(),
        ))
        .expect("página");

        assert_eq!(dto.columns[0].name, "id");
        assert_eq!(dto.rows.len(), 2);
        assert_eq!(dto.total, Some(2));

        let requests = reader.requests.lock().expect("lock").clone();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].table(), "customers");
        assert_eq!(requests[0].limit(), 50);
        assert_eq!(requests[0].offset(), 100);
        assert_eq!(requests[0].order_by(), Some("name"));
        assert!(requests[0].descending());
    }

    #[test]
    fn f_08_1_read_page_reports_a_missing_connection() {
        let handler = handler(Arc::new(FakeReader::default()));

        let error = pollster::block_on(handler.handle(
            data_dto::DataPageQuery {
                connection: "conn-404".to_owned(),
                database: String::new(),
                schema: String::new(),
                table: "customers".to_owned(),
                limit: 100,
                offset: 0,
                order_by: None,
                descending: false,
            },
            &Ctx::new(),
        ))
        .expect_err("no existe");

        assert_eq!(error.code(), "data.connection-not-found");
    }

    #[test]
    fn f_08_1_read_page_validates_the_limit_before_calling_the_reader() {
        let reader = Arc::new(FakeReader::default());
        let handler = handler(Arc::clone(&reader));

        let error = pollster::block_on(handler.handle(
            data_dto::DataPageQuery {
                connection: "conn-1".to_owned(),
                database: String::new(),
                schema: String::new(),
                table: "customers".to_owned(),
                limit: 0,
                offset: 0,
                order_by: None,
                descending: false,
            },
            &Ctx::new(),
        ))
        .expect_err("límite inválido");

        assert_eq!(error.code(), "data.invalid-limit");
        assert!(reader.requests.lock().expect("lock").is_empty());
    }
}
