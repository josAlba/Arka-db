// SPDX-License-Identifier: GPL-3.0-or-later

//! ADR-0019 contra motores reales: una sesión por base abierta, límite de filas sin efectos
//! sobre la transacción y solo lectura que no caduca. Mismas variables que `live.rs`.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arka_db_core::connections::{
    ConnectionId, ConnectionName, ConnectionProfile, ConnectionSecrets, Environment,
    ReadOnlyPolicy, ServerTarget, SshAuth, SshTunnel,
};
use arka_db_core::query::{
    QueryExecutor, QueryOptions, QueryOutcome, SessionScope, SqlStatement, StreamEvent, QUERY_ROWS,
};
use arka_db_core::shared::{AppResult, CancelToken, Ctx, EventSink};
use arka_db_engines::tunnel::TunnelSettings;
use arka_db_engines::{MySqlQueryExecutor, PostgresQueryExecutor, QueryExecutorRouter};

type Build =
    fn(ConnectionId, ConnectionName, ServerTarget, Environment) -> AppResult<ConnectionProfile>;

/// Guarda la primera celda de cada fila, como texto.
#[derive(Default)]
struct Cells(Mutex<Vec<String>>);

impl EventSink for Cells {
    fn emit(&self, event: StreamEvent) {
        if event.kind != QUERY_ROWS {
            return;
        }
        let rows = event.payload.get("rows").and_then(|rows| rows.as_array());
        for row in rows.into_iter().flatten() {
            let value = &row[0]["value"];
            let text = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            self.0.lock().expect("lock").push(text);
        }
    }
}

struct Bench {
    label: &'static str,
    executor: Arc<dyn QueryExecutor>,
    profile: ConnectionProfile,
}

impl Bench {
    async fn run_with(&self, sql: &str, options: QueryOptions) -> AppResult<QueryOutcome> {
        self.executor
            .execute(
                &self.profile,
                &secrets(),
                &SqlStatement::new(sql).expect("SQL"),
                options,
                &Ctx::new(),
            )
            .await
    }

    async fn run(&self, sql: &str) -> QueryOutcome {
        self.run_with(sql, QueryOptions::default())
            .await
            .unwrap_or_else(|error| panic!("{}: {sql}: {error:?}", self.label))
    }

    async fn first_with(&self, sql: &str, options: QueryOptions) -> String {
        let sink = Arc::new(Cells::default());
        self.executor
            .execute(
                &self.profile,
                &secrets(),
                &SqlStatement::new(sql).expect("SQL"),
                options,
                &Ctx::with_sink(sink.clone()),
            )
            .await
            .unwrap_or_else(|error| panic!("{}: {sql}: {error:?}", self.label));
        let cells = sink.0.lock().expect("lock");
        cells.first().cloned().unwrap_or_default()
    }

    async fn first(&self, sql: &str) -> String {
        self.first_with(sql, QueryOptions::default()).await
    }

    fn locked(&self) -> Self {
        Self {
            label: self.label,
            executor: Arc::clone(&self.executor),
            profile: self.profile.clone().with_read_only(ReadOnlyPolicy::Locked),
        }
    }
}

fn secrets() -> ConnectionSecrets {
    ConnectionSecrets {
        password: Some("arka-secret".to_owned()),
        ..Default::default()
    }
}

fn bench(
    label: &'static str,
    variable: &str,
    build: Build,
    executor: Arc<dyn QueryExecutor>,
) -> Option<Bench> {
    let port = std::env::var(variable).ok()?.parse().ok()?;
    let target = ServerTarget::new("127.0.0.1", port, Some("shop".into()), Some("arka".into()))
        .expect("destino");
    let profile = build(
        ConnectionId::new("live").expect("id"),
        ConnectionName::new("live").expect("nombre"),
        target,
        Environment::Dev,
    )
    .expect("perfil");
    Some(Bench {
        label,
        executor,
        profile,
    })
}

fn postgres() -> Option<Bench> {
    bench(
        "PostgreSQL",
        "ARKA_LIVE_POSTGRES",
        ConnectionProfile::postgres,
        Arc::new(PostgresQueryExecutor::new()),
    )
}

fn mysql_family() -> Vec<Bench> {
    [
        bench(
            "MySQL",
            "ARKA_LIVE_MYSQL",
            ConnectionProfile::mysql,
            Arc::new(MySqlQueryExecutor::new()),
        ),
        bench(
            "MariaDB",
            "ARKA_LIVE_MARIADB",
            ConnectionProfile::mariadb,
            Arc::new(MySqlQueryExecutor::new()),
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn every_server() -> Vec<Bench> {
    postgres().into_iter().chain(mysql_family()).collect()
}

fn block_on<F: std::future::Future<Output = ()>>(future: F) {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(future);
}

fn limit(rows: u32) -> QueryOptions {
    QueryOptions::new(rows)
}

const MANY_ROWS: &str =
    "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 900) \
                         SELECT a.i, b.i FROM n a CROSS JOIN n b";

#[test]
#[ignore = "necesita servidores reales"]
fn f_06_4_live_rollback_undoes_and_commit_keeps() {
    block_on(async {
        for db in every_server() {
            db.run("DROP TABLE IF EXISTS s_tx").await;
            db.run("CREATE TABLE s_tx (id INT PRIMARY KEY)").await;

            db.run("BEGIN").await;
            db.run("INSERT INTO s_tx VALUES (1)").await;
            db.run("ROLLBACK").await;
            assert_eq!(
                db.first("SELECT count(*) FROM s_tx").await,
                "0",
                "{}",
                db.label
            );

            db.run("BEGIN").await;
            db.run("INSERT INTO s_tx VALUES (2)").await;
            db.run("COMMIT").await;
            assert_eq!(
                db.first("SELECT count(*) FROM s_tx").await,
                "1",
                "{}",
                db.label
            );
            db.run("DROP TABLE s_tx").await;
        }
    });
}

/// Un error de SQL no cierra la sesión ni con ella la transacción (MySQL la mantiene viva).
#[test]
#[ignore = "necesita servidores reales"]
fn f_06_4_live_mysql_sql_errors_keep_the_session() {
    block_on(async {
        for db in mysql_family() {
            db.run("DROP TABLE IF EXISTS s_err").await;
            db.run("CREATE TABLE s_err (id INT PRIMARY KEY)").await;
            db.run("BEGIN").await;
            db.run("INSERT INTO s_err VALUES (1)").await;
            db.run_with("SELECT nope FROM s_err", QueryOptions::default())
                .await
                .expect_err("columna desconocida");
            db.run("ROLLBACK").await;
            assert_eq!(
                db.first("SELECT count(*) FROM s_err").await,
                "0",
                "{}",
                db.label
            );
            db.run("DROP TABLE s_err").await;
        }
    });
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_06_4_live_mysql_variables_temp_tables_and_use_live_in_the_session() {
    block_on(async {
        for db in mysql_family() {
            db.run("SET @x := 42").await;
            assert_eq!(db.first("SELECT @x").await, "42", "{}", db.label);
            db.run("CREATE TEMPORARY TABLE s_tmp (id INT)").await;
            db.run("INSERT INTO s_tmp VALUES (7)").await;
            assert_eq!(db.first("SELECT id FROM s_tmp").await, "7", "{}", db.label);

            db.run("USE information_schema").await;
            assert_eq!(db.first("SELECT DATABASE()").await, "information_schema");
            // El script siguiente vuelve a la base abierta en el espacio de trabajo.
            let next_script = QueryOptions::default().with_script_start(true);
            assert_eq!(
                db.first_with("SELECT DATABASE()", next_script).await,
                "shop",
                "{}",
                db.label
            );
        }
    });
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_07_1_live_row_limit_keeps_the_open_transaction() {
    block_on(async {
        for db in every_server() {
            db.run("DROP TABLE IF EXISTS s_lim").await;
            db.run("CREATE TABLE s_lim (id INT PRIMARY KEY)").await;
            db.run("BEGIN").await;
            db.run("INSERT INTO s_lim VALUES (1)").await;
            let started = Instant::now();
            let outcome = db.run_with(MANY_ROWS, limit(100)).await.expect("lectura");
            assert!(outcome.truncated(), "{}", db.label);
            assert_eq!(outcome.rows(), 100, "{}", db.label);
            println!("{} límite: {:?}", db.label, started.elapsed());
            db.run("INSERT INTO s_lim VALUES (2)").await;
            db.run("COMMIT").await;
            assert_eq!(
                db.first("SELECT count(*) FROM s_lim").await,
                "2",
                "{}",
                db.label
            );
            db.run("DROP TABLE s_lim").await;

            let exact = db
                .run_with("SELECT 1 UNION ALL SELECT 2", limit(2))
                .await
                .expect("justo el límite");
            assert!(!exact.truncated(), "{}: no faltaba ninguna fila", db.label);
        }
    });
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_07_1_live_postgres_returning_over_the_limit_is_saved() {
    let Some(db) = postgres() else { return };
    block_on(async move {
        db.run("DROP TABLE IF EXISTS s_ret").await;
        db.run("CREATE TABLE s_ret (id INT)").await;
        let outcome = db
            .run_with(
                "INSERT INTO s_ret SELECT generate_series(1, 5000) RETURNING id",
                limit(10),
            )
            .await
            .expect("inserción");
        assert!(outcome.truncated());
        assert_eq!(db.first("SELECT count(*) FROM s_ret").await, "5000");
        db.run("DROP TABLE s_ret").await;
    });
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_07_3_live_postgres_errors_carry_the_server_reason() {
    let Some(db) = postgres() else { return };
    block_on(async move {
        let error = db
            .run_with("SELECT nope FROM pg_class", QueryOptions::default())
            .await
            .expect_err("columna desconocida");
        let cause = error.details().get("cause").cloned().unwrap_or_default();
        assert!(cause.contains("\"nope\""), "{cause}");
        assert!(cause.contains("42703"), "{cause}");

        // Varias sentencias que el divisor no vio no se ejecutan por el protocolo simple.
        db.run("DROP TABLE IF EXISTS s_multi").await;
        db.run("CREATE TABLE s_multi (id INT)").await;
        db.run("INSERT INTO s_multi VALUES (1)").await;
        db.run_with(
            r"SELECT 'C:\'; DELETE FROM s_multi; SELECT 'x'",
            QueryOptions::default(),
        )
        .await
        .expect_err("varias sentencias");
        assert_eq!(db.first("SELECT count(*) FROM s_multi").await, "1");
        db.run("DROP TABLE s_multi").await;
    });
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_07_8_live_read_only_does_not_expire() {
    block_on(async {
        for db in every_server() {
            db.run("DROP TABLE IF EXISTS s_ro").await;
            db.run("CREATE TABLE s_ro (id INT)").await;
            db.run("INSERT INTO s_ro VALUES (1)").await;
            let locked = db.locked();
            for _ in 0..5 {
                locked.run("SELECT 1").await;
            }
            // Escrituras que la guardia semántica genérica no ve: las para el motor.
            let hidden = if db.label == "PostgreSQL" {
                "SELECT lo_create(0)"
            } else {
                "/*!50000 DELETE FROM s_ro */"
            };
            if let Ok(statement) = SqlStatement::new(hidden) {
                assert!(!statement.is_write(), "{hidden}");
                locked
                    .run_with(hidden, QueryOptions::default())
                    .await
                    .expect_err("el motor debe rechazarla");
            }
            assert_eq!(
                db.first("SELECT count(*) FROM s_ro").await,
                "1",
                "{}",
                db.label
            );
            db.run("DROP TABLE s_ro").await;
        }
    });
}

/// Una migración y el editor no comparten transacción.
#[test]
#[ignore = "necesita servidores reales"]
fn f_09_3_live_migrations_do_not_join_the_editor_transaction() {
    block_on(async {
        for db in every_server() {
            db.run("DROP TABLE IF EXISTS s_scope").await;
            db.run("CREATE TABLE s_scope (id INT)").await;
            db.run("BEGIN").await;
            db.run("INSERT INTO s_scope VALUES (1)").await;
            let migration = QueryOptions::default().with_session(SessionScope::Migration);
            db.run_with("BEGIN", migration).await.expect("migración");
            db.run_with("COMMIT", migration).await.expect("migración");
            db.run("ROLLBACK").await;
            assert_eq!(
                db.first("SELECT count(*) FROM s_scope").await,
                "0",
                "{}",
                db.label
            );
            db.run("DROP TABLE s_scope").await;
        }
    });
}

/// Quien espera turno puede cancelar sin esperar a la consulta en curso, que sigue.
#[test]
#[ignore = "necesita servidores reales"]
fn f_07_2_live_waiting_for_the_session_can_be_cancelled() {
    block_on(async {
        for db in every_server() {
            let slow = if db.label == "PostgreSQL" {
                "SELECT pg_sleep(2)"
            } else {
                "SELECT SLEEP(2)"
            };
            db.run("SELECT 1").await;
            let token = CancelToken::new();
            let ctx = Ctx::with_cancel(token.clone());
            let waiting = async {
                tokio::time::sleep(Duration::from_millis(200)).await;
                let started = Instant::now();
                let stop = async {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    token.cancel();
                };
                let statement = SqlStatement::new("SELECT 1").expect("SQL");
                let secrets = secrets();
                let query = db.executor.execute(
                    &db.profile,
                    &secrets,
                    &statement,
                    QueryOptions::default(),
                    &ctx,
                );
                let (outcome, ()) = tokio::join!(query, stop);
                (outcome, started.elapsed())
            };
            let (_, (outcome, elapsed)) = tokio::join!(db.run(slow), waiting);
            assert_eq!(outcome.expect_err("cancelada").code(), "query.cancelled");
            assert!(
                elapsed < Duration::from_secs(1),
                "{}: {elapsed:?}",
                db.label
            );
        }
    });
}

/// Una consulta trivial no paga el sondeo de cancelación (antes, 50 ms).
#[test]
#[ignore = "necesita servidores reales"]
fn nfr_01_live_short_queries_do_not_wait_for_the_watcher() {
    block_on(async {
        for db in every_server() {
            db.run("SELECT 1").await;
            let mut samples = Vec::new();
            for _ in 0..20 {
                let started = Instant::now();
                db.run("SELECT 1").await;
                samples.push(started.elapsed());
            }
            samples.sort();
            println!("{} SELECT 1 mediana: {:?}", db.label, samples[10]);
            assert!(
                samples[10] < Duration::from_millis(30),
                "{}: {samples:?}",
                db.label
            );
        }
    });
}

/// `ARKA_LIVE_SSH_KEY=puerto,usuario,clave,known_hosts` con un sshd local y clave sin passphrase.
#[test]
#[ignore = "necesita sshd y un servidor real"]
fn f_01_6_live_ssh_tunnel_keeps_the_transaction_and_reports_its_loss() {
    let (Some(mut db), Ok(ssh)) = (postgres(), std::env::var("ARKA_LIVE_SSH_KEY")) else {
        return;
    };
    let parts: Vec<&str> = ssh.split(',').collect();
    let port: u16 = parts[0].parse().expect("puerto");
    let tunnel = SshTunnel::new(
        "127.0.0.1",
        port,
        parts[1],
        SshAuth::KeyFile(parts[2].to_owned()),
    )
    .expect("túnel");
    let settings = TunnelSettings {
        known_hosts: Some(parts[3].into()),
        askpass: None,
    };
    db.executor = Arc::new(QueryExecutorRouter::new().with_tunnel_settings(settings));
    db.profile = db.profile.with_ssh(Some(tunnel));

    block_on(async move {
        db.run("DROP TABLE IF EXISTS s_ssh").await;
        db.run("CREATE TABLE s_ssh (id INT)").await;
        db.run("BEGIN").await;
        db.run("INSERT INTO s_ssh VALUES (1)").await;
        let outcome = db.run("ROLLBACK").await;
        assert_eq!(outcome.phases()[0].detail(), Some("sesión reutilizada"));
        assert_eq!(db.first("SELECT count(*) FROM s_ssh").await, "0");

        db.run("BEGIN").await;
        db.run("INSERT INTO s_ssh VALUES (2)").await;
        // Solo el `ssh` hijo de este proceso.
        let killed = std::process::Command::new("pkill")
            .args(["-P", &std::process::id().to_string(), "-x", "ssh"])
            .status()
            .expect("pkill");
        assert!(killed.success());
        tokio::time::sleep(Duration::from_millis(300)).await;
        let error = db
            .run_with("INSERT INTO s_ssh VALUES (3)", QueryOptions::default())
            .await
            .expect_err("transacción perdida");
        assert_eq!(error.code(), "query.transaction-lost");
        assert_eq!(db.first("SELECT count(*) FROM s_ssh").await, "0");
        db.run("DROP TABLE s_ssh").await;
    });
}
