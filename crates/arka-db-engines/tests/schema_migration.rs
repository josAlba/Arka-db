// SPDX-License-Identifier: GPL-3.0-or-later

//! F-09: DDL real por dialecto y aplicación de migraciones contra motores reales.
//!
//! SQLite se prueba siempre en un archivo temporal. PostgreSQL, MySQL y MariaDB se activan con
//! `ARKA_LIVE_<MOTOR>=puerto` y `--ignored`; usuario `arka`, contraseña `arka-secret`.

use std::sync::Arc;

use arka_db_core::catalog::application::CatalogReader;
use arka_db_core::catalog::domain::{Column, Table, TableKind};
use arka_db_core::connections::application::{ConnectionReader, SecretReader, SessionUnlocks};
use arka_db_core::connections::domain::{
    ConnectionId, ConnectionName, ConnectionProfile, ConnectionSecrets, EngineKind, Environment,
    SecretKind, ServerTarget, SqlitePath,
};
use arka_db_core::history::application::AuditWriter;
use arka_db_core::history::domain::AuditEntry;
use arka_db_core::query::QueryConfirmationDto;
use arka_db_core::query::{QueryExecutor, QueryOptions, SqlStatement};
use arka_db_core::schema::application::ApplyMigrationHandler;
use arka_db_core::schema::{
    ApplyMigration, MigrationPlanDto, MigrationStepDto, RiskDto, SchemaTargetDto,
};
use arka_db_core::schema::{DdlGenerator, SqlDialect};
use arka_db_core::shared::{AppResult, Clock, Ctx, Handler, IdGenerator, Timestamp};
use arka_db_engines::{CatalogReaderRouter, QueryExecutorRouter};

const FIXTURE: &str = "arka_migration_fixture";

struct Profiles(Vec<ConnectionProfile>);

impl ConnectionReader for Profiles {
    fn list(&self) -> AppResult<Vec<ConnectionProfile>> {
        Ok(self.0.clone())
    }

    fn find(&self, id: &ConnectionId) -> AppResult<Option<ConnectionProfile>> {
        Ok(self.0.iter().find(|profile| profile.id() == id).cloned())
    }
}

struct Password(String);

impl SecretReader for Password {
    fn get(&self, _id: &ConnectionId, kind: SecretKind) -> AppResult<Option<String>> {
        if kind == SecretKind::Password {
            Ok(Some(self.0.clone()))
        } else {
            Ok(None)
        }
    }
}

struct AlwaysUnlocked;

impl SessionUnlocks for AlwaysUnlocked {
    fn unlock(&self, _id: &ConnectionId) -> AppResult<()> {
        Ok(())
    }

    fn is_unlocked(&self, _id: &ConnectionId) -> bool {
        true
    }

    fn clear(&self, _id: &ConnectionId) -> AppResult<()> {
        Ok(())
    }
}

struct AcceptingSigner;

impl arka_db_core::query::ConfirmationSigner for AcceptingSigner {
    fn issue(&self, _connection: &str, _sql: &str, _expires_ms: u64) -> AppResult<String> {
        Ok("ok".to_owned())
    }

    fn verify(&self, token: &str, _connection: &str, _sql: &str) -> AppResult<bool> {
        Ok(token == "ok")
    }
}

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(1)
    }
}

struct FixedIds;

impl IdGenerator for FixedIds {
    fn next_id(&self) -> String {
        "audit-1".to_owned()
    }
}

struct NoAudit;

impl AuditWriter for NoAudit {
    fn record(&self, _entry: &AuditEntry) -> AppResult<()> {
        Ok(())
    }
}

fn handler(profile: ConnectionProfile, password: &str) -> ApplyMigrationHandler {
    ApplyMigrationHandler::new(
        Arc::new(Profiles(vec![profile])),
        Arc::new(Password(password.to_owned())),
        Arc::new(QueryExecutorRouter::new()),
        Arc::new(AcceptingSigner),
        Arc::new(AlwaysUnlocked),
        Arc::new(FixedClock),
        Arc::new(FixedIds),
        Arc::new(NoAudit),
    )
}

fn target(connection: &str, database: &str, schema: &str) -> SchemaTargetDto {
    SchemaTargetDto {
        connection: connection.to_owned(),
        database: database.to_owned(),
        schema: schema.to_owned(),
    }
}

fn step(order: u32, up_sql: impl Into<String>, risk: RiskDto) -> MigrationStepDto {
    MigrationStepDto {
        order,
        up_sql: up_sql.into(),
        down_sql: None,
        risk,
        impact: Vec::new(),
        manual: false,
    }
}

fn plan(target: SchemaTargetDto, steps: Vec<MigrationStepDto>) -> MigrationPlanDto {
    let destructive = steps.iter().any(|step| step.risk == RiskDto::Breaking);
    let script = steps
        .iter()
        .map(|step| step.up_sql.trim().to_owned())
        .filter(|sql| !sql.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    MigrationPlanDto {
        target,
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

fn confirmed(plan: MigrationPlanDto) -> ApplyMigration {
    ApplyMigration {
        plan,
        confirmation: Some(QueryConfirmationDto {
            token: "ok".to_owned(),
            typed: None,
        }),
        confirm_typed: None,
    }
}

fn unconfirmed(plan: MigrationPlanDto) -> ApplyMigration {
    ApplyMigration {
        plan,
        confirmation: None,
        confirm_typed: None,
    }
}

fn sqlite_profile(id: &str, path: &str) -> ConnectionProfile {
    ConnectionProfile::sqlite(
        ConnectionId::new(id).expect("id"),
        ConnectionName::new("Tienda").expect("nombre"),
        SqlitePath::new(path).expect("ruta"),
        Environment::Dev,
    )
    .expect("perfil")
}

fn fixture_table(name: &str) -> Table {
    Table::new(
        name,
        TableKind::Table,
        vec![
            Column::new("id", 1, "integer", false, true, None).expect("columna"),
            Column::new("note", 2, "text", true, false, None).expect("columna"),
        ],
        vec!["id".to_owned()],
        Vec::new(),
    )
    .expect("tabla")
}

fn table_names(path: &str) -> Vec<String> {
    let connection = rusqlite::Connection::open(path).expect("abrir SQLite");
    let mut statement = connection
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .expect("preparar");
    statement
        .query_map([], |row| row.get::<_, String>(0))
        .expect("consultar")
        .collect::<Result<Vec<_>, _>>()
        .expect("leer tablas")
}

#[test]
fn f_09_1_sqlite_generated_ddl_creates_the_table() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let directory = tempfile::tempdir().expect("dir");
        let path = directory.path().join("ddl.db");
        rusqlite::Connection::open(&path).expect("crear archivo");
        let path = path.to_str().expect("ruta").to_owned();
        let profile = sqlite_profile("ddl-sqlite", &path);

        let ddl = DdlGenerator::new(SqlDialect::Sqlite)
            .create_table("main", &fixture_table(FIXTURE))
            .expect("ddl");
        let statement = SqlStatement::new(ddl).expect("sql");
        let executor = QueryExecutorRouter::new();
        executor
            .execute(
                &profile,
                &ConnectionSecrets::default(),
                &statement,
                QueryOptions::default(),
                &Ctx::new(),
            )
            .await
            .expect("ejecutar DDL");

        assert!(
            table_names(&path).iter().any(|name| name == FIXTURE),
            "la tabla generada debe existir"
        );
    });
}

#[test]
fn f_09_4_sqlite_applies_and_reverts_a_real_migration() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let directory = tempfile::tempdir().expect("dir");
        let path = directory.path().join("shop.db");
        rusqlite::Connection::open(&path).expect("crear archivo");
        let path = path.to_str().expect("ruta").to_owned();
        let profile = sqlite_profile("conn-sqlite", &path);
        let handler = handler(profile, "unused");
        let schema = target("conn-sqlite", "main", "main");

        let create = plan(
            schema.clone(),
            vec![
                step(
                    1,
                    "CREATE TABLE \"customers\" (\"id\" integer NOT NULL, PRIMARY KEY (\"id\"));",
                    RiskDto::Safe,
                ),
                step(
                    2,
                    "CREATE TABLE \"orders\" (\"id\" integer NOT NULL, \"customer_id\" integer NOT NULL, \
                     PRIMARY KEY (\"id\"), FOREIGN KEY (\"customer_id\") REFERENCES \"customers\" (\"id\"));",
                    RiskDto::Safe,
                ),
            ],
        );
        let outcome = handler
            .handle(unconfirmed(create), &Ctx::new())
            .await
            .expect("crear");
        assert!(outcome.applied, "crear: {outcome:?}");
        let names = table_names(&path);
        assert!(names.contains(&"customers".to_owned()));
        assert!(names.contains(&"orders".to_owned()));

        let drop = plan(
            schema,
            vec![
                step(1, "DROP TABLE \"orders\";", RiskDto::Breaking),
                step(2, "DROP TABLE \"customers\";", RiskDto::Breaking),
            ],
        );
        let outcome = handler
            .handle(confirmed(drop), &Ctx::new())
            .await
            .expect("drop");
        assert!(outcome.applied, "drop: {outcome:?}");
        let names = table_names(&path);
        assert!(!names.contains(&"customers".to_owned()));
        assert!(!names.contains(&"orders".to_owned()));
    });
}

fn live_port(variable: &str) -> Option<u16> {
    std::env::var(variable).ok()?.parse().ok()
}

fn live_profile(engine: EngineKind, port: u16, database: &str) -> ConnectionProfile {
    let build = |id: ConnectionId,
                 name: ConnectionName,
                 target: ServerTarget,
                 environment: Environment| match engine {
        EngineKind::Postgres => ConnectionProfile::postgres(id, name, target, environment),
        EngineKind::MySql => ConnectionProfile::mysql(id, name, target, environment),
        EngineKind::MariaDb => ConnectionProfile::mariadb(id, name, target, environment),
        _ => unreachable!("motor live inesperado"),
    };
    let target = ServerTarget::new(
        "127.0.0.1",
        port,
        Some(database.to_owned()),
        Some("arka".to_owned()),
    )
    .expect("destino");
    build(
        ConnectionId::new(format!("live-{engine:?}")).expect("id"),
        ConnectionName::new("live").expect("nombre"),
        target,
        Environment::Dev,
    )
    .expect("perfil")
}

async fn assert_live_migration(
    profile: ConnectionProfile,
    target: SchemaTargetDto,
    dialect: SqlDialect,
    cleanup: &str,
    create: &str,
) {
    let handler = handler(profile.clone(), "arka-secret");
    let create_plan = plan(
        target.clone(),
        vec![
            step(1, cleanup, RiskDto::Breaking),
            step(2, create, RiskDto::Safe),
        ],
    );
    let outcome = handler
        .handle(confirmed(create_plan), &Ctx::new())
        .await
        .expect("crear fixture");
    assert!(outcome.applied, "crear: {outcome:?}");

    let reader = CatalogReaderRouter::new(Arc::new(FixedClock));
    let secrets = ConnectionSecrets {
        password: Some("arka-secret".to_owned()),
        ..Default::default()
    };
    let snapshot = reader
        .snapshot(&profile, &secrets, &Ctx::new())
        .await
        .expect("catálogo tras crear");
    let database = snapshot
        .databases()
        .iter()
        .find(|database| database.name() == target.database)
        .expect("base live");
    let exists = database.schemas().iter().any(|schema| {
        schema.name() == target.schema
            && schema.tables().iter().any(|table| table.name() == FIXTURE)
    });
    assert!(exists, "el catálogo debe ver {FIXTURE} ({dialect:?})");

    let cleanup_plan = plan(target, vec![step(1, cleanup, RiskDto::Breaking)]);
    let outcome = handler
        .handle(confirmed(cleanup_plan), &Ctx::new())
        .await
        .expect("limpiar fixture");
    assert!(outcome.applied, "limpiar: {outcome:?}");
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_09_1_4_live_postgres_ddl_and_migration() {
    let Some(port) = live_port("ARKA_LIVE_POSTGRES") else {
        return;
    };
    let profile = live_profile(EngineKind::Postgres, port, "shop");
    let target = target(profile.id().as_str(), "shop", "public");
    let create = DdlGenerator::new(SqlDialect::Postgres)
        .create_table("public", &fixture_table(FIXTURE))
        .expect("ddl");
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(assert_live_migration(
        profile,
        target,
        SqlDialect::Postgres,
        "DROP TABLE IF EXISTS \"public\".\"arka_migration_fixture\";",
        &create,
    ));
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_09_1_4_live_mysql_ddl_and_migration() {
    let Some(port) = live_port("ARKA_LIVE_MYSQL") else {
        return;
    };
    let profile = live_profile(EngineKind::MySql, port, "shop");
    let target = target(profile.id().as_str(), "shop", "shop");
    let create = DdlGenerator::new(SqlDialect::MySql)
        .create_table("shop", &fixture_table(FIXTURE))
        .expect("ddl");
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(assert_live_migration(
        profile,
        target,
        SqlDialect::MySql,
        "DROP TABLE IF EXISTS `shop`.`arka_migration_fixture`;",
        &create,
    ));
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_09_1_4_live_mariadb_ddl_and_migration() {
    let Some(port) = live_port("ARKA_LIVE_MARIADB") else {
        return;
    };
    let profile = live_profile(EngineKind::MariaDb, port, "shop");
    let target = target(profile.id().as_str(), "shop", "shop");
    let create = DdlGenerator::new(SqlDialect::MariaDb)
        .create_table("shop", &fixture_table(FIXTURE))
        .expect("ddl");
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(assert_live_migration(
        profile,
        target,
        SqlDialect::MariaDb,
        "DROP TABLE IF EXISTS `shop`.`arka_migration_fixture`;",
        &create,
    ));
}
