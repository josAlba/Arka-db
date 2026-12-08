// SPDX-License-Identifier: GPL-3.0-or-later

//! Desbloqueo explícito de una conexión de producción para la sesión actual (F-01.3, F-07.1).

use std::sync::Arc;

use arka_db_contract::connection::UnlockConnection;

use crate::connections::application::{ConnectionReader, SessionUnlocks};
use crate::connections::domain::ConnectionId;
use crate::shared::{AppResult, Ctx, DomainError, Handler};

pub struct UnlockConnectionHandler {
    repository: Arc<dyn ConnectionReader>,
    session: Arc<dyn SessionUnlocks>,
}

impl UnlockConnectionHandler {
    pub fn new(repository: Arc<dyn ConnectionReader>, session: Arc<dyn SessionUnlocks>) -> Self {
        Self {
            repository,
            session,
        }
    }
}

#[async_trait::async_trait]
impl Handler<UnlockConnection> for UnlockConnectionHandler {
    async fn handle(&self, message: UnlockConnection, _ctx: &Ctx) -> AppResult<()> {
        let id = ConnectionId::new(message.connection)?;
        let profile = self.repository.find(&id)?.ok_or_else(|| {
            DomainError::new("connections.not-found", "La conexión no existe")
                .with_detail("connection", id.as_str())
        })?;

        // Una conexión que no está bloqueada no necesita desbloqueo.
        if !profile.read_only().is_locked() {
            return Ok(());
        }

        if message.confirmation != profile.name().as_str() {
            return Err(DomainError::new(
                "connections.unlock-confirmation",
                "La confirmación debe coincidir exactamente con el nombre de la conexión",
            )
            .with_detail("connection", id.as_str()));
        }

        self.session.unlock(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::connections::application::fakes::{FakeRepository, FakeSessionUnlocks};
    use crate::connections::application::ConnectionWriter;
    use crate::connections::domain::{ConnectionName, ConnectionProfile, Environment, SqlitePath};

    fn sqlite_profile(environment: Environment) -> ConnectionProfile {
        ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            SqlitePath::new("/tmp/shop.db").expect("ruta"),
            environment,
        )
        .expect("perfil")
    }

    #[test]
    fn f_01_3_unlock_requires_the_exact_connection_name() {
        let repository = Arc::new(FakeRepository::default());
        let session = Arc::new(FakeSessionUnlocks::default());
        let profile = sqlite_profile(Environment::Prod);
        repository.save(&profile).expect("semilla");
        let handler = UnlockConnectionHandler::new(repository, session.clone());

        let error = pollster::block_on(handler.handle(
            UnlockConnection {
                connection: "conn-1".to_owned(),
                confirmation: "tienda".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect_err("confirmación incorrecta");

        assert_eq!(error.code(), "connections.unlock-confirmation");
        assert!(!session.is_unlocked(profile.id()));

        pollster::block_on(handler.handle(
            UnlockConnection {
                connection: "conn-1".to_owned(),
                confirmation: "Tienda".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect("desbloqueo");
        assert!(session.is_unlocked(profile.id()));
    }

    #[test]
    fn f_01_3_unlock_is_a_no_op_for_writable_connections() {
        let repository = Arc::new(FakeRepository::default());
        let session = Arc::new(FakeSessionUnlocks::default());
        let profile = sqlite_profile(Environment::Dev);
        repository.save(&profile).expect("semilla");
        let handler = UnlockConnectionHandler::new(repository, session.clone());

        pollster::block_on(handler.handle(
            UnlockConnection {
                connection: "conn-1".to_owned(),
                confirmation: "otra cosa".to_owned(),
            },
            &Ctx::new(),
        ))
        .expect("no-op");
        assert!(!session.is_unlocked(profile.id()));
    }
}
