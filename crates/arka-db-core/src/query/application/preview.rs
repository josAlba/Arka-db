// SPDX-License-Identifier: GPL-3.0-or-later

//! Vista previa de un script y emisión del token de confirmación (F-07.8).
//!
//! Es una query CQRS: no muta el perfil ni la base de datos. El único estado que toca es la
//! memoria del firmante, que emite un token efímero ligado a la conexión y al SQL exacto.

use std::sync::Arc;

use arka_db_contract::query::{PreviewQuery, QueryPreviewDto};

use crate::connections::domain::ConnectionId;
use crate::query::application::{preview_to_dto, syntax_for, ConfirmationSigner, ConnectionReader};
use crate::query::domain::SqlScript;
use crate::shared::{AppResult, Clock, Ctx, DomainError, Handler};

/// Validez del token de confirmación: cinco minutos.
pub const CONFIRMATION_TTL_MS: u64 = 5 * 60 * 1_000;

pub struct PreviewQueryHandler {
    repository: Arc<dyn ConnectionReader>,
    signer: Arc<dyn ConfirmationSigner>,
    // El reloj se inyecta por simetría con el resto de handlers; la caducidad la aplica el
    // firmante, que también recibe su reloj. Se conserva para futuras marcas de tiempo del DTO.
    _clock: Arc<dyn Clock>,
}

impl PreviewQueryHandler {
    pub fn new(
        repository: Arc<dyn ConnectionReader>,
        signer: Arc<dyn ConfirmationSigner>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            repository,
            signer,
            _clock: clock,
        }
    }

    fn run(&self, message: PreviewQuery) -> AppResult<QueryPreviewDto> {
        let connection = ConnectionId::new(message.connection)?;
        let profile = self.repository.find(&connection)?.ok_or_else(|| {
            DomainError::new("connections.not-found", "La conexión no existe")
                .with_detail("connection", connection.as_str())
        })?;
        let script = SqlScript::parse_with(message.sql.clone(), syntax_for(profile.engine()))?;

        let destructive = script.is_destructive();
        let requires_typed_confirmation = destructive && profile.environment().is_production();
        let token = if destructive {
            Some(
                self.signer
                    .issue(connection.as_str(), &message.sql, CONFIRMATION_TTL_MS)?,
            )
        } else {
            None
        };
        let expires_in_ms = if token.is_some() {
            CONFIRMATION_TTL_MS
        } else {
            0
        };

        Ok(preview_to_dto(
            &script,
            destructive,
            requires_typed_confirmation,
            token,
            expires_in_ms,
        ))
    }
}

#[async_trait::async_trait]
impl Handler<PreviewQuery> for PreviewQueryHandler {
    async fn handle(&self, message: PreviewQuery, _ctx: &Ctx) -> AppResult<QueryPreviewDto> {
        self.run(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Mutex;

    use arka_db_contract::query::StatementKindDto;

    use crate::connections::domain::{ConnectionName, ConnectionProfile, Environment, SqlitePath};
    use crate::shared::Timestamp;

    struct FixedClock;

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_unix_millis(1_000)
        }
    }

    struct FakeConnections {
        profiles: Vec<ConnectionProfile>,
    }

    impl ConnectionReader for FakeConnections {
        fn find(&self, id: &ConnectionId) -> AppResult<Option<ConnectionProfile>> {
            Ok(self
                .profiles
                .iter()
                .find(|profile| profile.id() == id)
                .cloned())
        }
    }

    #[derive(Default)]
    struct FakeSigner {
        issued: Mutex<Vec<(String, String, u64)>>,
    }

    impl ConfirmationSigner for FakeSigner {
        fn issue(&self, connection: &str, sql: &str, expires_ms: u64) -> AppResult<String> {
            self.issued.lock().expect("lock").push((
                connection.to_owned(),
                sql.to_owned(),
                expires_ms,
            ));
            Ok("token-1".to_owned())
        }

        fn verify(&self, _token: &str, _connection: &str, _sql: &str) -> AppResult<bool> {
            Ok(true)
        }
    }

    fn profile(environment: Environment) -> ConnectionProfile {
        ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            SqlitePath::new("/tmp/shop.db").expect("ruta"),
            environment,
        )
        .expect("perfil")
    }

    fn handler(environment: Environment) -> (PreviewQueryHandler, Arc<FakeSigner>) {
        let signer = Arc::new(FakeSigner::default());
        let handler = PreviewQueryHandler::new(
            Arc::new(FakeConnections {
                profiles: vec![profile(environment)],
            }),
            signer.clone(),
            Arc::new(FixedClock),
        );
        (handler, signer)
    }

    fn message(sql: &str) -> PreviewQuery {
        PreviewQuery {
            connection: "conn-1".to_owned(),
            database: None,
            sql: sql.to_owned(),
        }
    }

    #[test]
    fn f_07_8_preview_reports_each_statement_range_and_risk() {
        let (handler, signer) = handler(Environment::Dev);
        let sql = "SELECT 1; DELETE FROM customers";
        let preview =
            pollster::block_on(handler.handle(message(sql), &Ctx::new())).expect("preview");

        assert_eq!(preview.statements.len(), 2);
        assert_eq!(preview.statements[0].kind, StatementKindDto::Select);
        assert!(!preview.statements[0].write);
        assert!(!preview.statements[0].destructive);
        assert_eq!(preview.statements[1].kind, StatementKindDto::Delete);
        assert!(preview.statements[1].write);
        assert!(preview.statements[1].destructive);
        assert_eq!(
            &sql[preview.statements[1].start..preview.statements[1].end],
            "DELETE FROM customers"
        );

        assert!(preview.destructive);
        assert!(preview.requires_confirmation);
        assert!(!preview.requires_typed_confirmation);
        assert_eq!(preview.token.as_deref(), Some("token-1"));
        assert_eq!(preview.expires_in_ms, CONFIRMATION_TTL_MS);

        let issued = signer.issued.lock().expect("lock").clone();
        assert_eq!(issued.len(), 1);
        assert_eq!(issued[0].0, "conn-1");
        assert_eq!(issued[0].1, sql, "el token se liga al SQL exacto");
        assert_eq!(issued[0].2, CONFIRMATION_TTL_MS);
    }

    #[test]
    fn f_07_8_preview_does_not_issue_a_token_for_reads() {
        let (handler, signer) = handler(Environment::Dev);
        let preview =
            pollster::block_on(handler.handle(message("SELECT 1; SELECT 2"), &Ctx::new()))
                .expect("preview");

        assert!(!preview.destructive);
        assert!(!preview.requires_confirmation);
        assert!(preview.token.is_none());
        assert_eq!(preview.expires_in_ms, 0);
        assert!(signer.issued.lock().expect("lock").is_empty());
    }

    #[test]
    fn f_07_8_production_requires_typed_confirmation() {
        let (handler, _signer) = handler(Environment::Prod);
        let preview =
            pollster::block_on(handler.handle(message("DROP TABLE customers"), &Ctx::new()))
                .expect("preview");

        assert!(preview.destructive);
        assert!(preview.requires_confirmation);
        assert!(preview.requires_typed_confirmation);
    }

    #[test]
    fn f_07_8_preview_rejects_empty_scripts_and_unknown_connections() {
        let (handler, _signer) = handler(Environment::Dev);
        let empty = pollster::block_on(handler.handle(message(" \n; -- nada"), &Ctx::new()))
            .expect_err("script vacío");
        assert_eq!(empty.code(), "query.empty");

        let unknown = pollster::block_on(handler.handle(
            PreviewQuery {
                connection: "conn-404".to_owned(),
                database: None,
                sql: "SELECT 1".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect_err("conexión inexistente");
        assert_eq!(unknown.code(), "connections.not-found");
    }
}
