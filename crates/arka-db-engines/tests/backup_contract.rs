// SPDX-License-Identifier: GPL-3.0-or-later

//! Contrato de los adaptadores de copia de seguridad (F-18, ADR-0012).
//!
//! Cubre conexión local, dump, checksum, restauración, formato no soportado, motor sin adaptador,
//! política de solo lectura y no sobrescribir sin permiso. Los motores de red que necesitan un
//! cliente externo se prueban en `backup_live.rs` con `--ignored`.

use std::sync::Arc;

use arka_db_core::backup::application::{BackupRunner, RestoreRunner};
use arka_db_core::backup::domain::{
    DumpContent, DumpFormat, DumpRequest, DumpScope, RestoreRequest,
};
use arka_db_core::connections::{
    ConnectionId, ConnectionName, ConnectionProfile, ConnectionSecrets, Environment, ServerTarget,
    SqlitePath,
};
use arka_db_core::shared::{Clock, Ctx, Timestamp};
use arka_db_engines::{BackupSettings, DumpRouter, RestoreRouter};
use rusqlite::Connection;

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(1_000)
    }
}

fn settings() -> BackupSettings {
    BackupSettings::default()
}

fn sqlite_profile(path: &std::path::Path, environment: Environment) -> ConnectionProfile {
    ConnectionProfile::sqlite(
        ConnectionId::new("conn-1").expect("id"),
        ConnectionName::new("Tienda").expect("nombre"),
        SqlitePath::new(path.display().to_string()).expect("ruta"),
        environment,
    )
    .expect("perfil")
}

fn redis_profile() -> ConnectionProfile {
    let target = ServerTarget::new("127.0.0.1", 6379, None, None).expect("destino");
    ConnectionProfile::redis(
        ConnectionId::new("conn-1").expect("id"),
        ConnectionName::new("Cache").expect("nombre"),
        target,
        Environment::Dev,
    )
    .expect("perfil")
}

fn mysql_profile() -> ConnectionProfile {
    let target =
        ServerTarget::new("127.0.0.1", 3306, Some("shop".to_owned()), None).expect("destino");
    ConnectionProfile::mysql(
        ConnectionId::new("conn-1").expect("id"),
        ConnectionName::new("Tienda").expect("nombre"),
        target,
        Environment::Dev,
    )
    .expect("perfil")
}

fn seed(path: &std::path::Path) {
    let connection = Connection::open(path).expect("abrir");
    connection
        .execute_batch(
            "CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
             INSERT INTO customers (name) VALUES ('Ana'), ('Luis');",
        )
        .expect("datos");
}

fn names(path: &std::path::Path) -> Vec<String> {
    let connection = Connection::open(path).expect("abrir");
    let mut statement = connection
        .prepare("SELECT name FROM customers ORDER BY id")
        .expect("consulta");
    let rows = statement
        .query_map([], |row| row.get::<_, String>(0))
        .expect("filas");
    rows.map(|row| row.expect("valor")).collect()
}

fn dump_sqlite(destination: &std::path::Path, overwrite: bool) -> DumpRequest {
    DumpRequest::new(
        ConnectionId::new("conn-1").expect("id"),
        DumpScope::Database,
        None,
        Vec::new(),
        DumpContent::SchemaAndData,
        DumpFormat::SqliteFile,
        destination.to_str().expect("ruta utf-8"),
        overwrite,
    )
    .expect("petición")
}

#[tokio::test]
async fn f_18_1_sqlite_contract_dump_restore_and_checksum() {
    let directory = tempfile::tempdir().expect("dir");
    let source = directory.path().join("shop.sqlite");
    let backup = directory.path().join("copia.sqlite");
    seed(&source);

    let profile = sqlite_profile(&source, Environment::Dev);
    let dump = DumpRouter::new(Arc::new(FixedClock), settings());
    let artifact = dump
        .dump(
            &profile,
            &ConnectionSecrets::default(),
            &dump_sqlite(&backup, false),
            &Ctx::new(),
        )
        .await
        .expect("dump");

    assert_eq!(artifact.path(), backup.to_str().expect("ruta utf-8"));
    assert_eq!(artifact.format(), DumpFormat::SqliteFile);
    assert!(artifact.bytes() > 0);
    assert_eq!(artifact.sha256().len(), 64);
    assert_eq!(names(&backup), vec!["Ana", "Luis"]);

    let connection = Connection::open(&source).expect("abrir");
    connection
        .execute_batch("DELETE FROM customers; INSERT INTO customers (name) VALUES ('Otra');")
        .expect("modificar");
    drop(connection);

    let restore = RestoreRouter::new(Arc::new(FixedClock), settings());
    restore
        .restore(
            &profile,
            &ConnectionSecrets::default(),
            &RestoreRequest::new(
                ConnectionId::new("conn-1").expect("id"),
                backup.to_str().expect("ruta utf-8"),
                DumpFormat::SqliteFile,
                Some(source.to_str().expect("ruta utf-8").to_owned()),
                None,
            )
            .expect("restore"),
            &Ctx::new(),
        )
        .await
        .expect("restaurar");

    assert_eq!(names(&source), vec!["Ana", "Luis"]);
    let leftovers: Vec<_> = std::fs::read_dir(directory.path())
        .expect("dir")
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".arka-backup-")
        })
        .collect();
    assert!(leftovers.is_empty(), "el contrato no deja temporales");
}

/// #69: tras un restore, la primera consulta del editor ve los datos restaurados.
#[tokio::test]
async fn f_18_2_issue_69_restore_then_query_sees_the_restored_data() {
    use arka_db_core::query::application::SessionInvalidator;
    use arka_db_core::query::{QueryExecutor, QueryOptions, SqlStatement};
    use arka_db_engines::QueryExecutorRouter;

    let directory = tempfile::tempdir().expect("dir");
    let source = directory.path().join("shop.sqlite");
    let backup = directory.path().join("copia.sqlite");
    seed(&source);
    let profile = sqlite_profile(&source, Environment::Dev);
    let secrets = ConnectionSecrets::default();
    DumpRouter::new(Arc::new(FixedClock), settings())
        .dump(
            &profile,
            &secrets,
            &dump_sqlite(&backup, false),
            &Ctx::new(),
        )
        .await
        .expect("dump");

    let executor = QueryExecutorRouter::new();
    let count = SqlStatement::new("SELECT COUNT(*) FROM customers").expect("SQL");
    let delete = SqlStatement::new("DELETE FROM customers WHERE name = 'Luis'").expect("SQL");
    executor
        .execute(
            &profile,
            &secrets,
            &delete,
            QueryOptions::default(),
            &Ctx::new(),
        )
        .await
        .expect("sesión cacheada que borra una fila");

    executor.invalidate(profile.id());
    RestoreRouter::new(Arc::new(FixedClock), settings())
        .restore(
            &profile,
            &secrets,
            &RestoreRequest::new(
                ConnectionId::new("conn-1").expect("id"),
                backup.to_str().expect("ruta utf-8"),
                DumpFormat::SqliteFile,
                None,
                None,
            )
            .expect("restore"),
            &Ctx::new(),
        )
        .await
        .expect("restaurar");
    executor.invalidate(profile.id());

    let outcome = executor
        .execute(
            &profile,
            &secrets,
            &count,
            QueryOptions::default(),
            &Ctx::new(),
        )
        .await
        .expect("consulta tras el restore");
    assert_eq!(outcome.rows(), 1);
    assert_eq!(names(&source), vec!["Ana", "Luis"]);
}

#[tokio::test]
async fn f_18_1_dump_refuses_to_overwrite_without_permission() {
    let directory = tempfile::tempdir().expect("dir");
    let source = directory.path().join("shop.sqlite");
    let backup = directory.path().join("copia.sqlite");
    seed(&source);
    std::fs::write(&backup, "no tocar").expect("destino previo");

    let error = DumpRouter::new(Arc::new(FixedClock), settings())
        .dump(
            &sqlite_profile(&source, Environment::Dev),
            &ConnectionSecrets::default(),
            &dump_sqlite(&backup, false),
            &Ctx::new(),
        )
        .await
        .expect_err("destino existente");

    assert_eq!(error.code(), "backup.destination-exists");
    assert_eq!(
        std::fs::read_to_string(&backup).expect("leer"),
        "no tocar",
        "un dump fallido no pisa el archivo existente"
    );
}

#[tokio::test]
async fn f_18_1_engines_and_formats_declare_what_they_support() {
    let directory = tempfile::tempdir().expect("dir");
    let source = directory.path().join("shop.sqlite");
    seed(&source);

    let redis = DumpRouter::new(Arc::new(FixedClock), settings())
        .dump(
            &redis_profile(),
            &ConnectionSecrets::default(),
            &DumpRequest::new(
                ConnectionId::new("conn-1").expect("id"),
                DumpScope::Database,
                None,
                Vec::new(),
                DumpContent::SchemaAndData,
                DumpFormat::Sql,
                "/tmp/cache.sql",
                false,
            )
            .expect("petición"),
            &Ctx::new(),
        )
        .await
        .expect_err("Redis no tiene adaptador");
    assert_eq!(redis.code(), "backup.engine-unsupported");

    let sqlite = DumpRouter::new(Arc::new(FixedClock), settings())
        .dump(
            &sqlite_profile(&source, Environment::Dev),
            &ConnectionSecrets::default(),
            &DumpRequest::new(
                ConnectionId::new("conn-1").expect("id"),
                DumpScope::Database,
                None,
                Vec::new(),
                DumpContent::SchemaAndData,
                DumpFormat::Sql,
                "/tmp/shop.sql",
                false,
            )
            .expect("petición"),
            &Ctx::new(),
        )
        .await
        .expect_err("SQLite solo archivo");
    assert_eq!(sqlite.code(), "backup.format-unsupported");

    // El formato se valida antes de intentar localizar `mysqldump`.
    let mysql = DumpRouter::new(Arc::new(FixedClock), settings())
        .dump(
            &mysql_profile(),
            &ConnectionSecrets::default(),
            &DumpRequest::new(
                ConnectionId::new("conn-1").expect("id"),
                DumpScope::Database,
                None,
                Vec::new(),
                DumpContent::SchemaAndData,
                DumpFormat::PostgresCustom,
                "/tmp/shop.dump",
                false,
            )
            .expect("petición"),
            &Ctx::new(),
        )
        .await
        .expect_err("MySQL no usa custom");
    assert_eq!(mysql.code(), "backup.format-unsupported");
}

#[tokio::test]
async fn f_18_2_locked_profiles_reject_restore_at_the_adapter() {
    let directory = tempfile::tempdir().expect("dir");
    let source = directory.path().join("shop.sqlite");
    let backup = directory.path().join("copia.sqlite");
    seed(&source);
    std::fs::copy(&source, &backup).expect("copia");

    let error = RestoreRouter::new(Arc::new(FixedClock), settings())
        .restore(
            &sqlite_profile(&source, Environment::Prod),
            &ConnectionSecrets::default(),
            &RestoreRequest::new(
                ConnectionId::new("conn-1").expect("id"),
                backup.to_str().expect("ruta utf-8"),
                DumpFormat::SqliteFile,
                None,
                None,
            )
            .expect("restore"),
            &Ctx::new(),
        )
        .await
        .expect_err("solo lectura");

    assert_eq!(error.code(), "backup.read-only");
}
