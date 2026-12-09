// SPDX-License-Identifier: GPL-3.0-or-later

//! Pruebas live de dump/restore contra PostgreSQL y MySQL reales (ADR-0012).
//!
//! Se activan con `ARKA_LIVE_POSTGRES=puerto` y `ARKA_LIVE_MYSQL=puerto`:
//! `cargo test -p arka-db-engines --test backup_live -- --ignored --nocapture`.
//! Usuario `arka`, contraseña `arka-secret`. Si falta el cliente (`pg_dump`, `psql`, `mysqldump`
//! o `mysql`), el adaptador devuelve `backup.tool-missing` y el test termina sin fallar.

use std::sync::Arc;

use arka_db_core::backup::application::{BackupRunner, RestoreRunner};
use arka_db_core::backup::domain::{
    DumpContent, DumpFormat, DumpRequest, DumpScope, RestoreRequest,
};
use arka_db_core::connections::{
    ConnectionId, ConnectionName, ConnectionProfile, ConnectionSecrets, Environment, ServerTarget,
};
use arka_db_core::shared::{Clock, Ctx, Timestamp};
use arka_db_engines::{BackupSettings, DumpRouter, RestoreRouter};

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(1_000)
    }
}

type Build = fn(
    ConnectionId,
    ConnectionName,
    ServerTarget,
    Environment,
) -> arka_db_core::shared::AppResult<ConnectionProfile>;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime")
}

fn port(variable: &str) -> Option<u16> {
    std::env::var(variable).ok()?.parse().ok()
}

fn profile(build: Build, port: u16, database: &str) -> ConnectionProfile {
    let target = ServerTarget::new(
        "127.0.0.1",
        port,
        Some(database.to_owned()),
        Some("arka".to_owned()),
    )
    .expect("destino");
    build(
        ConnectionId::new("live").expect("id"),
        ConnectionName::new("live").expect("nombre"),
        target,
        Environment::Dev,
    )
    .expect("perfil")
}

fn password() -> ConnectionSecrets {
    ConnectionSecrets {
        password: Some("arka-secret".to_owned()),
        ..Default::default()
    }
}

fn dump_request(destination: &str) -> DumpRequest {
    DumpRequest::new(
        ConnectionId::new("live").expect("id"),
        DumpScope::Tables,
        Some("public".to_owned()),
        vec!["arka_backup_fixture".to_owned()],
        DumpContent::SchemaAndData,
        DumpFormat::Sql,
        destination,
        false,
    )
    .expect("dump")
}

fn restore_request(source: &str, destination: &str) -> RestoreRequest {
    RestoreRequest::new(
        ConnectionId::new("live").expect("id"),
        source,
        DumpFormat::Sql,
        Some(destination.to_owned()),
        None,
    )
    .expect("restore")
}

fn pg_config(port: u16, database: &str) -> String {
    format!("host=127.0.0.1 port={port} user=arka password=arka-secret dbname={database}")
}

async fn pg_exec(port: u16, database: &str, sql: &str) -> Result<(), String> {
    let (client, connection) =
        tokio_postgres::connect(&pg_config(port, database), tokio_postgres::NoTls)
            .await
            .map_err(|error| error.to_string())?;
    let task = tokio::spawn(async move {
        let _ = connection.await;
    });
    let result = client
        .batch_execute(sql)
        .await
        .map_err(|error| error.to_string());
    drop(client);
    task.abort();
    result
}

async fn pg_count(port: u16, database: &str, table: &str) -> Result<i64, String> {
    let (client, connection) =
        tokio_postgres::connect(&pg_config(port, database), tokio_postgres::NoTls)
            .await
            .map_err(|error| error.to_string())?;
    let task = tokio::spawn(async move {
        let _ = connection.await;
    });
    let sql = format!("SELECT count(*) FROM {table}");
    let row = client
        .query_one(&sql, &[])
        .await
        .map_err(|error| error.to_string())?;
    let count: i64 = row.get(0);
    drop(client);
    task.abort();
    Ok(count)
}

async fn mysql_pool(port: u16) -> mysql_async::Pool {
    let options = mysql_async::OptsBuilder::default()
        .ip_or_hostname("127.0.0.1")
        .tcp_port(port)
        .user(Some("arka"))
        .pass(Some("arka-secret"));
    mysql_async::Pool::new(options)
}

async fn mysql_exec(port: u16, sql: &str) -> Result<(), String> {
    use mysql_async::prelude::Queryable;

    let pool = mysql_pool(port).await;
    let mut connection = pool.get_conn().await.map_err(|error| error.to_string())?;
    let result = connection
        .query_drop(sql)
        .await
        .map_err(|error| error.to_string());
    drop(connection);
    let _ = pool.disconnect().await;
    result
}

async fn mysql_count(port: u16, database: &str, table: &str) -> Result<i64, String> {
    use mysql_async::prelude::Queryable;

    let pool = mysql_pool(port).await;
    let mut connection = pool.get_conn().await.map_err(|error| error.to_string())?;
    let sql = format!("SELECT count(*) FROM `{database}`.`{table}`");
    let count: Option<i64> = connection
        .query_first(&sql)
        .await
        .map_err(|error| error.to_string())?;
    drop(connection);
    let _ = pool.disconnect().await;
    Ok(count.unwrap_or(0))
}

fn is_tool_missing(error: &arka_db_core::shared::DomainError) -> bool {
    error.code() == "backup.tool-missing"
}

#[test]
#[ignore = "necesita PostgreSQL y pg_dump/psql instalados"]
fn f_18_1_live_postgres_dump_and_restore_into_an_empty_database() {
    let Some(port) = port("ARKA_LIVE_POSTGRES") else {
        eprintln!("ARKA_LIVE_POSTGRES no está definido; se omite");
        return;
    };
    runtime().block_on(async move {
        if pg_exec(port, "postgres", "DROP DATABASE IF EXISTS shop_restore")
            .await
            .is_err()
        {
            eprintln!("el usuario arka no puede preparar shop_restore; se omite");
            return;
        }
        if pg_exec(port, "postgres", "CREATE DATABASE shop_restore")
            .await
            .is_err()
        {
            eprintln!("el usuario arka no puede crear shop_restore; se omite");
            return;
        }
        if pg_exec(
            port,
            "shop",
            "CREATE TABLE IF NOT EXISTS arka_backup_fixture (id integer PRIMARY KEY, note text)",
        )
        .await
        .is_err()
        {
            eprintln!("no se pudo preparar la tabla de prueba; se omite");
            return;
        }
        let _ = pg_exec(port, "shop", "TRUNCATE arka_backup_fixture").await;
        let _ = pg_exec(
            port,
            "shop",
            "INSERT INTO arka_backup_fixture VALUES (1, 'a'), (2, 'b'), (3, 'c')",
        )
        .await;

        let directory = tempfile::tempdir().expect("dir");
        let dump_path = directory.path().join("shop.sql");
        let source = profile(ConnectionProfile::postgres, port, "shop");
        let dump = DumpRouter::new(Arc::new(FixedClock), BackupSettings::default())
            .dump(
                &source,
                &password(),
                &dump_request(dump_path.to_str().expect("ruta utf-8")),
                &Ctx::new(),
            )
            .await;
        let artifact = match dump {
            Ok(artifact) => artifact,
            Err(error) if is_tool_missing(&error) => {
                eprintln!("falta pg_dump: {}; se omite", error.message());
                return;
            }
            Err(error) => panic!("dump PostgreSQL: {error:?}"),
        };

        let restore = RestoreRouter::new(Arc::new(FixedClock), BackupSettings::default())
            .restore(
                &source,
                &password(),
                &restore_request(artifact.path(), "shop_restore"),
                &Ctx::new(),
            )
            .await;
        match restore {
            Ok(()) => {}
            Err(error) if is_tool_missing(&error) => {
                eprintln!("falta psql: {}; se omite", error.message());
                return;
            }
            Err(error) => panic!("restore PostgreSQL: {error:?}"),
        }

        let count = pg_count(port, "shop_restore", "arka_backup_fixture")
            .await
            .expect("contar filas restauradas");
        assert_eq!(count, 3, "se restauran las filas del dump");

        let _ = pg_exec(port, "shop", "DROP TABLE IF EXISTS arka_backup_fixture").await;
        let _ = pg_exec(port, "postgres", "DROP DATABASE IF EXISTS shop_restore").await;
    });
}

#[test]
#[ignore = "necesita MySQL y mysqldump/mysql instalados"]
fn f_18_1_live_mysql_dump_and_restore_into_an_empty_database() {
    let Some(port) = port("ARKA_LIVE_MYSQL") else {
        eprintln!("ARKA_LIVE_MYSQL no está definido; se omite");
        return;
    };
    runtime().block_on(async move {
        if mysql_exec(port, "DROP DATABASE IF EXISTS shop_restore")
            .await
            .is_err()
        {
            eprintln!("el usuario arka no puede preparar shop_restore; se omite");
            return;
        }
        if mysql_exec(port, "CREATE DATABASE shop_restore")
            .await
            .is_err()
        {
            eprintln!("el usuario arka no puede crear shop_restore; se omite");
            return;
        }
        if mysql_exec(
            port,
            "CREATE TABLE IF NOT EXISTS shop.arka_backup_fixture (id integer PRIMARY KEY, note text)",
        )
        .await
        .is_err()
        {
            eprintln!("no se pudo preparar la tabla de prueba; se omite");
            return;
        }
        let _ = mysql_exec(port, "TRUNCATE shop.arka_backup_fixture").await;
        let _ = mysql_exec(
            port,
            "INSERT INTO shop.arka_backup_fixture VALUES (1, 'a'), (2, 'b'), (3, 'c')",
        )
        .await;

        let directory = tempfile::tempdir().expect("dir");
        let dump_path = directory.path().join("shop.sql");
        let source = profile(ConnectionProfile::mysql, port, "shop");
        let dump = DumpRouter::new(Arc::new(FixedClock), BackupSettings::default())
            .dump(
                &source,
                &password(),
                &DumpRequest::new(
                    ConnectionId::new("live").expect("id"),
                    DumpScope::Tables,
                    None,
                    vec!["arka_backup_fixture".to_owned()],
                    DumpContent::SchemaAndData,
                    DumpFormat::Sql,
                    dump_path.to_str().expect("ruta utf-8"),
                    false,
                )
                .expect("dump"),
                &Ctx::new(),
            )
            .await;
        let artifact = match dump {
            Ok(artifact) => artifact,
            Err(error) if is_tool_missing(&error) => {
                eprintln!("falta mysqldump: {}; se omite", error.message());
                return;
            }
            Err(error) => panic!("dump MySQL: {error:?}"),
        };

        let restore = RestoreRouter::new(Arc::new(FixedClock), BackupSettings::default())
            .restore(
                &source,
                &password(),
                &restore_request(artifact.path(), "shop_restore"),
                &Ctx::new(),
            )
            .await;
        match restore {
            Ok(()) => {}
            Err(error) if is_tool_missing(&error) => {
                eprintln!("falta mysql: {}; se omite", error.message());
                return;
            }
            Err(error) => panic!("restore MySQL: {error:?}"),
        }

        let count = mysql_count(port, "shop_restore", "arka_backup_fixture")
            .await
            .expect("contar filas restauradas");
        assert_eq!(count, 3, "se restauran las filas del dump");

        let _ = mysql_exec(port, "DROP TABLE IF EXISTS shop.arka_backup_fixture").await;
        let _ = mysql_exec(port, "DROP DATABASE IF EXISTS shop_restore").await;
    });
}
