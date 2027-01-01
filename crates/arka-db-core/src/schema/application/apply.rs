// SPDX-License-Identifier: GPL-3.0-or-later

//! `schema.apply_migration`: aplica un plan con guardias de seguridad (F-09.4).
//!
//! Reglas:
//! - el riesgo y la destructividad se recalculan en el dominio; el DTO no se confía;
//! - un plan destructivo exige token firmado ligado a la conexión y al script exacto;
//! - en producción exige sesión desbloqueada y el nombre tipado del esquema destino;
//! - los pasos manuales se rechazan antes de ejecutar nada;
//! - se ejecuta una sentencia por paso, en orden, parando en el primer error;
//! - solo se abre transacción en motores con DDL transaccional (PostgreSQL y SQLite).

use std::sync::Arc;

use arka_db_contract::schema::{ApplyMigration, MigrationOutcomeDto, SchemaTargetDto};
use arka_db_contract::ErrorDto;

use crate::connections::application::{ConnectionReader, SecretReader, SessionUnlocks};
use crate::connections::domain::{ConnectionId, ConnectionProfile, EngineKind, ServerTarget};
use crate::history::application::AuditWriter;
use crate::history::domain::{AuditEntry, AuditOutcome, AuditRisk};
use crate::query::application::{syntax_for, ConfirmationSigner, QueryExecutor};
use crate::query::domain::{
    QueryOptions, SessionScope, SqlScript, SqlStatement, SqlSyntax, StatementKind,
};
use crate::schema::application::plan_from_dto;
use crate::schema::domain::{MigrationPlan, SqlDialect};
use crate::shared::{redact_secrets, AppResult, Clock, Ctx, DomainError, Handler, IdGenerator};

pub struct ApplyMigrationHandler {
    connections: Arc<dyn ConnectionReader>,
    secrets: Arc<dyn SecretReader>,
    executor: Arc<dyn QueryExecutor>,
    signer: Arc<dyn ConfirmationSigner>,
    session: Arc<dyn SessionUnlocks>,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn IdGenerator>,
    audit: Arc<dyn AuditWriter>,
}

impl ApplyMigrationHandler {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        connections: Arc<dyn ConnectionReader>,
        secrets: Arc<dyn SecretReader>,
        executor: Arc<dyn QueryExecutor>,
        signer: Arc<dyn ConfirmationSigner>,
        session: Arc<dyn SessionUnlocks>,
        clock: Arc<dyn Clock>,
        ids: Arc<dyn IdGenerator>,
        audit: Arc<dyn AuditWriter>,
    ) -> Self {
        Self {
            connections,
            secrets,
            executor,
            signer,
            session,
            clock,
            ids,
            audit,
        }
    }

    async fn run(&self, message: ApplyMigration, ctx: &Ctx) -> AppResult<MigrationOutcomeDto> {
        let plan = plan_from_dto(&message.plan)?;
        let target = &message.plan.target;

        let connection = ConnectionId::new(target.connection.clone())?;
        let mut profile = self.connections.find(&connection)?.ok_or_else(|| {
            DomainError::new(
                "schema.connection-not-found",
                "La conexión no existe en el espacio de trabajo",
            )
            .with_detail("connection", connection.as_str())
        })?;

        if profile.read_only().is_locked() {
            if !self.session.is_unlocked(profile.id()) {
                return Err(DomainError::new(
                    "schema.read-only",
                    "La conexión está en solo lectura: desbloquea la sesión para aplicar la migración",
                )
                .with_detail("connection", profile.id().as_str()));
            }
            profile = profile.with_session_unlock();
        }
        let profile = target_profile(&profile, target)?;

        let PreparedPlan {
            steps: prepared,
            destructive,
        } = prepare_steps(&plan, syntax_for(profile.engine()))?;
        if prepared.is_empty() {
            return Ok(MigrationOutcomeDto {
                applied: true,
                failed_step: None,
                error: None,
            });
        }

        // El riesgo del DTO no decide la seguridad (#41): basta con que el plan o cualquiera de
        // sus sentencias revalidadas sea destructiva.
        if destructive {
            self.confirm(&message, &plan, target, &profile)?;
        }

        let secrets = self.secrets.resolve(&profile)?;
        let started = self.clock.now();
        let dialect = SqlDialect::from_engine(profile.engine())?;
        let transactional = dialect.supports_transactional_ddl();

        let mut failed: Option<(u32, DomainError)> = None;
        let mut cancelled = false;

        if ctx.is_cancelled() {
            let outcome = self.finish(
                &plan,
                destructive,
                &profile,
                started,
                Some(prepared[0].0),
                Some(cancelled_error()),
                true,
            );
            return Ok(outcome);
        }

        if transactional {
            if let Err(error) = self.execute_control(&profile, &secrets, "BEGIN").await {
                let outcome = self.finish(
                    &plan,
                    destructive,
                    &profile,
                    started,
                    None,
                    Some(error),
                    ctx.is_cancelled(),
                );
                return Ok(outcome);
            }
        }

        'steps: for (order, script) in &prepared {
            if ctx.is_cancelled() {
                failed = Some((*order, cancelled_error()));
                cancelled = true;
                break;
            }

            let statement = &script.statements()[0];
            match self
                .executor
                .execute(&profile, &secrets, statement, migration_options(), ctx)
                .await
            {
                Ok(outcome) if outcome.cancelled() => {
                    failed = Some((*order, cancelled_error()));
                    cancelled = true;
                    break 'steps;
                }
                Ok(_) => {}
                Err(error) => {
                    failed = Some((*order, error));
                    break 'steps;
                }
            }
        }

        if transactional {
            if failed.is_none() && !cancelled {
                if let Err(error) = self.execute_control(&profile, &secrets, "COMMIT").await {
                    failed = Some((0, error));
                    // Un COMMIT fallido puede dejar la transacción abierta o abortada (#66).
                    self.rollback(&profile, &secrets).await;
                }
            } else {
                self.rollback(&profile, &secrets).await;
            }
        }

        let (failed_step, error) = match failed {
            Some((0, error)) => (None, Some(error)),
            Some((order, error)) => (Some(order), Some(error)),
            None => (None, None),
        };

        let outcome = self.finish(
            &plan,
            destructive,
            &profile,
            started,
            failed_step,
            error,
            cancelled,
        );
        Ok(outcome)
    }

    fn confirm(
        &self,
        message: &ApplyMigration,
        plan: &MigrationPlan,
        target: &SchemaTargetDto,
        profile: &ConnectionProfile,
    ) -> AppResult<()> {
        let Some(confirmation) = &message.confirmation else {
            return Err(confirmation_required(plan, target, profile));
        };

        if !self
            .signer
            .verify(&confirmation.token, profile.id().as_str(), plan.script())?
        {
            return Err(confirmation_required(plan, target, profile));
        }

        if profile.environment().is_production() {
            let expected = expected_typed_name(target, profile);
            let typed = message
                .confirm_typed
                .as_deref()
                .or(confirmation.typed.as_deref())
                .unwrap_or_default();
            if typed != expected {
                return Err(DomainError::new(
                    "schema.confirmation-required",
                    "La migración destructiva en producción exige escribir el nombre exacto del esquema",
                )
                .with_detail("connection", profile.id().as_str())
                .with_detail("expected", expected)
                .with_detail("typed", typed));
            }
        }

        Ok(())
    }

    /// Ejecuta `BEGIN`/`COMMIT`/`ROLLBACK` con un `Ctx` propio, sin token de cancelación (#66):
    /// cancelar la migración no puede impedir cerrar la transacción y dejar la sesión limpia.
    async fn execute_control(
        &self,
        profile: &ConnectionProfile,
        secrets: &crate::connections::domain::ConnectionSecrets,
        sql: &str,
    ) -> AppResult<()> {
        let statement = SqlStatement::new(sql)?;
        let control = Ctx::new();
        let outcome = self
            .executor
            .execute(profile, secrets, &statement, migration_options(), &control)
            .await?;
        if outcome.cancelled() {
            return Err(cancelled_error());
        }
        Ok(())
    }

    /// Best-effort: si el rollback falla, el error original sigue siendo el relevante.
    async fn rollback(
        &self,
        profile: &ConnectionProfile,
        secrets: &crate::connections::domain::ConnectionSecrets,
    ) {
        let _ = self.execute_control(profile, secrets, "ROLLBACK").await;
    }

    #[allow(clippy::too_many_arguments)]
    fn finish(
        &self,
        plan: &MigrationPlan,
        destructive: bool,
        profile: &ConnectionProfile,
        started: crate::shared::Timestamp,
        failed_step: Option<u32>,
        error: Option<DomainError>,
        cancelled: bool,
    ) -> MigrationOutcomeDto {
        let applied = error.is_none();
        let outcome_kind = if cancelled
            || error
                .as_ref()
                .is_some_and(|error| error.code() == "schema.cancelled")
        {
            AuditOutcome::Cancelled
        } else if applied {
            AuditOutcome::Success
        } else {
            AuditOutcome::Error
        };

        self.audit(
            plan,
            destructive,
            profile,
            started,
            failed_step,
            error.as_ref(),
            outcome_kind,
        );

        MigrationOutcomeDto {
            applied,
            failed_step,
            error: error.as_ref().map(error_to_dto),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn audit(
        &self,
        plan: &MigrationPlan,
        destructive: bool,
        profile: &ConnectionProfile,
        started: crate::shared::Timestamp,
        _failed_step: Option<u32>,
        _error: Option<&DomainError>,
        outcome: AuditOutcome,
    ) {
        let duration = self
            .clock
            .now()
            .as_unix_millis()
            .saturating_sub(started.as_unix_millis());
        let duration = u64::try_from(duration.max(0)).unwrap_or(u64::MAX);
        let risk = if destructive {
            AuditRisk::Destructive
        } else {
            AuditRisk::Write
        };

        let entry = AuditEntry::new(
            self.ids.next_id(),
            Some(profile.id().as_str().to_owned()),
            "schema.apply_migration",
            Some(redact_secrets(plan.script())),
            risk,
            started,
            Some(duration),
            None,
            outcome,
            "schema",
        );

        if let Ok(entry) = entry {
            // La auditoría es best-effort: el resultado de la migración ya está decidido.
            let _ = self.audit.record(&entry);
        }
    }
}

#[async_trait::async_trait]
impl Handler<ApplyMigration> for ApplyMigrationHandler {
    async fn handle(&self, message: ApplyMigration, ctx: &Ctx) -> AppResult<MigrationOutcomeDto> {
        self.run(message, ctx).await
    }
}

/// Las migraciones usan su propia sesión del motor (ADR-0019): una consulta del editor no puede
/// colarse entre `BEGIN` y `COMMIT`, ni la migración cerrar una transacción abierta en el editor.
fn migration_options() -> QueryOptions {
    QueryOptions::default().with_session(SessionScope::Migration)
}

/// Pasos listos para ejecutar y destructividad **recalculada** a partir del SQL.
struct PreparedPlan {
    steps: Vec<(u32, SqlScript)>,
    destructive: bool,
}

/// Valida que cada paso sea **una** sentencia DDL y revalida su riesgo (#41): un paso con
/// `DROP`/`TRUNCATE`/`ALTER` es destructivo aunque el DTO diga `safe`.
fn prepare_steps(plan: &MigrationPlan, syntax: SqlSyntax) -> AppResult<PreparedPlan> {
    let mut prepared = Vec::with_capacity(plan.steps().len());
    let mut destructive = plan.destructive();
    for step in plan.steps() {
        let Some(sql) = step.up_sql() else {
            return Err(DomainError::new(
                "schema.manual-step",
                "El plan contiene un paso que el motor no puede automatizar",
            )
            .with_detail("step", step.order().to_string()));
        };

        let script = SqlScript::parse_with(sql, syntax)?;
        if script.statements().len() != 1 {
            return Err(DomainError::new(
                "schema.invalid-plan",
                "Cada paso debe contener exactamente una sentencia",
            )
            .with_detail("step", step.order().to_string()));
        }
        if script.statements()[0].kind() != StatementKind::Ddl {
            return Err(DomainError::new(
                "schema.invalid-plan",
                "Cada paso debe ser una sentencia DDL",
            )
            .with_detail("step", step.order().to_string()));
        }
        destructive |= script.is_destructive();
        prepared.push((step.order(), script));
    }
    Ok(PreparedPlan {
        steps: prepared,
        destructive,
    })
}

fn target_profile(
    profile: &ConnectionProfile,
    target: &SchemaTargetDto,
) -> AppResult<ConnectionProfile> {
    if profile.engine() == EngineKind::Sqlite || target.database.trim().is_empty() {
        return Ok(profile.clone());
    }
    let Some(server) = profile.location().server_target() else {
        return Ok(profile.clone());
    };
    let redirected = ServerTarget::new(
        server.host(),
        server.port(),
        Some(target.database.clone()),
        server.username().map(str::to_owned),
    )?;
    Ok(profile.clone().redirected(redirected))
}

fn expected_typed_name(target: &SchemaTargetDto, profile: &ConnectionProfile) -> String {
    if !target.schema.trim().is_empty() {
        target.schema.clone()
    } else if !target.database.trim().is_empty() {
        target.database.clone()
    } else {
        profile.name().as_str().to_owned()
    }
}

fn confirmation_required(
    plan: &MigrationPlan,
    target: &SchemaTargetDto,
    profile: &ConnectionProfile,
) -> DomainError {
    DomainError::new(
        "schema.confirmation-required",
        "La migración contiene cambios destructivos: revisa el SQL y confirma antes de aplicarla",
    )
    .with_detail("connection", profile.id().as_str())
    .with_detail("schema", expected_typed_name(target, profile))
    .with_detail("steps", plan.steps().len().to_string())
}

fn cancelled_error() -> DomainError {
    DomainError::new("schema.cancelled", "La migración se canceló")
}

fn error_to_dto(error: &DomainError) -> ErrorDto {
    ErrorDto {
        code: error.code().to_owned(),
        message: error.message().to_owned(),
        details: error.details().clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Mutex;

    use arka_db_contract::query::QueryConfirmationDto;
    use arka_db_contract::schema::{MigrationPlanDto, MigrationStepDto, RiskDto};

    use crate::connections::application::fakes::{FakeRepository, FakeSecrets, FakeSessionUnlocks};
    use crate::connections::application::ConnectionWriter;
    use crate::connections::domain::{
        ConnectionName, ConnectionSecrets, Environment, ServerTarget, SqlitePath,
    };
    use crate::query::domain::QueryOutcome;
    use crate::shared::{CancelToken, Timestamp};

    fn sqlite_profile(environment: Environment) -> ConnectionProfile {
        ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            SqlitePath::new("/tmp/shop.db").expect("ruta"),
            environment,
        )
        .expect("perfil")
    }

    fn postgres_profile(environment: Environment) -> ConnectionProfile {
        ConnectionProfile::postgres(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            ServerTarget::new(
                "db.local",
                5432,
                Some("old".to_owned()),
                Some("ana".to_owned()),
            )
            .expect("destino"),
            environment,
        )
        .expect("perfil")
    }

    fn mysql_profile(environment: Environment) -> ConnectionProfile {
        ConnectionProfile::mysql(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            ServerTarget::new(
                "db.local",
                3306,
                Some("shop".to_owned()),
                Some("ana".to_owned()),
            )
            .expect("destino"),
            environment,
        )
        .expect("perfil")
    }

    fn target(schema: &str) -> SchemaTargetDto {
        SchemaTargetDto {
            connection: "conn-1".to_owned(),
            database: "shop".to_owned(),
            schema: schema.to_owned(),
        }
    }

    fn step(order: u32, up: &str, risk: RiskDto) -> MigrationStepDto {
        MigrationStepDto {
            order,
            up_sql: up.to_owned(),
            down_sql: None,
            risk,
            impact: Vec::new(),
            manual: false,
        }
    }

    fn plan(steps: Vec<MigrationStepDto>, destructive: bool) -> MigrationPlanDto {
        let script = steps
            .iter()
            .filter_map(|step| {
                let sql = step.up_sql.trim();
                if sql.is_empty() {
                    None
                } else {
                    Some(sql.to_owned())
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        MigrationPlanDto {
            target: target("public"),
            steps,
            risk: if destructive {
                RiskDto::Breaking
            } else {
                RiskDto::Safe
            },
            destructive,
            script,
        }
    }

    fn message(plan: MigrationPlanDto) -> ApplyMigration {
        ApplyMigration {
            plan,
            confirmation: None,
            confirm_typed: None,
        }
    }

    fn confirmed(mut message: ApplyMigration) -> ApplyMigration {
        message.confirmation = Some(QueryConfirmationDto {
            token: "token-1".to_owned(),
            typed: None,
        });
        message
    }

    struct FakeExecutor {
        results: Mutex<VecDeque<AppResult<QueryOutcome>>>,
        statements: Mutex<Vec<String>>,
        databases: Mutex<Vec<Option<String>>>,
        calls: AtomicU32,
        /// Sentencia que, al ejecutarse, cancela el `Ctx` (simula al usuario pulsando Cancelar).
        cancel_on: Option<String>,
        /// Estado de cancelación del `Ctx` recibido en cada llamada.
        cancelled_ctx: Mutex<Vec<bool>>,
    }

    impl FakeExecutor {
        fn always_ok() -> Self {
            Self {
                results: Mutex::new(VecDeque::new()),
                statements: Mutex::new(Vec::new()),
                databases: Mutex::new(Vec::new()),
                calls: AtomicU32::new(0),
                cancel_on: None,
                cancelled_ctx: Mutex::new(Vec::new()),
            }
        }

        fn cancelling_on(statement: String) -> Self {
            Self {
                cancel_on: Some(statement),
                ..Self::always_ok()
            }
        }

        fn cancelled_ctx(&self) -> Vec<bool> {
            self.cancelled_ctx.lock().expect("lock").clone()
        }

        fn scripted(results: Vec<AppResult<QueryOutcome>>) -> Self {
            Self {
                results: Mutex::new(results.into()),
                ..Self::always_ok()
            }
        }

        fn statements(&self) -> Vec<String> {
            self.statements.lock().expect("lock").clone()
        }

        fn databases(&self) -> Vec<Option<String>> {
            self.databases.lock().expect("lock").clone()
        }

        fn calls(&self) -> u32 {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait::async_trait]
    impl QueryExecutor for FakeExecutor {
        async fn execute(
            &self,
            profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            statement: &SqlStatement,
            _options: QueryOptions,
            ctx: &Ctx,
        ) -> AppResult<QueryOutcome> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.cancelled_ctx
                .lock()
                .expect("lock")
                .push(ctx.is_cancelled());
            if self.cancel_on.as_deref() == Some(statement.text()) {
                ctx.cancel();
            }
            self.statements
                .lock()
                .expect("lock")
                .push(statement.text().to_owned());
            self.databases.lock().expect("lock").push(
                profile
                    .location()
                    .server_target()
                    .and_then(|target| target.database().map(str::to_owned)),
            );
            self.results
                .lock()
                .expect("lock")
                .pop_front()
                .unwrap_or_else(|| {
                    Ok(QueryOutcome::new(
                        Vec::new(),
                        0,
                        Some(0),
                        0,
                        false,
                        StatementKind::Ddl,
                    ))
                })
        }
    }

    #[derive(Default)]
    struct FakeSigner {
        valid: bool,
        verified: Mutex<Vec<(String, String, String)>>,
    }

    impl FakeSigner {
        fn valid() -> Self {
            Self {
                valid: true,
                verified: Mutex::new(Vec::new()),
            }
        }

        fn invalid() -> Self {
            Self::default()
        }

        fn verified(&self) -> Vec<(String, String, String)> {
            self.verified.lock().expect("lock").clone()
        }
    }

    impl ConfirmationSigner for FakeSigner {
        fn issue(&self, _connection: &str, _sql: &str, _expires_ms: u64) -> AppResult<String> {
            Ok("token-1".to_owned())
        }

        fn verify(&self, token: &str, connection: &str, sql: &str) -> AppResult<bool> {
            self.verified.lock().expect("lock").push((
                token.to_owned(),
                connection.to_owned(),
                sql.to_owned(),
            ));
            Ok(self.valid)
        }
    }

    struct FixedClock;

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_unix_millis(1_000)
        }
    }

    struct FixedIds(&'static str);

    impl IdGenerator for FixedIds {
        fn next_id(&self) -> String {
            self.0.to_owned()
        }
    }

    #[derive(Default)]
    struct RecordingAudit {
        entries: Mutex<Vec<AuditEntry>>,
    }

    impl RecordingAudit {
        fn entries(&self) -> Vec<AuditEntry> {
            self.entries.lock().expect("lock").clone()
        }
    }

    impl AuditWriter for RecordingAudit {
        fn record(&self, entry: &AuditEntry) -> AppResult<()> {
            self.entries.lock().expect("lock").push(entry.clone());
            Ok(())
        }
    }

    struct Harness {
        handler: ApplyMigrationHandler,
        executor: Arc<FakeExecutor>,
        signer: Arc<FakeSigner>,
        session: Arc<FakeSessionUnlocks>,
        audit: Arc<RecordingAudit>,
    }

    fn harness(
        profile: ConnectionProfile,
        executor: Arc<FakeExecutor>,
        signer: Arc<FakeSigner>,
    ) -> Harness {
        let repository = Arc::new(FakeRepository::default());
        repository.save(&profile).expect("perfil");
        let session = Arc::new(FakeSessionUnlocks::default());
        let audit = Arc::new(RecordingAudit::default());
        let handler = ApplyMigrationHandler::new(
            repository,
            Arc::new(FakeSecrets::default()),
            executor.clone(),
            signer.clone(),
            session.clone(),
            Arc::new(FixedClock),
            Arc::new(FixedIds("audit-1")),
            audit.clone(),
        );
        Harness {
            handler,
            executor,
            signer,
            session,
            audit,
        }
    }

    fn create_table(name: &str) -> String {
        format!("CREATE TABLE \"{name}\" (\"id\" integer NOT NULL);")
    }

    /// Texto que recibe el ejecutor: el divisor de scripts quita el `;` final.
    fn executed_create_table(name: &str) -> String {
        format!("CREATE TABLE \"{name}\" (\"id\" integer NOT NULL)")
    }

    #[test]
    fn f_09_4_safe_plan_applies_in_order_and_wraps_in_a_transaction() {
        let harness = harness(
            sqlite_profile(Environment::Dev),
            Arc::new(FakeExecutor::always_ok()),
            Arc::new(FakeSigner::valid()),
        );
        let plan = plan(
            vec![
                step(1, &create_table("a"), RiskDto::Safe),
                step(2, &create_table("b"), RiskDto::Safe),
            ],
            false,
        );

        let outcome = pollster::block_on(harness.handler.handle(message(plan), &Ctx::new()))
            .expect("migración");

        assert!(outcome.applied);
        assert_eq!(outcome.failed_step, None);
        assert!(outcome.error.is_none());
        assert_eq!(
            harness.executor.statements(),
            vec![
                "BEGIN".to_owned(),
                executed_create_table("a"),
                executed_create_table("b"),
                "COMMIT".to_owned()
            ]
        );
        assert_eq!(harness.audit.entries().len(), 1);
        assert_eq!(
            harness.audit.entries()[0].action(),
            "schema.apply_migration"
        );
        assert_eq!(harness.audit.entries()[0].outcome(), AuditOutcome::Success);
        assert!(
            harness.signer.verified().is_empty(),
            "un plan seguro no pide token"
        );
    }

    #[test]
    fn f_09_4_non_transactional_engines_do_not_fake_a_transaction() {
        let harness = harness(
            mysql_profile(Environment::Dev),
            Arc::new(FakeExecutor::always_ok()),
            Arc::new(FakeSigner::valid()),
        );
        let plan = plan(vec![step(1, &create_table("a"), RiskDto::Safe)], false);

        let outcome = pollster::block_on(harness.handler.handle(message(plan), &Ctx::new()))
            .expect("migración");

        assert!(outcome.applied);
        assert_eq!(
            harness.executor.statements(),
            vec![executed_create_table("a")]
        );
    }

    #[test]
    fn f_09_4_destructive_plan_without_token_executes_nothing() {
        let harness = harness(
            sqlite_profile(Environment::Dev),
            Arc::new(FakeExecutor::always_ok()),
            Arc::new(FakeSigner::valid()),
        );
        let plan = plan(
            vec![step(1, "DROP TABLE \"legacy\";", RiskDto::Breaking)],
            true,
        );

        let error = pollster::block_on(harness.handler.handle(message(plan), &Ctx::new()))
            .expect_err("sin token");

        assert_eq!(error.code(), "schema.confirmation-required");
        assert_eq!(harness.executor.calls(), 0);
        assert!(harness.audit.entries().is_empty());
    }

    #[test]
    fn f_09_4_issue_41_a_forged_safe_risk_does_not_skip_the_confirmation() {
        for sql in [
            "DROP TABLE \"customers\";",
            "TRUNCATE TABLE \"customers\";",
            "ALTER TABLE \"customers\" DROP COLUMN \"email\";",
        ] {
            let harness = harness(
                postgres_profile(Environment::Prod),
                Arc::new(FakeExecutor::always_ok()),
                Arc::new(FakeSigner::valid()),
            );
            harness
                .session
                .unlock(&ConnectionId::new("conn-1").expect("id"))
                .expect("desbloqueo");
            // El payload miente: riesgo `safe` y plan no destructivo.
            let forged = plan(vec![step(1, sql, RiskDto::Safe)], false);

            let error =
                pollster::block_on(harness.handler.handle(message(forged.clone()), &Ctx::new()))
                    .expect_err("sin token");
            assert_eq!(error.code(), "schema.confirmation-required", "{sql}");

            let error = pollster::block_on(
                harness
                    .handler
                    .handle(confirmed(message(forged.clone())), &Ctx::new()),
            )
            .expect_err("sin nombre tipado en producción");
            assert_eq!(error.code(), "schema.confirmation-required", "{sql}");
            assert_eq!(harness.executor.calls(), 0, "{sql}");

            let mut right = confirmed(message(forged));
            right.confirm_typed = Some("public".to_owned());
            let outcome = pollster::block_on(harness.handler.handle(right, &Ctx::new()))
                .expect("token y nombre exacto");
            assert!(outcome.applied);
            assert_eq!(
                harness.audit.entries()[0].risk(),
                AuditRisk::Destructive,
                "la auditoría refleja el riesgo real: {sql}"
            );
        }
    }

    #[test]
    fn f_09_4_invalid_token_is_rejected() {
        let harness = harness(
            sqlite_profile(Environment::Dev),
            Arc::new(FakeExecutor::always_ok()),
            Arc::new(FakeSigner::invalid()),
        );
        let plan = plan(
            vec![step(1, "DROP TABLE \"legacy\";", RiskDto::Breaking)],
            true,
        );

        let error = pollster::block_on(
            harness
                .handler
                .handle(confirmed(message(plan)), &Ctx::new()),
        )
        .expect_err("token inválido");

        assert_eq!(error.code(), "schema.confirmation-required");
        assert_eq!(harness.executor.calls(), 0);
    }

    #[test]
    fn f_09_4_valid_token_is_bound_to_the_exact_script() {
        let harness = harness(
            sqlite_profile(Environment::Dev),
            Arc::new(FakeExecutor::always_ok()),
            Arc::new(FakeSigner::valid()),
        );
        let plan = plan(
            vec![step(1, "DROP TABLE \"legacy\";", RiskDto::Breaking)],
            true,
        );
        let script = plan.script.clone();

        let outcome = pollster::block_on(
            harness
                .handler
                .handle(confirmed(message(plan)), &Ctx::new()),
        )
        .expect("token válido");

        assert!(outcome.applied);
        let verified = harness.signer.verified();
        assert_eq!(verified.len(), 1);
        assert_eq!(verified[0].0, "token-1");
        assert_eq!(verified[0].1, "conn-1");
        assert_eq!(verified[0].2, script);
    }

    #[test]
    fn f_09_4_production_requires_unlock_and_the_exact_schema_name() {
        let harness = harness(
            postgres_profile(Environment::Prod),
            Arc::new(FakeExecutor::always_ok()),
            Arc::new(FakeSigner::valid()),
        );
        let plan = plan(
            vec![step(
                1,
                "DROP TABLE \"public\".\"legacy\";",
                RiskDto::Breaking,
            )],
            true,
        );

        let locked = pollster::block_on(
            harness
                .handler
                .handle(confirmed(message(plan.clone())), &Ctx::new()),
        )
        .expect_err("sin desbloqueo");
        assert_eq!(locked.code(), "schema.read-only");
        assert_eq!(harness.executor.calls(), 0);

        harness
            .session
            .unlock(&ConnectionId::new("conn-1").expect("id"))
            .expect("desbloqueo");

        let mut wrong = confirmed(message(plan.clone()));
        wrong.confirm_typed = Some("otra".to_owned());
        let wrong = pollster::block_on(harness.handler.handle(wrong, &Ctx::new()))
            .expect_err("nombre incorrecto");
        assert_eq!(wrong.code(), "schema.confirmation-required");
        assert_eq!(
            wrong.details().get("expected").map(String::as_str),
            Some("public")
        );
        assert_eq!(harness.executor.calls(), 0);

        let mut right = confirmed(message(plan));
        right.confirm_typed = Some("public".to_owned());
        let outcome =
            pollster::block_on(harness.handler.handle(right, &Ctx::new())).expect("nombre exacto");
        assert!(outcome.applied);
    }

    #[test]
    fn f_09_4_a_failure_stops_and_rolls_back() {
        let harness = harness(
            postgres_profile(Environment::Dev),
            Arc::new(FakeExecutor::scripted(vec![
                Ok(QueryOutcome::new(
                    Vec::new(),
                    0,
                    Some(0),
                    0,
                    false,
                    StatementKind::Other,
                )),
                Ok(QueryOutcome::new(
                    Vec::new(),
                    0,
                    Some(0),
                    0,
                    false,
                    StatementKind::Ddl,
                )),
                Err(DomainError::new("pg.duplicate_table", "La tabla ya existe")),
                Ok(QueryOutcome::new(
                    Vec::new(),
                    0,
                    Some(0),
                    0,
                    false,
                    StatementKind::Other,
                )),
            ])),
            Arc::new(FakeSigner::valid()),
        );
        let plan = plan(
            vec![
                step(1, &create_table("a"), RiskDto::Safe),
                step(2, &create_table("b"), RiskDto::Safe),
                step(3, &create_table("c"), RiskDto::Safe),
            ],
            false,
        );

        let outcome = pollster::block_on(harness.handler.handle(message(plan), &Ctx::new()))
            .expect("el comando termina con el resultado");

        assert!(!outcome.applied);
        assert_eq!(outcome.failed_step, Some(2));
        assert_eq!(
            outcome.error.as_ref().map(|error| error.code.as_str()),
            Some("pg.duplicate_table")
        );
        assert_eq!(
            harness.executor.statements(),
            vec![
                "BEGIN".to_owned(),
                executed_create_table("a"),
                executed_create_table("b"),
                "ROLLBACK".to_owned()
            ],
            "la tercera sentencia no se ejecuta"
        );
        assert_eq!(harness.audit.entries()[0].outcome(), AuditOutcome::Error);
    }

    fn ok_outcome(kind: StatementKind) -> AppResult<QueryOutcome> {
        Ok(QueryOutcome::new(Vec::new(), 0, Some(0), 0, false, kind))
    }

    #[test]
    fn f_09_4_issue_66_cancelling_between_steps_rolls_back_with_a_live_ctx() {
        let harness = harness(
            postgres_profile(Environment::Dev),
            Arc::new(FakeExecutor::cancelling_on(executed_create_table("a"))),
            Arc::new(FakeSigner::valid()),
        );
        let plan = plan(
            vec![
                step(1, &create_table("a"), RiskDto::Safe),
                step(2, &create_table("b"), RiskDto::Safe),
            ],
            false,
        );

        let outcome = pollster::block_on(
            harness
                .handler
                .handle(message(plan), &Ctx::with_cancel(CancelToken::new())),
        )
        .expect("cancelada");

        assert!(!outcome.applied);
        assert_eq!(
            outcome.error.as_ref().map(|error| error.code.as_str()),
            Some("schema.cancelled")
        );
        assert_eq!(
            harness.executor.statements(),
            vec![
                "BEGIN".to_owned(),
                executed_create_table("a"),
                "ROLLBACK".to_owned()
            ]
        );
        assert_eq!(
            harness.executor.cancelled_ctx().last(),
            Some(&false),
            "el ROLLBACK no puede heredar la cancelación: la sesión debe quedar limpia"
        );
        assert_eq!(
            harness.audit.entries()[0].outcome(),
            AuditOutcome::Cancelled
        );
    }

    #[test]
    fn f_09_4_issue_66_a_failed_commit_triggers_an_explicit_rollback() {
        let harness = harness(
            postgres_profile(Environment::Dev),
            Arc::new(FakeExecutor::scripted(vec![
                ok_outcome(StatementKind::Other),
                ok_outcome(StatementKind::Ddl),
                Err(DomainError::new("pg.query_failed", "COMMIT rechazado")),
                ok_outcome(StatementKind::Other),
            ])),
            Arc::new(FakeSigner::valid()),
        );
        let plan = plan(vec![step(1, &create_table("a"), RiskDto::Safe)], false);

        let outcome = pollster::block_on(harness.handler.handle(message(plan), &Ctx::new()))
            .expect("el comando termina con el resultado");

        assert!(!outcome.applied);
        assert_eq!(
            outcome.error.as_ref().map(|error| error.code.as_str()),
            Some("pg.query_failed")
        );
        assert_eq!(
            harness.executor.statements(),
            vec![
                "BEGIN".to_owned(),
                executed_create_table("a"),
                "COMMIT".to_owned(),
                "ROLLBACK".to_owned()
            ]
        );
        assert_eq!(harness.audit.entries()[0].outcome(), AuditOutcome::Error);
    }

    #[test]
    fn f_09_4_manual_steps_are_rejected_before_any_sql() {
        let harness = harness(
            sqlite_profile(Environment::Dev),
            Arc::new(FakeExecutor::always_ok()),
            Arc::new(FakeSigner::valid()),
        );
        let plan = plan(
            vec![MigrationStepDto {
                order: 1,
                up_sql: String::new(),
                down_sql: None,
                risk: RiskDto::Breaking,
                impact: Vec::new(),
                manual: true,
            }],
            true,
        );

        let error = pollster::block_on(
            harness
                .handler
                .handle(confirmed(message(plan)), &Ctx::new()),
        )
        .expect_err("paso manual");

        assert_eq!(error.code(), "schema.manual-step");
        assert_eq!(harness.executor.calls(), 0);
    }

    #[test]
    fn f_09_4_steps_must_be_one_ddl_statement() {
        let harness = harness(
            sqlite_profile(Environment::Dev),
            Arc::new(FakeExecutor::always_ok()),
            Arc::new(FakeSigner::valid()),
        );

        let multiple = plan(
            vec![step(
                1,
                "DROP TABLE \"a\"; DROP TABLE \"b\";",
                RiskDto::Breaking,
            )],
            true,
        );
        let error = pollster::block_on(
            harness
                .handler
                .handle(confirmed(message(multiple)), &Ctx::new()),
        )
        .expect_err("varias sentencias");
        assert_eq!(error.code(), "schema.invalid-plan");
        assert_eq!(harness.executor.calls(), 0);

        let not_ddl = plan(vec![step(1, "SELECT 1;", RiskDto::Safe)], false);
        let error = pollster::block_on(harness.handler.handle(message(not_ddl), &Ctx::new()))
            .expect_err("no es DDL");
        assert_eq!(error.code(), "schema.invalid-plan");
        assert_eq!(harness.executor.calls(), 0);
    }

    #[test]
    fn f_09_4_network_profiles_are_redirected_to_the_target_database() {
        let harness = harness(
            postgres_profile(Environment::Dev),
            Arc::new(FakeExecutor::always_ok()),
            Arc::new(FakeSigner::valid()),
        );
        let plan = plan(vec![step(1, &create_table("a"), RiskDto::Safe)], false);

        pollster::block_on(harness.handler.handle(message(plan), &Ctx::new())).expect("migración");

        let databases = harness.executor.databases();
        assert!(
            databases
                .iter()
                .all(|database| database.as_deref() == Some("shop")),
            "el perfil debe apuntar a la base destino: {databases:?}"
        );
    }

    #[test]
    fn f_09_4_cancellation_stops_before_begin_and_is_audited() {
        let harness = harness(
            sqlite_profile(Environment::Dev),
            Arc::new(FakeExecutor::always_ok()),
            Arc::new(FakeSigner::valid()),
        );
        let plan = plan(vec![step(1, &create_table("a"), RiskDto::Safe)], false);
        let cancel = CancelToken::new();
        cancel.cancel();

        let outcome = pollster::block_on(
            harness
                .handler
                .handle(message(plan), &Ctx::with_cancel(cancel)),
        )
        .expect("cancelada");

        assert!(!outcome.applied);
        assert_eq!(outcome.failed_step, Some(1));
        assert_eq!(
            outcome.error.as_ref().map(|error| error.code.as_str()),
            Some("schema.cancelled")
        );
        assert_eq!(harness.executor.calls(), 0);
        assert_eq!(
            harness.audit.entries()[0].outcome(),
            AuditOutcome::Cancelled
        );
    }
}
