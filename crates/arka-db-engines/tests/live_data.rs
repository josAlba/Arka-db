// SPDX-License-Identifier: GPL-3.0-or-later

//! Catálogo, datos, salud y Redis contra servidores reales. Mismas variables que `live.rs`:
//! `ARKA_LIVE_<MOTOR>=puerto cargo test -p arka-db-engines --test live_data -- --ignored`.
//! Usuario `arka`, contraseña `arka-secret`, base `shop`.

use std::sync::Arc;

use arka_db_core::backup::application::{BackupRunner, RestoreRunner};
use arka_db_core::backup::domain::{
    DumpContent, DumpFormat, DumpRequest, DumpScope, RestoreRequest,
};
use arka_db_core::catalog::application::CatalogReader;
use arka_db_core::catalog::{Column, Schema, Table};
use arka_db_core::connections::{
    ConnectionId, ConnectionName, ConnectionProfile, ConnectionSecrets, Environment, ServerTarget,
    TlsMode,
};
use arka_db_core::data::{
    CellEdit, DataApplyRequest, DataPage, DataReader, DataWriter, PageRequest, RowPatch,
};
use arka_db_core::health::{HealthReader, SizeScope};
use arka_db_core::keyvalue::application::KeyValueReader;
use arka_db_core::keyvalue::domain::KeyScan;
use arka_db_core::query::CellValue;
use arka_db_core::schema::domain::{DdlGenerator, SchemaDiff, SqlDialect};
use arka_db_core::shared::{AppResult, Clock, Ctx, Timestamp};
use arka_db_engines::{
    BackupSettings, CatalogReaderRouter, DataRouter, DumpRouter, HealthRouter, KeyValueRouter,
    RestoreRouter,
};
use mysql_async::prelude::Queryable;

struct FixedClock;
impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(1)
    }
}

type Build =
    fn(ConnectionId, ConnectionName, ServerTarget, Environment) -> AppResult<ConnectionProfile>;

fn port(variable: &str) -> Option<u16> {
    std::env::var(variable).ok()?.parse().ok()
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime")
}

fn profile(build: Build, port: u16, database: Option<&str>) -> ConnectionProfile {
    let user = database.map(|_| "arka".to_owned());
    let target =
        ServerTarget::new("127.0.0.1", port, database.map(str::to_owned), user).expect("destino");
    build(
        ConnectionId::new("live-data").expect("id"),
        ConnectionName::new("live-data").expect("nombre"),
        target,
        Environment::Dev,
    )
    .expect("perfil")
}

fn secrets() -> ConnectionSecrets {
    ConnectionSecrets {
        password: Some("arka-secret".to_owned()),
        ..Default::default()
    }
}

fn mysql_like() -> Vec<(&'static str, ConnectionProfile, SqlDialect)> {
    let mut found = Vec::new();
    if let Some(p) = port("ARKA_LIVE_MYSQL") {
        let profile = profile(ConnectionProfile::mysql, p, Some("shop"));
        found.push(("MySQL", profile, SqlDialect::MySql));
    }
    if let Some(p) = port("ARKA_LIVE_MARIADB") {
        let profile = profile(ConnectionProfile::mariadb, p, Some("shop"));
        found.push(("MariaDB", profile, SqlDialect::MariaDb));
    }
    found
}

fn postgres() -> Option<ConnectionProfile> {
    port("ARKA_LIVE_POSTGRES").map(|p| profile(ConnectionProfile::postgres, p, Some("shop")))
}

async fn mysql_run(profile: &ConnectionProfile, statements: &[&str]) {
    let target = profile.location().server_target().expect("destino");
    let options = mysql_async::OptsBuilder::default()
        .ip_or_hostname(target.host())
        .tcp_port(target.port())
        .user(target.username())
        .pass(Some("arka-secret"))
        .db_name(target.database());
    let mut connection = mysql_async::Conn::new(options).await.expect("conexión");
    for statement in statements {
        connection
            .query_drop(*statement)
            .await
            .unwrap_or_else(|error| panic!("{statement}: {error}"));
    }
    connection.disconnect().await.expect("cierre");
}

async fn pg_run(profile: &ConnectionProfile, sql: &str) {
    let target = profile.location().server_target().expect("destino");
    let (client, connection) = tokio_postgres::Config::new()
        .host(target.host())
        .port(target.port())
        .user("arka")
        .password("arka-secret")
        .dbname("shop")
        .connect(tokio_postgres::NoTls)
        .await
        .expect("conexión");
    let task = tokio::spawn(connection);
    client
        .batch_execute(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error:?}"));
    drop(client);
    let _ = task.await;
}

async fn schema(profile: &ConnectionProfile, name: &str) -> Schema {
    CatalogReaderRouter::new(Arc::new(FixedClock))
        .snapshot(profile, &secrets(), &Ctx::new())
        .await
        .expect("catálogo")
        .databases()[0]
        .schemas()
        .iter()
        .find(|schema| schema.name() == name)
        .expect("esquema")
        .clone()
}

fn table<'a>(schema: &'a Schema, name: &str) -> &'a Table {
    schema
        .tables()
        .iter()
        .find(|table| table.name() == name)
        .unwrap_or_else(|| panic!("falta la tabla {name}"))
}

fn column<'a>(table: &'a Table, name: &str) -> &'a Column {
    table
        .columns()
        .iter()
        .find(|column| column.name() == name)
        .unwrap_or_else(|| panic!("falta la columna {name}"))
}

async fn page(
    profile: &ConnectionProfile,
    schema: &str,
    table: &str,
    limit: u32,
    offset: u32,
    order_by: Option<&str>,
) -> DataPage {
    let request = PageRequest::new(
        "",
        schema,
        table,
        limit,
        offset,
        order_by.map(str::to_owned),
        false,
    )
    .expect("petición");
    DataRouter::new()
        .page(profile, &secrets(), &request, &Ctx::new())
        .await
        .unwrap_or_else(|error| panic!("{schema}.{table}: {error:?}"))
}

async fn apply(
    profile: &ConnectionProfile,
    schema: &str,
    table: &str,
    patch: RowPatch,
) -> AppResult<u64> {
    let request = DataApplyRequest::new("", schema, table, vec![patch], None)?;
    DataRouter::new()
        .apply(profile, &secrets(), &request, &Ctx::new())
        .await
        .map(|result| result.affected())
}

/// Cada fila leída vuelve al motor como PK y como valor original, columna a columna.
async fn assert_round_trip(profile: &ConnectionProfile, schema: &str, table: &str, key: &str) {
    let page = page(profile, schema, table, 100, 0, None).await;
    assert!(!page.rows().is_empty(), "{schema}.{table} sin filas");
    for row in page.rows() {
        let edit = |index: usize| {
            let name = page.columns()[index].name();
            CellEdit::new(name, row[index].clone())
                .unwrap_or_else(|error| panic!("{name} = {:?}: {error:?}", row[index]))
        };
        let key_index = page
            .columns()
            .iter()
            .position(|column| column.name() == key)
            .expect("PK");
        for index in (0..page.columns().len()).filter(|index| *index != key_index) {
            let patch = RowPatch::new(vec![edit(key_index)], vec![edit(index)])
                .expect("fila")
                .with_expected(vec![edit(index)])
                .expect("original");
            let affected = apply(profile, schema, table, patch)
                .await
                .unwrap_or_else(|error| {
                    panic!(
                        "{table}.{} = {:?}: {error:?}",
                        page.columns()[index].name(),
                        row[index]
                    )
                });
            assert_eq!(affected, 1);
        }
    }
}

fn cell(page: &DataPage, row: usize, name: &str) -> CellValue {
    let index = page
        .columns()
        .iter()
        .position(|column| column.name() == name)
        .expect("columna");
    page.rows()[row][index].clone()
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_02_3_mysql_catalog_keeps_types_defaults_auto_increment_and_fk_rules() {
    runtime().block_on(async {
        for (label, profile, dialect) in mysql_like() {
            mysql_run(
                &profile,
                &[
                    "DROP TABLE IF EXISTS cat_child, cat_parent",
                    "CREATE TABLE cat_parent (b INT NOT NULL, a INT NOT NULL, PRIMARY KEY (a, b)) ENGINE=InnoDB",
                    "CREATE TABLE cat_child (
                        id INT UNSIGNED NOT NULL AUTO_INCREMENT PRIMARY KEY,
                        price DECIMAL(10,2) NOT NULL DEFAULT 1.50,
                        name VARCHAR(40) NOT NULL DEFAULT 'it''s \\\\ ok',
                        empty_text VARCHAR(5) NOT NULL DEFAULT '',
                        flags BIT(8) NOT NULL DEFAULT b'101',
                        state ENUM('Alta','baja') NOT NULL DEFAULT 'Alta',
                        code VARCHAR(40) DEFAULT (UPPER('x')),
                        made DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP,
                        legacy VARCHAR(10) CHARACTER SET latin1 COLLATE latin1_bin COMMENT 'it''s',
                        n INT, twice INT GENERATED ALWAYS AS (n * 2) STORED,
                        pa INT NULL, pb INT NULL,
                        CONSTRAINT cat_fk FOREIGN KEY (pa, pb) REFERENCES cat_parent (a, b)
                            ON DELETE CASCADE ON UPDATE RESTRICT
                     ) ENGINE=InnoDB",
                ],
            )
            .await;

            let before = schema(&profile, "shop").await;
            assert_eq!(table(&before, "cat_parent").primary_key(), ["a", "b"], "{label}");
            let child = table(&before, "cat_child");
            assert_eq!(column(child, "price").data_type(), "decimal(10,2)", "{label}");
            assert_eq!(column(child, "name").data_type(), "varchar(40)", "{label}");
            assert_eq!(column(child, "flags").data_type(), "bit(8)", "{label}");
            assert!(column(child, "id").data_type().ends_with("unsigned"), "{label}");
            let key = &child.foreign_keys()[0];
            assert_eq!(key.on_delete(), Some("CASCADE"), "{label}");
            assert_eq!(key.on_update(), Some("RESTRICT"), "{label}");

            // El DDL generado recrea la misma tabla: el diff después de aplicarlo está vacío.
            let ddl = DdlGenerator::new(dialect)
                .create_table("shop", child)
                .expect("ddl");
            mysql_run(&profile, &["DROP TABLE cat_child", &ddl]).await;
            let after = schema(&profile, "shop").await;
            assert_eq!(table(&after, "cat_child"), child, "{label}\n{ddl}");

            // MODIFY COLUMN de cada columna consigo misma tampoco pierde nada.
            for item in child.columns() {
                let sql = DdlGenerator::new(dialect)
                    .modify_column("shop", "cat_child", item, item)
                    .expect("modify")
                    .expect("sql");
                mysql_run(
                    &profile,
                    &["SET FOREIGN_KEY_CHECKS=0", &sql],
                )
                .await;
            }
            let after = schema(&profile, "shop").await;
            assert_eq!(table(&after, "cat_child"), child, "{label}");

            // varchar(50) frente a varchar(255) es un cambio.
            mysql_run(&profile, &["ALTER TABLE cat_child MODIFY name VARCHAR(255) NOT NULL DEFAULT 'it''s \\\\ ok'"]).await;
            let wide = schema(&profile, "shop").await;
            let database = arka_db_core::catalog::Database::new("shop", vec![wide.clone()]).expect("base");
            let diff = SchemaDiff::between(&before, &wide, &database, dialect).expect("diff");
            // La base es compartida: otras pruebas crean y borran sus tablas a la vez.
            let own: Vec<_> = diff
                .changes()
                .iter()
                .filter(|change| change.object().starts_with("shop.cat_"))
                .collect();
            assert_eq!(own.len(), 1, "{label}: {diff:?}");
            assert!(diff.risk().is_breaking(), "{label}: estrechar pierde datos");
            mysql_run(&profile, &["DROP TABLE cat_child, cat_parent"]).await;
        }
    });
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_02_3_postgres_catalog_keeps_type_modifiers_and_separates_homonymous_keys() {
    runtime().block_on(async {
        let Some(profile) = postgres() else { return };
        pg_run(
            &profile,
            "DROP SCHEMA IF EXISTS cat CASCADE; DROP SCHEMA IF EXISTS cat_ref CASCADE;
             CREATE SCHEMA cat; CREATE SCHEMA cat_ref;
             CREATE TYPE cat.\"OrderStatus\" AS ENUM ('Nuevo', 'fin');
             CREATE TABLE cat_ref.parent (b int, a int, PRIMARY KEY (a, b));
             CREATE TABLE cat.parent (id int PRIMARY KEY);
             CREATE TABLE cat.one (
                 id int PRIMARY KEY, price numeric(10,2), name varchar(40), tags text[],
                 flags bit(8), state cat.\"OrderStatus\", at timestamptz(3), pid int,
                 CONSTRAINT fk_parent FOREIGN KEY (pid) REFERENCES cat.parent (id) ON DELETE CASCADE);
             CREATE TABLE cat.two (
                 id int PRIMARY KEY, x int, y int,
                 CONSTRAINT fk_parent FOREIGN KEY (y, x) REFERENCES cat_ref.parent (a, b));",
        )
        .await;

        let cat = schema(&profile, "cat").await;
        let one = table(&cat, "one");
        assert_eq!(column(one, "price").data_type(), "numeric(10,2)");
        assert_eq!(column(one, "name").data_type(), "character varying(40)");
        assert_eq!(column(one, "tags").data_type(), "text[]");
        assert_eq!(column(one, "flags").data_type(), "bit(8)");
        assert_eq!(column(one, "state").data_type(), "cat.\"OrderStatus\"");
        assert_eq!(
            column(one, "at").data_type(),
            "timestamp(3) with time zone"
        );
        assert_eq!(one.foreign_keys().len(), 1);
        assert_eq!(one.foreign_keys()[0].columns(), ["pid"]);
        assert_eq!(one.foreign_keys()[0].on_delete(), Some("CASCADE"));

        let two = table(&cat, "two");
        assert_eq!(two.foreign_keys().len(), 1);
        let key = &two.foreign_keys()[0];
        assert_eq!(key.columns(), ["y", "x"]);
        assert_eq!(key.referenced_columns(), ["a", "b"]);
        assert_eq!(key.on_delete(), Some("NO ACTION"));

        // El DDL generado se puede ejecutar y reproduce la tabla, FK a otro esquema incluida.
        for name in ["one", "two"] {
            let original = table(&cat, name);
            let ddl = DdlGenerator::new(SqlDialect::Postgres)
                .create_table("cat", original)
                .expect("ddl");
            pg_run(&profile, &format!("DROP TABLE cat.{name}; {ddl}")).await;
            let again = schema(&profile, "cat").await;
            assert_eq!(table(&again, name).columns(), original.columns(), "{ddl}");
            assert_eq!(table(&again, name).foreign_keys(), original.foreign_keys(), "{ddl}");
        }
        pg_run(&profile, "DROP SCHEMA cat CASCADE; DROP SCHEMA cat_ref CASCADE").await;
    });
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_08_1_postgres_orders_by_the_real_type_and_pages_are_stable() {
    runtime().block_on(async {
        let Some(profile) = postgres() else { return };
        pg_run(
            &profile,
            "DROP TABLE IF EXISTS public.ord; DROP TABLE IF EXISTS public.ord_json;
             CREATE TABLE public.ord (b int, id int, same int, PRIMARY KEY (id, b));
             INSERT INTO public.ord SELECT 1, g, 0 FROM generate_series(200, 1, -1) g;
             CREATE TABLE public.ord_json (id int PRIMARY KEY, doc json);
             INSERT INTO public.ord_json VALUES (2, '{}'), (1, '[]');",
        )
        .await;
        let ids = |page: &DataPage| -> Vec<CellValue> {
            (0..page.rows().len())
                .map(|row| cell(page, row, "id"))
                .collect()
        };
        let expected = |from: i64, to: i64| (from..=to).map(CellValue::Int).collect::<Vec<_>>();

        let by_id = page(&profile, "public", "ord", 12, 0, Some("id")).await;
        assert_eq!(ids(&by_id), expected(1, 12), "orden numérico, no de texto");
        for order in [None, Some("same")] {
            let mut seen = Vec::new();
            let mut offset = 0;
            loop {
                let current = page(&profile, "public", "ord", 60, offset, order).await;
                seen.extend(ids(&current));
                let Some(next) = current.next_offset() else {
                    break;
                };
                offset = next;
            }
            assert_eq!(seen, expected(1, 200), "{order:?}");
        }
        // `json` no tiene operador de orden: se ordena por su texto en vez de fallar.
        let json = page(&profile, "public", "ord_json", 10, 0, Some("doc")).await;
        assert_eq!(json.rows().len(), 2);
        pg_run(&profile, "DROP TABLE public.ord, public.ord_json").await;
    });
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_08_4_postgres_values_round_trip_as_key_and_original() {
    runtime().block_on(async {
        let Some(profile) = postgres() else { return };
        pg_run(
            &profile,
            "DROP SCHEMA IF EXISTS rt CASCADE; CREATE SCHEMA rt;
             CREATE TYPE rt.\"OrderStatus\" AS ENUM ('Nuevo', 'fin');
             CREATE TABLE rt.vals (
                 k timestamptz PRIMARY KEY, ts timestamp, d date, t time, tz timetz, n numeric,
                 f float8, m money, bits bit(8), vb bit varying(12), state rt.\"OrderStatus\",
                 states rt.\"OrderStatus\"[], tags text[], c char(5), v varchar(5), one \"char\",
                 i interval, b bytea, j json, u uuid);
             INSERT INTO rt.vals VALUES
                 ('2026-12-31 16:46:57.951717+00', '2026-12-31 00:00:00', '2026-12-31', '24:00:00',
                  '10:11:12.5+05:30', 'NaN', 'NaN', '-1234.50', B'10110001', B'101', 'Nuevo',
                  '{Nuevo,fin}', '{a,\"b c\"}', 'ab', 'abc', 'x', '1 day 02:00', '\\x', '{\"a\": 1}',
                  gen_random_uuid()),
                 ('infinity', '-infinity', 'infinity', '00:00', '23:59:59-03', '1.50', '-Infinity',
                  '0', B'00000000', B'', 'fin', '{}', NULL, '', '', NULL, '0', '\\x00ff', 'null', NULL),
                 ('0044-03-15 12:00:00+00 BC', '12026-01-01 10:00', '0044-03-15 BC', NULL, NULL,
                  '1e30', 1.5e-10, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL,
                  NULL, NULL);",
        )
        .await;
        assert_round_trip(&profile, "rt", "vals", "k").await;

        // Un valor nuevo admite desfase horario, y uno demasiado largo no se recorta en silencio.
        let key = || {
            CellEdit::new("k", CellValue::Timestamp("infinity".to_owned())).expect("clave")
        };
        let set = |name: &str, value: CellValue| {
            RowPatch::new(vec![key()], vec![CellEdit::new(name, value).expect("valor")]).expect("fila")
        };
        let text = |value: &str| CellValue::Text(value.to_owned());
        assert_eq!(apply(&profile, "rt", "vals", set("bits", text("11110000"))).await.expect("bit"), 1);
        assert_eq!(apply(&profile, "rt", "vals", set("state", text("Nuevo"))).await.expect("enum"), 1);
        for (name, value) in [("v", "demasiado"), ("bits", "1")] {
            apply(&profile, "rt", "vals", set(name, text(value)))
                .await
                .expect_err("no cabe en la columna");
        }
        let changed = page(&profile, "rt", "vals", 10, 0, Some("k")).await;
        assert_eq!(cell(&changed, 2, "bits"), text("11110000"));
        assert_eq!(cell(&changed, 2, "state"), text("Nuevo"));
        pg_run(&profile, "DROP SCHEMA rt CASCADE").await;
    });
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_08_4_mysql_values_round_trip_and_bits_are_integers() {
    runtime().block_on(async {
        for (label, profile, _) in mysql_like() {
            mysql_run(
                &profile,
                &[
                    "DROP TABLE IF EXISTS rt_vals",
                    "CREATE TABLE rt_vals (
                        k DATETIME(6) PRIMARY KEY, t TIME, tf TIME(6), bits BIT(8), wide BIT(64),
                        flag TINYINT(1), raw BINARY(4), bin VARBINARY(10), body BLOB, price DECIMAL(10,2),
                        name VARCHAR(20), ts TIMESTAMP NULL, d DATE, y YEAR, big BIGINT UNSIGNED)",
                    "INSERT INTO rt_vals VALUES
                        ('2026-12-31 00:00:00', '-12:30:00', '838:59:58.5', 49, 18446744073709551615,
                         5, 0x00010203, '', 'hola', 1.50, 'Ana', '2026-12-31 10:00:00', '2026-12-31', 2026,
                         18446744073709551615),
                        ('2026-12-31 10:00:00.000001', '25:00:00', '00:00:00', 1, 0, 1, 0x61626364,
                         'ab', '', -3, '', NULL, NULL, NULL, 0)",
                ],
            )
            .await;
            let read = page(&profile, "shop", "rt_vals", 10, 0, None).await;
            assert_eq!(cell(&read, 0, "bits"), CellValue::Int(49), "{label}");
            assert_eq!(cell(&read, 0, "flag"), CellValue::Int(5), "{label}: 5 no es «verdadero»");
            assert_eq!(cell(&read, 1, "flag"), CellValue::Bool(true), "{label}");
            assert_round_trip(&profile, "shop", "rt_vals", "k").await;

            let key = CellEdit::new("k", cell(&read, 0, "k")).expect("clave");
            let patch = |name: &str, value: CellValue| {
                RowPatch::new(vec![key.clone()], vec![CellEdit::new(name, value).expect("valor")])
                    .expect("fila")
            };
            // La UI manda texto para `bit`: es el número, no el byte ASCII.
            let bits = patch("bits", CellValue::Text("1".to_owned()));
            assert_eq!(apply(&profile, "shop", "rt_vals", bits).await.expect("bit"), 1);
            let offset = patch("ts", CellValue::Timestamp("2026-12-31T12:00:00+02:00".to_owned()));
            assert_eq!(apply(&profile, "shop", "rt_vals", offset).await.expect("desfase"), 1);
            let read = page(&profile, "shop", "rt_vals", 10, 0, None).await;
            assert_eq!(cell(&read, 0, "bits"), CellValue::Int(1), "{label}");
            assert_eq!(
                cell(&read, 0, "ts"),
                CellValue::Timestamp("2026-12-31 10:00:00.000000".to_owned()),
                "{label}: 12:00+02:00 son las 10:00 UTC"
            );
            mysql_run(&profile, &["DROP TABLE rt_vals"]).await;
        }
    });
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_08_1_the_total_is_counted_only_on_the_first_page() {
    runtime().block_on(async {
        let mut profiles: Vec<(ConnectionProfile, &str)> = Vec::new();
        let fill = "INSERT INTO cnt WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 25) SELECT i FROM n";
        for (_, profile, _) in mysql_like() {
            mysql_run(&profile, &["DROP TABLE IF EXISTS cnt", "CREATE TABLE cnt (id INT PRIMARY KEY)", fill]).await;
            profiles.push((profile, "shop"));
        }
        if let Some(profile) = postgres() {
            pg_run(&profile, &format!("DROP TABLE IF EXISTS cnt; CREATE TABLE cnt (id INT PRIMARY KEY); {fill}")).await;
            profiles.push((profile, "public"));
        }
        for (profile, schema) in &profiles {
            let first = page(profile, schema, "cnt", 10, 0, None).await;
            assert_eq!((first.rows().len(), first.total(), first.next_offset()), (10, Some(25), Some(10)));
            let last = page(profile, schema, "cnt", 10, 20, None).await;
            assert_eq!((last.rows().len(), last.total(), last.next_offset()), (5, None, None));
            // Una página que acaba justo en la última fila no ofrece otra vacía.
            let exact = page(profile, schema, "cnt", 5, 20, None).await;
            assert_eq!((exact.rows().len(), exact.next_offset()), (5, None));
        }
        for (_, profile, _) in mysql_like() {
            mysql_run(&profile, &["DROP TABLE cnt"]).await;
        }
        if let Some(profile) = postgres() {
            pg_run(&profile, "DROP TABLE cnt").await;
        }
    });
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_08_1_a_count_over_budget_stops_on_the_server() {
    const TABLE: &str = "CREATE TABLE big (id INT PRIMARY KEY)";
    const FILL: &str = "INSERT INTO big WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 100) SELECT i FROM n";
    const VIEW: &str =
        "CREATE VIEW big_view AS SELECT a.id FROM big a, big b, big c, big d, big e, big f WHERE a.id + b.id + c.id + d.id + e.id + f.id > 0";
    runtime().block_on(async {
        for (label, profile, _) in mysql_like() {
            let clean = ["DROP VIEW IF EXISTS big_view", "DROP TABLE IF EXISTS big"];
            mysql_run(&profile, &clean).await;
            mysql_run(&profile, &[TABLE, FILL, VIEW]).await;
            let read = page(&profile, "shop", "big_view", 5, 0, None).await;
            assert_eq!(
                (read.total(), read.next_offset()),
                (None, Some(5)),
                "{label}"
            );
            // Si el recuento siguiera vivo, borrar la tabla esperaría su bloqueo de metadatos.
            let dropped = tokio::time::timeout(
                std::time::Duration::from_secs(3),
                mysql_run(&profile, &clean),
            );
            dropped
                .await
                .unwrap_or_else(|_| panic!("{label}: el recuento sigue en marcha"));
        }
        if let Some(profile) = postgres() {
            let clean = "DROP VIEW IF EXISTS big_view; DROP TABLE IF EXISTS big";
            pg_run(&profile, &format!("{clean}; {TABLE}; {FILL}; {VIEW}")).await;
            let read = page(&profile, "public", "big_view", 5, 0, None).await;
            assert_eq!((read.total(), read.next_offset()), (None, Some(5)));
            tokio::time::timeout(std::time::Duration::from_secs(3), pg_run(&profile, clean))
                .await
                .expect("el recuento sigue en marcha");
        }
    });
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_15_1_mysql_health_tolerates_views() {
    runtime().block_on(async {
        for (label, profile, _) in mysql_like() {
            mysql_run(
                &profile,
                &[
                    "CREATE OR REPLACE VIEW hv AS SELECT 1 AS uno",
                    "DROP TABLE IF EXISTS hv_t",
                    "CREATE TABLE hv_t (id INT PRIMARY KEY, name VARCHAR(10))",
                ],
            )
            .await;
            if label == "MySQL" {
                // Índice funcional: su columna es NULL en `information_schema.STATISTICS`.
                mysql_run(&profile, &["CREATE INDEX hv_i ON hv_t ((UPPER(name)))"]).await;
            }
            let without_database = ServerTarget::new(
                "127.0.0.1",
                profile.location().server_target().expect("destino").port(),
                None,
                Some("arka".to_owned()),
            )
            .expect("destino");
            for profile in [
                profile.clone(),
                profile.clone().redirected(without_database),
            ] {
                let health = HealthRouter::new(Arc::new(FixedClock))
                    .snapshot(&profile, &secrets(), &Ctx::new())
                    .await
                    .unwrap_or_else(|error| panic!("{label}: {error:?}"));
                // Solo llegan las tablas mayores: no se exige que `hv_t` esté entre ellas.
                assert!(
                    health
                        .sizes()
                        .iter()
                        .any(|size| size.scope() == SizeScope::Table),
                    "{label}: {:?}",
                    health.sizes()
                );
                assert!(!health
                    .sizes()
                    .iter()
                    .any(|size| size.name().ends_with("hv")));
            }
            mysql_run(&profile, &["DROP VIEW hv", "DROP TABLE hv_t"]).await;
        }
    });
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_10_1_redis_reports_milliseconds_binary_keys_and_prefers_tls() {
    runtime().block_on(async {
        let Some(p) = port("ARKA_LIVE_REDIS") else {
            return;
        };
        let profile = profile(ConnectionProfile::redis, p, None).with_tls(TlsMode::Prefer);
        let client =
            redis::Client::open(format!("redis://:arka-secret@127.0.0.1:{p}/")).expect("url");
        let mut connection = client
            .get_multiplexed_async_connection()
            .await
            .expect("conexión");
        let binary: &[u8] = b"rt:\xff\xfe\\x";
        for (key, value) in [(&b"rt:ttl"[..], "1"), (binary, "bin")] {
            let _: () = redis::cmd("SET")
                .arg(key)
                .arg(value)
                .arg("EX")
                .arg(100)
                .query_async(&mut connection)
                .await
                .expect("set");
        }

        let router = KeyValueRouter::new();
        let scan = KeyScan::new(0, Some("rt:*".to_owned()), 1000);
        let found = router
            .scan(&profile, &secrets(), &scan, &Ctx::new())
            .await
            .expect("página");
        assert_eq!(
            found.keys().len(),
            2,
            "la clave binaria no desaparece: {found:?}"
        );
        for key in found.keys() {
            assert!(key.ttl_ms().is_some_and(|ttl| ttl > 50_000), "{key:?}");
            // El nombre mostrado sirve para abrir la clave.
            let entry = router
                .key(&profile, &secrets(), key.name(), &Ctx::new())
                .await
                .expect("valor");
            assert!(entry.key().ttl_ms().is_some_and(|ttl| ttl > 50_000));
        }
        let _: () = redis::cmd("DEL")
            .arg(binary)
            .arg("rt:ttl")
            .query_async(&mut connection)
            .await
            .expect("del");
    });
}

/// `ARKA_LIVE_REDIS_TLS=puerto`: un Redis que solo habla TLS.
#[test]
#[ignore = "necesita servidores reales"]
fn f_01_6_redis_prefer_uses_tls_when_the_server_offers_it() {
    runtime().block_on(async {
        let Some(tls) = port("ARKA_LIVE_REDIS_TLS") else {
            return;
        };
        let profile = profile(ConnectionProfile::redis, tls, None).with_tls(TlsMode::Prefer);
        KeyValueRouter::new()
            .scan(
                &profile,
                &secrets(),
                &KeyScan::new(0, None, 10),
                &Ctx::new(),
            )
            .await
            .expect("TLS");
    });
}

async fn dump_table(profile: &ConnectionProfile, table: &str, path: &str) -> AppResult<()> {
    let request = DumpRequest::new(
        profile.id().clone(),
        DumpScope::Tables,
        None,
        vec![table.to_owned()],
        DumpContent::SchemaAndData,
        DumpFormat::Sql,
        path,
        true,
    )?;
    DumpRouter::new(Arc::new(FixedClock), BackupSettings::default())
        .dump(profile, &secrets(), &request, &Ctx::new())
        .await
        .map(|_| ())
}

async fn restore_sql(profile: &ConnectionProfile, path: &str) -> AppResult<()> {
    let request = RestoreRequest::new(profile.id().clone(), path, DumpFormat::Sql, None, None)?;
    RestoreRouter::new(Arc::new(FixedClock), BackupSettings::default())
        .restore(profile, &secrets(), &request, &Ctx::new())
        .await
}

/// Usa los clientes instalados o los de `ARKA_MYSQL_DUMP` y `ARKA_MYSQL`.
#[test]
#[ignore = "necesita MySQL/MariaDB y sus clientes"]
fn f_18_1_mysql_and_mariadb_clients_dump_and_restore_with_every_tls_mode() {
    runtime().block_on(async {
        let directory = tempfile::tempdir().expect("dir");
        let path = directory.path().join("tabla.sql");
        let path = path.to_str().expect("ruta");
        for (engine, profile, _) in mysql_like() {
            for tls in [TlsMode::Disable, TlsMode::Prefer, TlsMode::Require] {
                // caching_sha2_password no manda la contraseña en claro la primera vez.
                if engine == "MySQL" && tls == TlsMode::Disable {
                    continue;
                }
                mysql_run(
                    &profile,
                    &[
                        "DROP TABLE IF EXISTS arka_fix_backup",
                        "CREATE TABLE arka_fix_backup (id int PRIMARY KEY)",
                        "INSERT INTO arka_fix_backup VALUES (1), (2)",
                    ],
                )
                .await;
                let profile = profile.clone().with_tls(tls);
                dump_table(&profile, "arka_fix_backup", path)
                    .await
                    .unwrap_or_else(|error| panic!("{engine} {tls:?}: {error:?}"));
                mysql_run(&profile, &["DROP TABLE arka_fix_backup"]).await;
                restore_sql(&profile, path)
                    .await
                    .unwrap_or_else(|error| panic!("{engine} {tls:?}: {error:?}"));
                // Falla si no volvieron exactamente las dos filas.
                mysql_run(
                    &profile,
                    &[
                        "INSERT INTO arka_fix_backup \
                         SELECT IF(COUNT(*) = 2, 3, NULL) FROM (SELECT id FROM arka_fix_backup) f",
                        "DROP TABLE arka_fix_backup",
                    ],
                )
                .await;
            }
        }
    });
}

/// `ARKA_LIVE_MARIADB_PLAIN=puerto`: un MariaDB sin TLS.
#[test]
#[ignore = "necesita MariaDB sin TLS y sus clientes"]
fn f_18_1_requiring_tls_never_dumps_in_plaintext() {
    let Some(p) = port("ARKA_LIVE_MARIADB_PLAIN") else {
        return;
    };
    runtime().block_on(async {
        let directory = tempfile::tempdir().expect("dir");
        let path = directory.path().join("tabla.sql");
        let text = path.to_str().expect("ruta");
        let profile = profile(ConnectionProfile::mariadb, p, Some("shop"));
        mysql_run(
            &profile,
            &["CREATE TABLE IF NOT EXISTS arka_fix_plain (id int PRIMARY KEY)"],
        )
        .await;

        let required = profile.clone().with_tls(TlsMode::Require);
        dump_table(&required, "arka_fix_plain", text)
            .await
            .expect_err("el servidor no ofrece TLS");
        assert!(!path.exists());
        dump_table(&profile.with_tls(TlsMode::Prefer), "arka_fix_plain", text)
            .await
            .expect("preferir admite texto claro");
    });
}

#[test]
#[ignore = "necesita PostgreSQL y psql"]
fn f_18_2_a_failed_postgres_restore_leaves_nothing_behind() {
    let Some(profile) = postgres() else { return };
    runtime().block_on(async {
        pg_run(&profile, "DROP TABLE IF EXISTS arka_fix_half").await;
        let directory = tempfile::tempdir().expect("dir");
        let path = directory.path().join("mal.sql");
        std::fs::write(&path, "CREATE TABLE arka_fix_half (id int);\nSELECT 1/0;\n")
            .expect("archivo");

        let error = restore_sql(&profile, path.to_str().expect("ruta"))
            .await
            .expect_err("el archivo falla a mitad");

        assert_eq!(error.code(), "backup.command-failed");
        // Falla si la tabla quedó creada.
        pg_run(
            &profile,
            "CREATE TABLE arka_fix_half (id int); DROP TABLE arka_fix_half",
        )
        .await;
    });
}
