// SPDX-License-Identifier: GPL-3.0-or-later

//! Ejecutar un comando de consola respetando solo lectura y confirmación (F-10.3).

use std::sync::Arc;

use arka_db_contract::redis as redis_dto;

use crate::connections::application::{ConnectionReader, SecretReader, SessionUnlocks};
use crate::connections::domain::ConnectionId;
use crate::history::application::{AuditEvent, AuditTrail};
use crate::history::domain::{AuditOutcome, AuditRisk};
use crate::keyvalue::application::{reply_to_dto, RedisCommandExecutor};
use crate::keyvalue::domain::RedisCommand;
use crate::shared::{AppResult, Ctx, DomainError, Handler};

pub struct RunRedisCommandHandler {
    repository: Arc<dyn ConnectionReader>,
    secrets: Arc<dyn SecretReader>,
    executor: Arc<dyn RedisCommandExecutor>,
    /// Desbloqueo de escritura por sesión (F-01.3, #61). Sin él, producción sigue bloqueada.
    session: Option<Arc<dyn SessionUnlocks>>,
    /// Auditoría de los comandos que escriben (F-11.3, #68).
    audit: Option<AuditTrail>,
}

impl RunRedisCommandHandler {
    pub fn new(
        repository: Arc<dyn ConnectionReader>,
        secrets: Arc<dyn SecretReader>,
        executor: Arc<dyn RedisCommandExecutor>,
    ) -> Self {
        Self {
            repository,
            secrets,
            executor,
            session: None,
            audit: None,
        }
    }

    /// Registra cada comando de escritura en la auditoría local.
    pub fn with_audit(mut self, audit: AuditTrail) -> Self {
        self.audit = Some(audit);
        self
    }

    /// Habilita el desbloqueo explícito de la sesión actual para escribir en producción.
    pub fn with_session_unlocks(mut self, session: Arc<dyn SessionUnlocks>) -> Self {
        self.session = Some(session);
        self
    }
}

#[async_trait::async_trait]
impl Handler<redis_dto::RunRedisCommand> for RunRedisCommandHandler {
    async fn handle(
        &self,
        message: redis_dto::RunRedisCommand,
        ctx: &Ctx,
    ) -> AppResult<redis_dto::RedisReplyDto> {
        let command = RedisCommand::parse(&message.command)?;
        let connection = ConnectionId::new(message.connection)?;
        let mut profile = self.repository.find(&connection)?.ok_or_else(|| {
            DomainError::new("redis.connection-not-found", "La conexión no existe")
                .with_detail("connection", connection.as_str())
        })?;

        if command.is_forbidden() {
            return Err(DomainError::new(
                "redis.command-not-allowed",
                "Este comando no se permite en la consola: scripting, bloqueantes o modos de conexión",
            )
            .with_detail("command", command.name()));
        }

        if profile.read_only().is_locked() && command.is_write() {
            match &self.session {
                Some(session) if session.is_unlocked(profile.id()) => {
                    profile = profile.with_session_unlock();
                }
                _ => {
                    return Err(DomainError::new(
                        "redis.read-only",
                        "La conexión está en solo lectura: desbloquea la sesión para ejecutar escrituras",
                    )
                    .with_detail("connection", profile.id().as_str()));
                }
            }
        }

        if command.is_destructive() {
            if !message.confirm_destructive {
                return Err(DomainError::new(
                    "redis.confirmation-required",
                    "El comando es destructivo: revisa su impacto y confirma antes de ejecutarlo",
                )
                .with_detail("command", command.name()));
            }
            if profile.environment().is_production()
                && message.confirm_typed.as_deref() != Some(profile.name().as_str())
            {
                return Err(DomainError::new(
                    "redis.confirmation-required",
                    "En producción escribe el nombre exacto de la conexión para confirmar",
                )
                .with_detail("command", command.name())
                .with_detail("expected", profile.name().as_str()));
            }
        }

        let secrets = self.secrets.resolve(&profile)?;
        let audit = self
            .audit
            .as_ref()
            .filter(|_| command.is_write())
            .map(|audit| (audit, audit.now()));
        let text = self
            .executor
            .run(
                &profile,
                &secrets,
                &command,
                message.confirm_destructive,
                ctx,
            )
            .await;
        if let Some((audit, started)) = audit {
            audit.record(
                started,
                AuditEvent {
                    connection: profile.id().as_str().to_owned(),
                    action: "redis.command",
                    // Claves y valores pueden ser datos personales o secretos: solo el nombre.
                    sql_redacted: Some(redacted_command(&command)),
                    risk: if command.is_destructive() {
                        AuditRisk::Destructive
                    } else {
                        AuditRisk::Write
                    },
                    rows: None,
                    outcome: match &text {
                        Ok(_) => AuditOutcome::Success,
                        Err(_) if ctx.is_cancelled() => AuditOutcome::Cancelled,
                        Err(_) => AuditOutcome::Error,
                    },
                    origin: "redis",
                },
            );
        }
        Ok(reply_to_dto(text?))
    }
}

/// `SET (2 argumentos)`: el verbo sin claves ni valores.
fn redacted_command(command: &RedisCommand) -> String {
    match command.args().len() {
        0 => command.name().to_owned(),
        1 => format!("{} (1 argumento)", command.name()),
        count => format!("{} ({count} argumentos)", command.name()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Mutex;

    use crate::connections::application::fakes::{FakeRepository, FakeSecrets, FakeSessionUnlocks};
    use crate::connections::application::{ConnectionWriter, SessionUnlocks};
    use crate::connections::domain::{
        ConnectionName, ConnectionProfile, ConnectionSecrets, Environment, ReadOnlyPolicy,
        ServerTarget,
    };
    use crate::history::domain::{AuditOutcome, AuditRisk};

    #[derive(Default)]
    struct FakeExecutor {
        commands: Mutex<Vec<String>>,
        confirmations: Mutex<Vec<bool>>,
        unlocked: Mutex<Vec<bool>>,
    }

    impl FakeExecutor {
        fn commands(&self) -> Vec<String> {
            self.commands.lock().expect("lock").clone()
        }
    }

    #[async_trait::async_trait]
    impl RedisCommandExecutor for FakeExecutor {
        async fn run(
            &self,
            profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            command: &RedisCommand,
            confirm_destructive: bool,
            _ctx: &Ctx,
        ) -> AppResult<String> {
            self.commands
                .lock()
                .expect("lock")
                .push(command.name().to_owned());
            self.confirmations
                .lock()
                .expect("lock")
                .push(confirm_destructive);
            self.unlocked
                .lock()
                .expect("lock")
                .push(!profile.read_only().is_locked());
            Ok("PONG".to_owned())
        }
    }

    fn handler(executor: Arc<FakeExecutor>, environment: Environment) -> RunRedisCommandHandler {
        let repository = Arc::new(FakeRepository::default());
        let target = ServerTarget::new("127.0.0.1", 6379, None, None).expect("destino");
        let profile = ConnectionProfile::redis(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Cache").expect("nombre"),
            target,
            environment,
        )
        .expect("perfil")
        .with_read_only(if environment.is_production() {
            ReadOnlyPolicy::Locked
        } else {
            ReadOnlyPolicy::Writable
        });
        repository.save(&profile).expect("guardar");
        RunRedisCommandHandler::new(repository, Arc::new(FakeSecrets::default()), executor)
    }

    fn message(command: &str) -> redis_dto::RunRedisCommand {
        redis_dto::RunRedisCommand {
            connection: "conn-1".to_owned(),
            command: command.to_owned(),
            confirm_destructive: false,
            confirm_typed: None,
        }
    }

    fn unlocked_session() -> Arc<FakeSessionUnlocks> {
        let session = Arc::new(FakeSessionUnlocks::default());
        session
            .unlock(&ConnectionId::new("conn-1").expect("id"))
            .expect("desbloqueo");
        session
    }

    #[test]
    fn f_10_3_issue_61_unlocked_session_allows_writes_in_production() {
        let executor = Arc::new(FakeExecutor::default());
        let handler = handler(Arc::clone(&executor), Environment::Prod)
            .with_session_unlocks(unlocked_session());

        pollster::block_on(handler.handle(message("SET k v"), &Ctx::new()))
            .expect("sesión desbloqueada");

        assert_eq!(executor.commands(), vec!["SET".to_owned()]);
        assert_eq!(executor.unlocked.lock().expect("lock").clone(), vec![true]);
    }

    #[test]
    fn f_10_3_issue_61_production_destructive_commands_require_the_exact_connection_name() {
        let executor = Arc::new(FakeExecutor::default());
        let handler = handler(Arc::clone(&executor), Environment::Prod)
            .with_session_unlocks(unlocked_session());

        let mut flush = message("FLUSHALL");
        flush.confirm_destructive = true;
        let error = pollster::block_on(handler.handle(flush.clone(), &Ctx::new()))
            .expect_err("falta el nombre");
        assert_eq!(error.code(), "redis.confirmation-required");

        flush.confirm_typed = Some("cache".to_owned());
        let error = pollster::block_on(handler.handle(flush.clone(), &Ctx::new()))
            .expect_err("nombre inexacto");
        assert_eq!(error.code(), "redis.confirmation-required");
        assert!(executor.commands().is_empty());

        flush.confirm_typed = Some("Cache".to_owned());
        pollster::block_on(handler.handle(flush, &Ctx::new())).expect("nombre exacto");
        assert_eq!(executor.commands(), vec!["FLUSHALL".to_owned()]);
    }

    #[test]
    fn f_10_3_read_commands_run_and_return_the_formatted_reply() {
        let executor = Arc::new(FakeExecutor::default());
        let handler = handler(Arc::clone(&executor), Environment::Dev);

        let reply = pollster::block_on(handler.handle(message("ping"), &Ctx::new())).expect("PING");

        assert_eq!(reply.text, "PONG");
        assert_eq!(executor.commands(), vec!["PING".to_owned()]);
    }

    #[test]
    fn f_10_3_locked_profiles_block_writes_before_reaching_the_driver() {
        let executor = Arc::new(FakeExecutor::default());
        let handler = handler(Arc::clone(&executor), Environment::Prod);

        let error = pollster::block_on(handler.handle(message("SET k v"), &Ctx::new()))
            .expect_err("producción bloqueada");

        assert_eq!(error.code(), "redis.read-only");
        assert!(executor.commands().is_empty());
    }

    #[test]
    fn f_10_3_issue_60_locked_profiles_block_hidden_writes_like_sort_store() {
        let executor = Arc::new(FakeExecutor::default());
        let handler = handler(Arc::clone(&executor), Environment::Prod);

        for command in [
            "SORT lista STORE destino",
            "LMPOP 1 l LEFT",
            "ACL SETUSER mallory on",
        ] {
            let error = pollster::block_on(handler.handle(message(command), &Ctx::new()))
                .expect_err("escritura oculta");
            assert_eq!(error.code(), "redis.read-only", "{command}");
        }
        assert!(executor.commands().is_empty());
    }

    #[test]
    fn f_11_3_issue_68_redis_writes_are_audited_without_arguments() {
        let (trail, store) = crate::history::application::audit_test_support::trail();
        let executor = Arc::new(FakeExecutor::default());
        let handler = handler(Arc::clone(&executor), Environment::Dev).with_audit(trail);

        pollster::block_on(handler.handle(message("GET k"), &Ctx::new())).expect("GET");
        assert!(
            store.audit.lock().expect("lock").is_empty(),
            "las lecturas no se auditan"
        );

        pollster::block_on(handler.handle(message("SET user:1 secreto"), &Ctx::new()))
            .expect("SET");
        let mut flush = message("FLUSHALL");
        flush.confirm_destructive = true;
        pollster::block_on(handler.handle(flush, &Ctx::new())).expect("FLUSHALL");

        let entries = store.audit.lock().expect("lock").clone();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].action(), "redis.command");
        assert_eq!(entries[0].risk(), AuditRisk::Write);
        assert_eq!(entries[0].outcome(), AuditOutcome::Success);
        let text = entries[0].sql_redacted().expect("texto");
        assert!(text.starts_with("SET"), "{text}");
        assert!(
            !text.contains("secreto") && !text.contains("user:1"),
            "ni claves ni valores en la auditoría: {text}"
        );
        assert_eq!(entries[1].risk(), AuditRisk::Destructive);
    }

    #[test]
    fn f_10_3_locked_profiles_still_allow_reads() {
        let executor = Arc::new(FakeExecutor::default());
        let handler = handler(Arc::clone(&executor), Environment::Prod);

        pollster::block_on(handler.handle(message("GET k"), &Ctx::new())).expect("GET permitido");

        assert_eq!(executor.commands(), vec!["GET".to_owned()]);
    }

    #[test]
    fn f_10_3_destructive_commands_require_explicit_confirmation() {
        let executor = Arc::new(FakeExecutor::default());
        let handler = handler(Arc::clone(&executor), Environment::Dev);

        let error = pollster::block_on(handler.handle(message("FLUSHALL"), &Ctx::new()))
            .expect_err("falta confirmación");

        assert_eq!(error.code(), "redis.confirmation-required");
        assert!(executor.commands().is_empty());
    }

    #[test]
    fn f_10_3_confirmed_destructive_commands_reach_the_executor_with_the_flag() {
        let executor = Arc::new(FakeExecutor::default());
        let handler = handler(Arc::clone(&executor), Environment::Dev);
        let mut message = message("FLUSHALL");
        message.confirm_destructive = true;

        pollster::block_on(handler.handle(message, &Ctx::new())).expect("confirmado");

        assert_eq!(executor.commands(), vec!["FLUSHALL".to_owned()]);
        assert_eq!(
            executor.confirmations.lock().expect("lock").clone(),
            vec![true]
        );
    }

    #[test]
    fn f_10_3_scripting_and_blocking_commands_are_rejected() {
        let executor = Arc::new(FakeExecutor::default());
        let handler = handler(Arc::clone(&executor), Environment::Dev);

        let error = pollster::block_on(handler.handle(message("EVAL 'return 1' 0"), &Ctx::new()))
            .expect_err("script prohibido");

        assert_eq!(error.code(), "redis.command-not-allowed");
        assert!(executor.commands().is_empty());
    }

    #[test]
    fn f_10_3_parser_errors_are_reported_before_resolving_the_connection() {
        let executor = Arc::new(FakeExecutor::default());
        let handler = handler(Arc::clone(&executor), Environment::Dev);

        let error = pollster::block_on(handler.handle(message(r#"SET "x"#), &Ctx::new()))
            .expect_err("comilla sin cerrar");

        assert_eq!(error.code(), "redis.invalid-command");
        assert!(executor.commands().is_empty());
    }
}
