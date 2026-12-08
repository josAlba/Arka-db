// SPDX-License-Identifier: GPL-3.0-or-later

//! Prueba contra servidores reales. Cada motor se activa con `ARKA_LIVE_<MOTOR>=puerto`:
//! `cargo test -p arka-db-engines --test live -- --ignored --nocapture`.
//! Usuario `arka`, contraseña `arka-secret` (en InfluxDB, el token `arka-token`).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arka_db_core::catalog::application::CatalogReader;
use arka_db_core::connections::{
    ConnectionId, ConnectionName, ConnectionProfile, ConnectionSecrets, Environment, ServerTarget,
    SshAuth, SshTunnel, TlsMode,
};
use arka_db_core::query::{
    PhaseStatus, QueryExecutor, QueryOptions, QueryOutcome, QueryPhase, SqlStatement,
};
use arka_db_core::query::{QUERY_ROWS, StreamEvent};
use arka_db_core::shared::{CancelToken, Clock, Ctx, EventSink, Timestamp};
use arka_db_engines::tunnel::TunnelSettings;
use arka_db_engines::{CatalogReaderRouter, MySqlQueryExecutor, PostgresQueryExecutor};

struct FixedClock;
impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(1)
    }
}

type Build = fn(
    ConnectionId,
    ConnectionName,
    ServerTarget,
    Environment,
) -> arka_db_core::shared::AppResult<ConnectionProfile>;

fn profile(
    build: Build,
    port: u16,
    database: Option<&str>,
    user: Option<&str>,
) -> ConnectionProfile {
    let target = ServerTarget::new(
        "127.0.0.1",
        port,
        database.map(str::to_owned),
        user.map(str::to_owned),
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

fn password(value: &str) -> ConnectionSecrets {
    ConnectionSecrets {
        password: Some(value.to_owned()),
        ..Default::default()
    }
}

fn router() -> CatalogReaderRouter {
    CatalogReaderRouter::new(Arc::new(FixedClock))
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime")
}

async fn check(label: &str, profile: ConnectionProfile, secret: &str) {
    let snapshot = router()
        .snapshot(&profile, &password(secret))
        .await
        .unwrap_or_else(|error| panic!("{label}: {error:?}"));
    let summary: Vec<String> = snapshot
        .databases()
        .iter()
        .map(|database| {
            let tables = database.schemas().iter().flat_map(|schema| schema.tables());
            let keys: usize = tables.clone().map(|t| t.foreign_keys().len()).sum();
            format!("{}: {} tablas, {keys} FK", database.name(), tables.count())
        })
        .collect();
    println!("{label} {} → {summary:?}", snapshot.server_version());

    let wrong = router()
        .snapshot(&profile, &password("incorrecta"))
        .await
        .expect_err("contraseña incorrecta");
    assert_eq!(
        wrong.message(),
        "Autenticación rechazada",
        "{label}: {wrong:?}"
    );
}

fn port(variable: &str) -> Option<u16> {
    std::env::var(variable).ok()?.parse().ok()
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_01_2_connects_to_every_server_engine() {
    runtime().block_on(async {
        let arka = Some("arka");
        if let Some(p) = port("ARKA_LIVE_MARIADB") {
            check(
                "MariaDB",
                profile(ConnectionProfile::mariadb, p, None, arka),
                "arka-secret",
            )
            .await;
        }
        if let Some(p) = port("ARKA_LIVE_MYSQL") {
            let base = profile(ConnectionProfile::mysql, p, None, arka);
            check("MySQL", base.clone(), "arka-secret").await;
            check("MySQL TLS", base.with_tls(TlsMode::Require), "arka-secret").await;
        }
        if let Some(p) = port("ARKA_LIVE_POSTGRES") {
            let base = profile(ConnectionProfile::postgres, p, Some("shop"), arka);
            check("PostgreSQL", base, "arka-secret").await;
        }
        if let Some(p) = port("ARKA_LIVE_REDIS") {
            check(
                "Redis",
                profile(ConnectionProfile::redis, p, None, None),
                "arka-secret",
            )
            .await;
        }
        if let Some(p) = port("ARKA_LIVE_INFLUXDB") {
            check(
                "InfluxDB",
                profile(ConnectionProfile::influxdb, p, None, None),
                "arka-token",
            )
            .await;
        }
    });
}

/// `ARKA_LIVE_SSH=puerto,usuario,clave,passphrase,known_hosts,askpass` + `ARKA_LIVE_MARIADB`.
fn assert_phase_timeline(outcome: &QueryOutcome) {
    let phases: Vec<QueryPhase> = outcome.phases().iter().map(|phase| phase.phase()).collect();
    for expected in [
        QueryPhase::Connect,
        QueryPhase::Prepare,
        QueryPhase::Send,
        QueryPhase::Execute,
        QueryPhase::FirstRow,
        QueryPhase::Stream,
        QueryPhase::Finish,
    ] {
        assert!(phases.contains(&expected), "falta la fase {expected:?}");
    }

    let prepare = outcome
        .phases()
        .iter()
        .find(|phase| phase.phase() == QueryPhase::Prepare)
        .expect("fase prepare");
    assert_eq!(prepare.status(), PhaseStatus::Skipped);
    assert_eq!(prepare.duration_ms(), None);
    assert!(prepare.detail().is_some());

    let finish = outcome
        .phases()
        .iter()
        .find(|phase| phase.phase() == QueryPhase::Finish)
        .expect("fase finish");
    assert_eq!(finish.status(), PhaseStatus::Done);
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_07_7_live_query_timelines_reach_finish() {
    runtime().block_on(async {
        let secret = password("arka-secret");

        if let Some(p) = port("ARKA_LIVE_POSTGRES") {
            let profile = profile(ConnectionProfile::postgres, p, Some("shop"), Some("arka"));
            let statement = SqlStatement::new("SELECT 1 AS uno").expect("SQL");
            let outcome = PostgresQueryExecutor::new()
                .execute(
                    &profile,
                    &secret,
                    &statement,
                    QueryOptions::default(),
                    &Ctx::new(),
                )
                .await
                .expect("consulta PostgreSQL");
            assert_phase_timeline(&outcome);
        }

        if let Some(p) = port("ARKA_LIVE_MYSQL") {
            let profile = profile(ConnectionProfile::mysql, p, None, Some("arka"));
            let statement = SqlStatement::new("SELECT 1 AS uno").expect("SQL");
            let outcome = MySqlQueryExecutor::new()
                .execute(
                    &profile,
                    &secret,
                    &statement,
                    QueryOptions::default(),
                    &Ctx::new(),
                )
                .await
                .expect("consulta MySQL");
            assert_phase_timeline(&outcome);
        }
    });
}

/// Mide cuándo llega el primer lote y cuántos lotes/filas se emitieron.
struct TimingSink {
    started: Instant,
    first_batch: Mutex<Option<Duration>>,
    batches: AtomicUsize,
    rows: AtomicUsize,
}

impl TimingSink {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            first_batch: Mutex::new(None),
            batches: AtomicUsize::new(0),
            rows: AtomicUsize::new(0),
        }
    }

    fn report(&self, label: &str, total: Duration) {
        let first = *self.first_batch.lock().expect("lock");
        println!(
            "{label}: primer lote {:?}, total {:?}, {} lotes, {} filas",
            first,
            total,
            self.batches.load(Ordering::SeqCst),
            self.rows.load(Ordering::SeqCst),
        );
        assert!(first.is_some(), "{label}: no llegó ningún lote");
    }
}

impl EventSink for TimingSink {
    fn emit(&self, event: StreamEvent) {
        if event.kind == QUERY_ROWS {
            self.first_batch
                .lock()
                .expect("lock")
                .get_or_insert_with(|| self.started.elapsed());
            self.batches.fetch_add(1, Ordering::SeqCst);
            if let Some(rows) = event.payload.get("rows").and_then(|rows| rows.as_array()) {
                self.rows.fetch_add(rows.len(), Ordering::SeqCst);
            }
        }
    }
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_07_1_live_large_results_stream_and_large_sql_executes() {
    runtime().block_on(async {
        let secret = password("arka-secret");

        if let Some(p) = port("ARKA_LIVE_POSTGRES") {
            let profile = profile(ConnectionProfile::postgres, p, Some("shop"), Some("arka"));
            let statement =
                SqlStatement::new("SELECT generate_series(1, 10000) AS n").expect("SQL");
            let sink = Arc::new(TimingSink::new());
            let ctx = Ctx::with_sink(sink.clone());
            let started = Instant::now();
            let outcome = PostgresQueryExecutor::new()
                .execute(
                    &profile,
                    &secret,
                    &statement,
                    QueryOptions::default(),
                    &ctx,
                )
                .await
                .expect("10k PostgreSQL");
            sink.report("PostgreSQL 10k", started.elapsed());
            assert_eq!(outcome.rows(), 10_000);
            assert_eq!(sink.rows.load(Ordering::SeqCst), 10_000);

            let big = format!("SELECT '{}' AS payload", "a".repeat(1_000_000));
            let statement = SqlStatement::new(big).expect("SQL grande");
            let outcome = PostgresQueryExecutor::new()
                .execute(
                    &profile,
                    &secret,
                    &statement,
                    QueryOptions::default(),
                    &Ctx::new(),
                )
                .await
                .expect("1MB PostgreSQL");
            assert_eq!(outcome.rows(), 1);
        }

        if let Some(p) = port("ARKA_LIVE_MYSQL") {
            let profile = profile(ConnectionProfile::mysql, p, None, Some("arka"));
            let statement = SqlStatement::new(
                "SELECT a.TABLE_NAME FROM information_schema.TABLES a \
                 JOIN information_schema.COLUMNS b LIMIT 10000",
            )
            .expect("SQL");
            let sink = Arc::new(TimingSink::new());
            let ctx = Ctx::with_sink(sink.clone());
            let started = Instant::now();
            let outcome = MySqlQueryExecutor::new()
                .execute(
                    &profile,
                    &secret,
                    &statement,
                    QueryOptions::default(),
                    &ctx,
                )
                .await
                .expect("10k MySQL");
            sink.report("MySQL 10k", started.elapsed());
            assert!(outcome.rows() > 0);
            assert_eq!(sink.rows.load(Ordering::SeqCst), outcome.rows() as usize);

            let big = format!("SELECT '{}' AS payload", "a".repeat(1_000_000));
            let statement = SqlStatement::new(big).expect("SQL grande");
            let outcome = MySqlQueryExecutor::new()
                .execute(
                    &profile,
                    &secret,
                    &statement,
                    QueryOptions::default(),
                    &Ctx::new(),
                )
                .await
                .expect("1MB MySQL");
            assert_eq!(outcome.rows(), 1);
        }
    });
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_07_2_live_cancellation_stops_a_long_query() {
    runtime().block_on(async {
        let secret = password("arka-secret");

        if let Some(p) = port("ARKA_LIVE_POSTGRES") {
            let profile = profile(ConnectionProfile::postgres, p, Some("shop"), Some("arka"));
            let statement = SqlStatement::new("SELECT pg_sleep(10)").expect("SQL");
            let cancel = CancelToken::new();
            let ctx = Ctx::with_cancel(cancel.clone());
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(150)).await;
                cancel.cancel();
            });
            let started = Instant::now();
            let outcome = PostgresQueryExecutor::new()
                .execute(
                    &profile,
                    &secret,
                    &statement,
                    QueryOptions::default(),
                    &ctx,
                )
                .await;
            let elapsed = started.elapsed();
            println!("PostgreSQL cancelación: {elapsed:?}");
            assert!(
                elapsed < Duration::from_secs(2),
                "cancelación PostgreSQL lenta: {elapsed:?}"
            );
            match outcome {
                Ok(outcome) => assert!(outcome.cancelled(), "no se marcó cancelada"),
                Err(error) => assert!(
                    error.code().contains("cancel") || error.code() == "pg.query-failed",
                    "código inesperado: {}",
                    error.code()
                ),
            }
        }

        if let Some(p) = port("ARKA_LIVE_MYSQL") {
            let profile = profile(ConnectionProfile::mysql, p, None, Some("arka"));
            let statement = SqlStatement::new("SELECT SLEEP(10)").expect("SQL");
            let cancel = CancelToken::new();
            let ctx = Ctx::with_cancel(cancel.clone());
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(150)).await;
                cancel.cancel();
            });
            let started = Instant::now();
            let outcome = MySqlQueryExecutor::new()
                .execute(
                    &profile,
                    &secret,
                    &statement,
                    QueryOptions::default(),
                    &ctx,
                )
                .await;
            let elapsed = started.elapsed();
            println!("MySQL cancelación: {elapsed:?}");
            assert!(
                elapsed < Duration::from_secs(2),
                "cancelación MySQL lenta: {elapsed:?}"
            );
            match outcome {
                Ok(outcome) => assert!(outcome.cancelled(), "no se marcó cancelada"),
                Err(error) => assert!(
                    error.code().contains("cancel") || error.code() == "mysql.query-failed",
                    "código inesperado: {}",
                    error.code()
                ),
            }
        }
    });
}

#[test]
#[ignore = "necesita sshd y un servidor real"]
fn f_01_6_connects_through_an_ssh_tunnel_with_a_passphrase() {
    let (Some(db), Ok(ssh)) = (port("ARKA_LIVE_MARIADB"), std::env::var("ARKA_LIVE_SSH")) else {
        return;
    };
    let parts: Vec<&str> = ssh.split(',').collect();
    let tunnel = SshTunnel::new(
        "127.0.0.1",
        parts[0].parse().expect("puerto ssh"),
        parts[1],
        SshAuth::KeyFile(parts[2].to_owned()),
    )
    .expect("túnel");
    let reader = router().with_tunnel_settings(TunnelSettings {
        known_hosts: Some(parts[4].into()),
        askpass: Some(parts[5].into()),
    });
    let profile =
        profile(ConnectionProfile::mariadb, db, None, Some("arka")).with_ssh(Some(tunnel));
    let secrets = ConnectionSecrets {
        ssh_passphrase: Some(parts[3].to_owned()),
        ..password("arka-secret")
    };

    runtime().block_on(async {
        let snapshot = reader
            .snapshot(&profile, &secrets)
            .await
            .expect("por túnel");
        println!("túnel SSH → MariaDB {}", snapshot.server_version());

        let wrong = ConnectionSecrets {
            ssh_passphrase: Some("mala".to_owned()),
            ..secrets
        };
        let error = reader
            .snapshot(&profile, &wrong)
            .await
            .expect_err("passphrase");
        assert_eq!(error.code(), "ssh.tunnel-failed");
    });
}
