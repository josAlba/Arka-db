// SPDX-License-Identifier: GPL-3.0-or-later

//! Prueba contra servidores reales. Cada motor se activa con `ARKA_LIVE_<MOTOR>=puerto`:
//! `cargo test -p arka-db-engines --test live -- --ignored --nocapture`.
//! Usuario `arka`, contraseña `arka-secret` (en InfluxDB, el token `arka-token`).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arka_db_core::advisor::{FindingKind, OptimizationRules};
use arka_db_core::catalog::application::CatalogReader;
use arka_db_core::connections::{
    ConnectionId, ConnectionName, ConnectionProfile, ConnectionSecrets, Environment,
    ReadOnlyPolicy, ServerTarget, SqlitePath, SshAuth, SshTunnel, TlsMode,
};
use arka_db_core::data::{
    CellEdit, DataApplyRequest, DataReader, DataWriter, PageRequest, RowPatch,
};
use arka_db_core::health::{
    HealthReader, HealthStatus, QueryStatOrder, QueryStatPage, QueryStatsFilter, QueryStatsReader,
};
use arka_db_core::keyvalue::application::{KeyValueReader, RedisCommandExecutor};
use arka_db_core::keyvalue::domain::{KeyKind, KeyScan, KeyValue, RedisCommand};
use arka_db_core::query::{
    CellValue, PhaseStatus, QueryExecutor, QueryOptions, QueryOutcome, QueryPhase, SqlStatement,
};
use arka_db_core::query::{StreamEvent, QUERY_PHASE, QUERY_ROWS};
use arka_db_core::shared::{CancelToken, Clock, Ctx, EventSink, Timestamp};
use arka_db_engines::tunnel::TunnelSettings;
use arka_db_engines::{
    CatalogReaderRouter, DataRouter, HealthRouter, KeyValueRouter, MySqlQueryExecutor,
    PostgresQueryExecutor,
};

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
        .snapshot(&profile, &password(secret), &Ctx::new())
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
        .snapshot(&profile, &password("incorrecta"), &Ctx::new())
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
fn assert_phase_timeline(outcome: &QueryOutcome, prepare_status: PhaseStatus) {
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
    assert_eq!(prepare.status(), prepare_status);
    assert_eq!(
        prepare.duration_ms().is_some(),
        prepare_status != PhaseStatus::Skipped
    );
    assert!(prepare.detail().is_some());

    let finish = outcome
        .phases()
        .iter()
        .find(|phase| phase.phase() == QueryPhase::Finish)
        .expect("fase finish");
    assert_eq!(finish.status(), PhaseStatus::Done);
}

fn assert_session_reused(label: &str, first: &QueryOutcome, second: &QueryOutcome) {
    let first_connect = first
        .phases()
        .iter()
        .find(|phase| phase.phase() == QueryPhase::Connect)
        .expect("fase connect");
    let second_connect = second
        .phases()
        .iter()
        .find(|phase| phase.phase() == QueryPhase::Connect)
        .expect("fase connect");
    println!(
        "{label} connect: primera {:?} ({:?}), segunda {:?} ({:?})",
        first_connect.detail(),
        first_connect.duration_ms(),
        second_connect.detail(),
        second_connect.duration_ms(),
    );

    assert!(
        first_connect
            .detail()
            .is_some_and(|detail| detail.starts_with("nueva sesión")),
        "{label}: la primera consulta debe abrir sesión: {first_connect:?}"
    );
    assert_eq!(
        second_connect.detail(),
        Some("sesión reutilizada"),
        "{label}: la segunda consulta debe reutilizar la sesión"
    );
    assert_eq!(second_connect.status(), PhaseStatus::Done);
    assert!(
        second_connect.duration_ms().unwrap_or(u64::MAX) < 50,
        "{label}: reutilizar no debe pagar apertura: {second_connect:?}"
    );

    let total = |outcome: &QueryOutcome| {
        outcome
            .phases()
            .iter()
            .filter_map(|phase| phase.duration_ms())
            .sum::<u64>()
    };
    let first_total = total(first);
    let second_total = total(second);
    println!("{label}: total nueva {first_total} ms, reutilizada {second_total} ms");
    assert!(
        second_total <= first_total + 100,
        "{label}: el total no es estable ({first_total} ms → {second_total} ms)"
    );
}

/// Sink que reenvía los eventos de fase para saber cuándo la consulta lenta ya tiene el gate.
struct PhaseSignalSink {
    sender: tokio::sync::mpsc::UnboundedSender<StreamEvent>,
}

impl EventSink for PhaseSignalSink {
    fn emit(&self, event: StreamEvent) {
        let _ = self.sender.send(event);
    }
}

#[test]
#[ignore = "necesita servidores reales"]
fn nfr_15_live_cancellation_does_not_reach_a_concurrent_query() {
    let Some(postgres_port) = port("ARKA_LIVE_POSTGRES") else {
        return;
    };
    runtime().block_on(async {
        let executor = Arc::new(PostgresQueryExecutor::new());
        let profile = profile(
            ConnectionProfile::postgres,
            postgres_port,
            Some("shop"),
            Some("arka"),
        );
        let secret = password("arka-secret");

        let slow_token = CancelToken::new();
        let (sender, mut events) = tokio::sync::mpsc::unbounded_channel();
        let slow_ctx =
            Ctx::with_cancel_and_sink(slow_token.clone(), Arc::new(PhaseSignalSink { sender }));
        let slow_statement = SqlStatement::new("SELECT pg_sleep(2)").expect("SQL");
        let slow = tokio::spawn({
            let executor = Arc::clone(&executor);
            let profile = profile.clone();
            let secret = secret.clone();
            async move {
                executor
                    .execute(
                        &profile,
                        &secret,
                        &slow_statement,
                        QueryOptions::default(),
                        &slow_ctx,
                    )
                    .await
            }
        });

        // La fase `send` en ejecución prueba que la consulta lenta ya tiene el gate de la sesión.
        loop {
            let event = tokio::time::timeout(Duration::from_secs(5), events.recv())
                .await
                .expect("la consulta lenta no arrancó")
                .expect("canal de eventos cerrado");
            if event.kind == QUERY_PHASE
                && event.payload.get("phase").and_then(|value| value.as_str()) == Some("send")
                && event.payload.get("status").and_then(|value| value.as_str()) == Some("running")
            {
                break;
            }
        }

        // La segunda consulta usa el mismo perfil y la misma sesión cacheada.
        let fast_statement = SqlStatement::new("SELECT 1 AS uno").expect("SQL");
        let fast_started = Instant::now();
        let fast = tokio::spawn({
            let executor = Arc::clone(&executor);
            let profile = profile.clone();
            let secret = secret.clone();
            async move {
                executor
                    .execute(
                        &profile,
                        &secret,
                        &fast_statement,
                        QueryOptions::default(),
                        &Ctx::new(),
                    )
                    .await
            }
        });

        // Si el gate no serializara, `SELECT 1` terminaría antes de este instante.
        tokio::time::sleep(Duration::from_millis(300)).await;
        slow_token.cancel();

        let fast_outcome = fast.await.expect("tarea rápida");
        let fast_elapsed = fast_started.elapsed();
        let slow_outcome = slow.await.expect("tarea lenta");

        match slow_outcome {
            Ok(outcome) => assert!(outcome.cancelled(), "la consulta lenta debía cancelarse"),
            Err(error) => assert!(
                error.code().contains("cancel")
                    || error.code() == "pg.query-failed"
                    || error.code() == "pg.connection-failed",
                "código inesperado al cancelar: {}",
                error.code()
            ),
        }

        let fast_outcome = fast_outcome.expect("la consulta concurrente no debe fallar");
        assert!(
            !fast_outcome.cancelled(),
            "la cancelación de otra consulta no debe tocar la segunda"
        );
        assert_eq!(fast_outcome.rows(), 1);
        assert!(
            fast_elapsed >= Duration::from_millis(250),
            "la segunda consulta no esperó al gate: {fast_elapsed:?}"
        );
        println!(
            "cancelación aislada: SELECT 1 esperó {fast_elapsed:?} al gate y devolvió {} fila",
            fast_outcome.rows()
        );
    });
}

#[test]
#[ignore = "necesita servidores reales"]
fn nfr_15_live_repeated_queries_reuse_the_session() {
    runtime().block_on(async {
        let secret = password("arka-secret");

        if let Some(p) = port("ARKA_LIVE_POSTGRES") {
            let executor = PostgresQueryExecutor::new();
            let profile = profile(ConnectionProfile::postgres, p, Some("shop"), Some("arka"));
            let statement = SqlStatement::new("SELECT 1 AS uno").expect("SQL");
            let first = executor
                .execute(
                    &profile,
                    &secret,
                    &statement,
                    QueryOptions::default(),
                    &Ctx::new(),
                )
                .await
                .expect("consulta PostgreSQL nueva");
            let second = executor
                .execute(
                    &profile,
                    &secret,
                    &statement,
                    QueryOptions::default(),
                    &Ctx::new(),
                )
                .await
                .expect("consulta PostgreSQL reutilizada");
            assert_session_reused("PostgreSQL", &first, &second);
        }

        if let Some(p) = port("ARKA_LIVE_MYSQL") {
            let executor = MySqlQueryExecutor::new();
            let profile = profile(ConnectionProfile::mysql, p, None, Some("arka"));
            let statement = SqlStatement::new("SELECT 1 AS uno").expect("SQL");
            let first = executor
                .execute(
                    &profile,
                    &secret,
                    &statement,
                    QueryOptions::default(),
                    &Ctx::new(),
                )
                .await
                .expect("consulta MySQL nueva");
            let second = executor
                .execute(
                    &profile,
                    &secret,
                    &statement,
                    QueryOptions::default(),
                    &Ctx::new(),
                )
                .await
                .expect("consulta MySQL reutilizada");
            assert_session_reused("MySQL", &first, &second);
        }
    });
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
            // PostgreSQL describe la sentencia para conocer los tipos reales (#57).
            assert_phase_timeline(&outcome, PhaseStatus::Done);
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
            assert_phase_timeline(&outcome, PhaseStatus::Skipped);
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
                .execute(&profile, &secret, &statement, QueryOptions::default(), &ctx)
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
                .execute(&profile, &secret, &statement, QueryOptions::default(), &ctx)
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

/// #46 · El timeout de sentencia corta la consulta con `query.timeout` en PostgreSQL y MySQL.
#[test]
#[ignore = "necesita servidores reales"]
fn f_07_2_live_statement_timeout_cancels_with_a_stable_error() {
    runtime().block_on(async {
        let secret = password("arka-secret");
        let options = QueryOptions::default().with_statement_timeout_ms(200);

        if let Some(p) = port("ARKA_LIVE_POSTGRES") {
            let profile = profile(ConnectionProfile::postgres, p, Some("shop"), Some("arka"));
            let executor = PostgresQueryExecutor::new();
            let statement = SqlStatement::new("SELECT pg_sleep(10)").expect("SQL");
            let started = Instant::now();
            let error = executor
                .execute(&profile, &secret, &statement, options, &Ctx::new())
                .await
                .expect_err("timeout PostgreSQL");
            assert_eq!(error.code(), "query.timeout");
            assert!(started.elapsed() < Duration::from_secs(3));
            let next = SqlStatement::new("SELECT 1").expect("SQL");
            executor
                .execute(&profile, &secret, &next, options, &Ctx::new())
                .await
                .expect("la sesión PostgreSQL sigue usable");
        }

        if let Some(p) = port("ARKA_LIVE_MYSQL") {
            let profile = profile(ConnectionProfile::mysql, p, None, Some("arka"));
            let executor = MySqlQueryExecutor::new();
            let statement = SqlStatement::new("SELECT SLEEP(10)").expect("SQL");
            let started = Instant::now();
            let error = executor
                .execute(&profile, &secret, &statement, options, &Ctx::new())
                .await
                .expect_err("timeout MySQL");
            assert_eq!(error.code(), "query.timeout");
            assert!(started.elapsed() < Duration::from_secs(3));
            let next = SqlStatement::new("SELECT 1").expect("SQL");
            executor
                .execute(&profile, &secret, &next, options, &Ctx::new())
                .await
                .expect("la sesión MySQL sigue usable");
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
                .execute(&profile, &secret, &statement, QueryOptions::default(), &ctx)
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
                .execute(&profile, &secret, &statement, QueryOptions::default(), &ctx)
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

/// Captura el primer valor de cada lote de filas para comprobar variables del motor.
#[derive(Default)]
struct ValueSink {
    values: Mutex<Vec<serde_json::Value>>,
}

impl EventSink for ValueSink {
    fn emit(&self, event: StreamEvent) {
        if event.kind != QUERY_ROWS {
            return;
        }
        if let Some(rows) = event.payload.get("rows").and_then(|rows| rows.as_array()) {
            if let Some(value) = rows
                .first()
                .and_then(|row| row.as_array())
                .and_then(|cells| cells.first())
                .and_then(|cell| cell.get("value"))
            {
                self.values.lock().expect("lock").push(value.clone());
            }
        }
    }
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_07_8_live_locked_postgres_sessions_open_read_only() {
    let Some(p) = port("ARKA_LIVE_POSTGRES") else {
        return;
    };
    runtime().block_on(async {
        let profile = profile(ConnectionProfile::postgres, p, Some("shop"), Some("arka"))
            .with_read_only(ReadOnlyPolicy::Locked);
        let secret = password("arka-secret");
        let executor = PostgresQueryExecutor::new();

        let sink = Arc::new(ValueSink::default());
        let ctx = Ctx::with_sink(sink.clone());
        let statement =
            SqlStatement::new("SHOW default_transaction_read_only").expect("SQL");
        executor
            .execute(&profile, &secret, &statement, QueryOptions::default(), &ctx)
            .await
            .expect("SHOW en solo lectura");

        let values = sink.values.lock().expect("lock").clone();
        assert!(
            values.iter().any(|value| value.as_str() == Some("on")),
            "la sesión PostgreSQL debe abrir con default_transaction_read_only=on: {values:?}"
        );

        // `lo_create` no está en la lista semántica de escrituras: si falla, es el motor.
        let statement = SqlStatement::new("SELECT lo_create(0)").expect("SQL");
        assert!(
            !statement.is_write(),
            "el caso debe saltarse la comprobación semántica"
        );
        let error = executor
            .execute(&profile, &secret, &statement, QueryOptions::default(), &Ctx::new())
            .await
            .expect_err("la transacción de solo lectura rechaza crear un objeto");
        assert_ne!(
            error.code(),
            "query.read-only",
            "el rechazo debe venir del motor, no de la guardia semántica: {error:?}"
        );
        println!(
            "PostgreSQL locked: default_transaction_read_only=on; lo_create rechazado por el motor ({})",
            error.code()
        );
    });
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_07_8_live_locked_mysql_sessions_open_read_only() {
    let Some(p) = port("ARKA_LIVE_MYSQL") else {
        return;
    };
    runtime().block_on(async {
        let profile = profile(ConnectionProfile::mysql, p, None, Some("arka"))
            .with_read_only(ReadOnlyPolicy::Locked);
        let secret = password("arka-secret");
        let executor = MySqlQueryExecutor::new();

        let sink = Arc::new(ValueSink::default());
        let ctx = Ctx::with_sink(sink.clone());
        let statement =
            SqlStatement::new("SELECT @@session.transaction_read_only AS ro").expect("SQL");
        executor
            .execute(&profile, &secret, &statement, QueryOptions::default(), &ctx)
            .await
            .expect("SELECT en solo lectura");

        let values = sink.values.lock().expect("lock").clone();
        assert!(
            values
                .iter()
                .any(|value| value.as_i64() == Some(1) || value.as_str() == Some("1")),
            "la sesión MySQL debe abrir con transaction_read_only=1: {values:?}"
        );

        // La guardia semántica también rechaza `INSERT`; el motor es la última línea.
        let statement = SqlStatement::new("INSERT INTO mysql.user VALUES ()").expect("SQL");
        let error = executor
            .execute(
                &profile,
                &secret,
                &statement,
                QueryOptions::default(),
                &Ctx::new(),
            )
            .await
            .expect_err("INSERT rechazado");
        assert_eq!(error.code(), "query.read-only");
        println!(
            "MySQL locked: session.transaction_read_only=1; INSERT rechazado ({})",
            error.code()
        );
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
            .snapshot(&profile, &secrets, &Ctx::new())
            .await
            .expect("por túnel");
        println!("túnel SSH → MariaDB {}", snapshot.server_version());

        let wrong = ConnectionSecrets {
            ssh_passphrase: Some("mala".to_owned()),
            ..secrets
        };
        let error = reader
            .snapshot(&profile, &wrong, &Ctx::new())
            .await
            .expect_err("passphrase");
        assert_eq!(error.code(), "ssh.tunnel-failed");
    });
}

fn health_router() -> HealthRouter {
    HealthRouter::new(Arc::new(FixedClock))
}

fn sqlite_profile(path: &str) -> ConnectionProfile {
    ConnectionProfile::sqlite(
        ConnectionId::new("live-sqlite").expect("id"),
        ConnectionName::new("live-sqlite").expect("nombre"),
        SqlitePath::new(path).expect("ruta"),
        Environment::Dev,
    )
    .expect("perfil SQLite")
}

fn assert_health_contract(label: &str, snapshot: &arka_db_core::health::HealthSnapshot) {
    assert_eq!(snapshot.status(), HealthStatus::Online, "{label}");
    assert!(!snapshot.server_version().is_empty(), "{label}: versión");
    assert!(
        snapshot.latency_ms() < 30_000,
        "{label}: latencia {} ms",
        snapshot.latency_ms()
    );
    println!(
        "{label} health: versión {}, uptime {:?}, conexiones {}/{}, activas {}, tamaños {}, locks {}, gaps {:?}",
        snapshot.server_version(),
        snapshot.uptime_seconds(),
        snapshot.connections().current(),
        snapshot.connections().max(),
        snapshot.activity().active(),
        snapshot.sizes().len(),
        snapshot.locks().len(),
        snapshot
            .unavailable()
            .iter()
            .map(|gap| gap.metric())
            .collect::<Vec<_>>()
    );
}

async fn check_health(label: &str, profile: ConnectionProfile, secret: &str) {
    let snapshot = health_router()
        .snapshot(&profile, &password(secret), &Ctx::new())
        .await
        .unwrap_or_else(|error| panic!("{label}: {error:?}"));
    assert_health_contract(label, &snapshot);
}

async fn check_query_stats(label: &str, profile: ConnectionProfile, secret: &str) {
    let filter = QueryStatsFilter::new(15, QueryStatOrder::Slowest, 10, 0);
    match health_router()
        .page(&profile, &password(secret), &filter, &Ctx::new())
        .await
    {
        Ok(page) => {
            assert!(
                page.total() >= page.items().len() as u64,
                "{label}: total incoherente"
            );
            for item in page.items() {
                assert!(
                    !item.sql_redacted().contains("arka-secret"),
                    "{label}: el SQL filtrado contiene un secreto"
                );
            }
            println!(
                "{label} queries: {} de {} (fuente {:?})",
                page.items().len(),
                page.total(),
                page.items().first().map(|item| item.source())
            );
        }
        Err(error) => {
            assert_eq!(error.code(), "health.unavailable", "{label}: {error:?}");
            assert!(
                error.details().contains_key("reason"),
                "{label}: falta el motivo"
            );
            println!(
                "{label} queries no disponible: {} ({:?})",
                error.message(),
                error.details().get("reason")
            );
        }
    }
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_15_1_live_health_snapshots_for_every_engine() {
    runtime().block_on(async {
        if let Some(p) = port("ARKA_LIVE_POSTGRES") {
            let base = profile(ConnectionProfile::postgres, p, Some("shop"), Some("arka"));
            check_health("PostgreSQL", base.clone(), "arka-secret").await;
            check_health(
                "PostgreSQL locked",
                base.with_read_only(ReadOnlyPolicy::Locked),
                "arka-secret",
            )
            .await;
        }
        if let Some(p) = port("ARKA_LIVE_MYSQL") {
            check_health(
                "MySQL",
                profile(ConnectionProfile::mysql, p, Some("shop"), Some("arka")),
                "arka-secret",
            )
            .await;
        }
        if let Some(p) = port("ARKA_LIVE_MARIADB") {
            check_health(
                "MariaDB",
                profile(ConnectionProfile::mariadb, p, Some("shop"), Some("arka")),
                "arka-secret",
            )
            .await;
        }
        if let Some(p) = port("ARKA_LIVE_REDIS") {
            check_health(
                "Redis",
                profile(ConnectionProfile::redis, p, None, None),
                "arka-secret",
            )
            .await;
        }

        let directory = tempfile::tempdir().expect("dir SQLite");
        let path = directory.path().join("health.db");
        let connection = rusqlite::Connection::open(&path).expect("abrir SQLite");
        connection
            .execute_batch(
                "CREATE TABLE orders (id INTEGER PRIMARY KEY, total INTEGER);
                 INSERT INTO orders (total) VALUES (10), (20), (30);",
            )
            .expect("crear SQLite");
        let snapshot = health_router()
            .snapshot(
                &sqlite_profile(path.to_str().expect("ruta")),
                &ConnectionSecrets::default(),
                &Ctx::new(),
            )
            .await
            .expect("snapshot SQLite");
        assert_health_contract("SQLite", &snapshot);
        assert!(
            snapshot
                .unavailable()
                .iter()
                .any(|gap| gap.metric() == "locks"),
            "SQLite debe declarar los locks como no disponibles"
        );
    });
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_15_2_live_query_stats_and_sqlite_unavailable() {
    runtime().block_on(async {
        if let Some(p) = port("ARKA_LIVE_POSTGRES") {
            check_query_stats(
                "PostgreSQL",
                profile(ConnectionProfile::postgres, p, Some("shop"), Some("arka")),
                "arka-secret",
            )
            .await;
        }
        if let Some(p) = port("ARKA_LIVE_MYSQL") {
            check_query_stats(
                "MySQL",
                profile(ConnectionProfile::mysql, p, None, Some("arka")),
                "arka-secret",
            )
            .await;
        }
        if let Some(p) = port("ARKA_LIVE_MARIADB") {
            check_query_stats(
                "MariaDB",
                profile(ConnectionProfile::mariadb, p, None, Some("arka")),
                "arka-secret",
            )
            .await;
        }
        if let Some(p) = port("ARKA_LIVE_REDIS") {
            check_query_stats(
                "Redis",
                profile(ConnectionProfile::redis, p, None, None),
                "arka-secret",
            )
            .await;
        }

        let directory = tempfile::tempdir().expect("dir SQLite");
        let path = directory.path().join("health.db");
        let profile = sqlite_profile(path.to_str().expect("ruta"));
        let error = health_router()
            .page(
                &profile,
                &ConnectionSecrets::default(),
                &QueryStatsFilter::new(0, QueryStatOrder::Recent, 10, 0),
                &Ctx::new(),
            )
            .await
            .expect_err("SQLite no tiene consultas de motor");
        assert_eq!(error.code(), "health.unavailable");
        assert_eq!(
            error.details().get("reason").map(String::as_str),
            Some("unsupported")
        );
    });
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_15_1_live_health_cancellation_is_cooperative() {
    let Some(p) = port("ARKA_LIVE_POSTGRES") else {
        return;
    };
    runtime().block_on(async {
        let profile = profile(ConnectionProfile::postgres, p, Some("shop"), Some("arka"));
        let cancel = CancelToken::new();
        cancel.cancel();
        let error = health_router()
            .snapshot(
                &profile,
                &password("arka-secret"),
                &Ctx::with_cancel(cancel),
            )
            .await
            .expect_err("la lectura ya estaba cancelada");
        assert_eq!(error.code(), "health.cancelled");
    });
}

/// Crea una tabla sin PK, ejecuta el asesor sobre el catálogo real y limpia al terminar.
async fn advisor_findings_for(
    executor: &dyn QueryExecutor,
    profile: &ConnectionProfile,
    secret: &ConnectionSecrets,
    database: &str,
) -> Vec<arka_db_core::advisor::OptimizationFinding> {
    let ctx = Ctx::new();
    let drop_sql = SqlStatement::new("DROP TABLE IF EXISTS arka_advisor_fixture").expect("SQL");
    executor
        .execute(profile, secret, &drop_sql, QueryOptions::default(), &ctx)
        .await
        .expect("limpiar fixture previo");

    let create_sql =
        SqlStatement::new("CREATE TABLE arka_advisor_fixture (customer_id integer, note text)")
            .expect("SQL");
    executor
        .execute(profile, secret, &create_sql, QueryOptions::default(), &ctx)
        .await
        .expect("crear fixture");

    let catalog = router()
        .snapshot(profile, secret, &Ctx::new())
        .await
        .expect("catálogo real");
    let target = catalog
        .databases()
        .iter()
        .find(|candidate| candidate.name() == database)
        .unwrap_or_else(|| panic!("falta la base {database} en el catálogo"));
    let snapshot = health_router()
        .snapshot(profile, secret, &ctx)
        .await
        .expect("salud real");
    let findings = OptimizationRules::evaluate(&snapshot, &QueryStatPage::empty(), target);

    let cleanup_sql = SqlStatement::new("DROP TABLE IF EXISTS arka_advisor_fixture").expect("SQL");
    executor
        .execute(profile, secret, &cleanup_sql, QueryOptions::default(), &ctx)
        .await
        .expect("limpiar fixture");

    findings
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_21_2_live_postgres_advisor_reports_a_table_without_primary_key() {
    let Some(p) = port("ARKA_LIVE_POSTGRES") else {
        return;
    };
    runtime().block_on(async {
        let profile = profile(ConnectionProfile::postgres, p, Some("shop"), Some("arka"));
        let findings = advisor_findings_for(
            &PostgresQueryExecutor::new(),
            &profile,
            &password("arka-secret"),
            "shop",
        )
        .await;
        assert!(
            findings
                .iter()
                .any(|finding| finding.kind() == FindingKind::MissingPrimaryKey),
            "falta el hallazgo de tabla sin PK: {findings:?}"
        );
    });
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_21_2_live_mysql_advisor_reports_a_table_without_primary_key() {
    let Some(p) = port("ARKA_LIVE_MYSQL") else {
        return;
    };
    runtime().block_on(async {
        let profile = profile(ConnectionProfile::mysql, p, Some("shop"), Some("arka"));
        let findings = advisor_findings_for(
            &MySqlQueryExecutor::new(),
            &profile,
            &password("arka-secret"),
            "shop",
        )
        .await;
        assert!(
            findings
                .iter()
                .any(|finding| finding.kind() == FindingKind::MissingPrimaryKey),
            "falta el hallazgo de tabla sin PK: {findings:?}"
        );
    });
}

/// F-10.1/F-10.2/F-10.3: keyspace real, inspector por tipo y consola con guardias.
#[test]
#[ignore = "necesita servidores reales"]
fn f_10_1_2_3_live_redis_keyspace_inspector_and_console() {
    let Some(p) = port("ARKA_LIVE_REDIS") else {
        return;
    };
    runtime().block_on(async {
        let profile = profile(ConnectionProfile::redis, p, None, None);
        let secret = password("arka-secret");
        let router = KeyValueRouter::new();
        let ctx = Ctx::new();
        let command = |text: &str| RedisCommand::parse(text).expect("comando válido");
        let cleanup = "DEL arka:test:string arka:test:hash arka:test:list \
                       arka:test:set arka:test:zset arka:test:stream arka:test:missing";

        router
            .run(&profile, &secret, &command(cleanup), false, &ctx)
            .await
            .expect("limpieza previa");

        // Consola: PING y SET/GET.
        let pong = router
            .run(&profile, &secret, &command("PING"), false, &ctx)
            .await
            .expect("PING");
        assert_eq!(pong, "PONG");

        router
            .run(
                &profile,
                &secret,
                &command("SET arka:test:string hola"),
                false,
                &ctx,
            )
            .await
            .expect("SET");

        let string = router
            .key(&profile, &secret, "arka:test:string", &ctx)
            .await
            .expect("inspector string");
        assert_eq!(string.key().kind(), KeyKind::String);
        assert_eq!(string.value(), &KeyValue::String("hola".to_owned()));

        // TTL real en milisegundos.
        router
            .run(
                &profile,
                &secret,
                &command("EXPIRE arka:test:string 120"),
                false,
                &ctx,
            )
            .await
            .expect("EXPIRE");
        let expiring = router
            .key(&profile, &secret, "arka:test:string", &ctx)
            .await
            .expect("inspector con TTL");
        let ttl = expiring.key().ttl_ms().expect("TTL presente");
        assert!((1..=120_000).contains(&ttl), "TTL inesperado: {ttl}");

        // Hash, list, set, zset y stream.
        router
            .run(
                &profile,
                &secret,
                &command("HSET arka:test:hash name Arka version 1"),
                false,
                &ctx,
            )
            .await
            .expect("HSET");
        let hash = router
            .key(&profile, &secret, "arka:test:hash", &ctx)
            .await
            .expect("inspector hash");
        let KeyValue::Hash(fields) = hash.value() else {
            panic!("se esperaba un hash: {:?}", hash.value());
        };
        assert_eq!(fields.len(), 2);
        assert!(fields.iter().any(|field| field.field() == "name"));

        router
            .run(
                &profile,
                &secret,
                &command("RPUSH arka:test:list a b c"),
                false,
                &ctx,
            )
            .await
            .expect("RPUSH");
        let list = router
            .key(&profile, &secret, "arka:test:list", &ctx)
            .await
            .expect("inspector list");
        let KeyValue::List(items) = list.value() else {
            panic!("se esperaba una lista: {:?}", list.value());
        };
        assert_eq!(items, &["a".to_owned(), "b".to_owned(), "c".to_owned()]);

        router
            .run(
                &profile,
                &secret,
                &command("SADD arka:test:set x y"),
                false,
                &ctx,
            )
            .await
            .expect("SADD");
        let set = router
            .key(&profile, &secret, "arka:test:set", &ctx)
            .await
            .expect("inspector set");
        let KeyValue::Set(members) = set.value() else {
            panic!("se esperaba un set: {:?}", set.value());
        };
        assert_eq!(members.len(), 2);

        router
            .run(
                &profile,
                &secret,
                &command("ZADD arka:test:zset 1.5 alice 2 bob"),
                false,
                &ctx,
            )
            .await
            .expect("ZADD");
        let zset = router
            .key(&profile, &secret, "arka:test:zset", &ctx)
            .await
            .expect("inspector zset");
        let KeyValue::ZSet(scores) = zset.value() else {
            panic!("se esperaba un zset: {:?}", zset.value());
        };
        assert_eq!(scores.len(), 2);
        assert!(scores.iter().any(|score| score.member() == "alice"));

        router
            .run(
                &profile,
                &secret,
                &command("XADD arka:test:stream * kind click"),
                false,
                &ctx,
            )
            .await
            .expect("XADD");
        let stream = router
            .key(&profile, &secret, "arka:test:stream", &ctx)
            .await
            .expect("inspector stream");
        let KeyValue::Stream(entries) = stream.value() else {
            panic!("se esperaba un stream: {:?}", stream.value());
        };
        assert!(!entries.is_empty());
        assert!(entries[0]
            .fields()
            .iter()
            .any(|field| field.field() == "kind"));

        // SCAN por cursor con patrón, nunca KEYS *.
        let scan = KeyScan::new(0, Some("arka:test:*".to_owned()), 100);
        let page = router
            .scan(&profile, &secret, &scan, &ctx)
            .await
            .expect("SCAN");
        assert!(page.scanned() > 0);
        let names: Vec<&str> = page.keys().iter().map(|key| key.name()).collect();
        for expected in [
            "arka:test:string",
            "arka:test:hash",
            "arka:test:list",
            "arka:test:set",
            "arka:test:zset",
            "arka:test:stream",
        ] {
            assert!(
                names.contains(&expected),
                "SCAN no devolvió {expected}: {names:?}"
            );
        }
        let string_key = page
            .keys()
            .iter()
            .find(|key| key.name() == "arka:test:string")
            .expect("clave string");
        assert_eq!(string_key.kind(), KeyKind::String);
        assert!(string_key.size_bytes().is_some());

        // Solo lectura: la escritura se bloquea antes de tocar el servidor.
        let locked = profile.clone().with_read_only(ReadOnlyPolicy::Locked);
        let error = router
            .run(
                &locked,
                &secret,
                &command("SET arka:test:locked 1"),
                false,
                &ctx,
            )
            .await
            .expect_err("perfil bloqueado");
        assert_eq!(error.code(), "redis.read-only");
        assert!(
            router
                .run(
                    &locked,
                    &secret,
                    &command("GET arka:test:string"),
                    false,
                    &ctx
                )
                .await
                .is_ok(),
            "solo lectura permite leer"
        );

        // Destructivo sin confirmación: rechazado; el keyspace sigue intacto.
        let error = router
            .run(&profile, &secret, &command("FLUSHALL"), false, &ctx)
            .await
            .expect_err("FLUSHALL sin confirmación");
        assert_eq!(error.code(), "redis.confirmation-required");
        assert!(router
            .key(&profile, &secret, "arka:test:string", &ctx)
            .await
            .is_ok());

        // Clave inexistente y tipo incorrecto en la consola.
        let error = router
            .key(&profile, &secret, "arka:test:nope", &ctx)
            .await
            .expect_err("clave inexistente");
        assert_eq!(error.code(), "redis.key-not-found");
        let error = router
            .run(
                &profile,
                &secret,
                &command("LPUSH arka:test:string x"),
                false,
                &ctx,
            )
            .await
            .expect_err("tipo incorrecto");
        assert_eq!(error.code(), "redis.wrong-type");

        // Cancelación cooperativa antes de conectar.
        let cancel = CancelToken::new();
        cancel.cancel();
        let error = router
            .scan(
                &profile,
                &secret,
                &KeyScan::new(0, None, 100),
                &Ctx::with_cancel(cancel),
            )
            .await
            .expect_err("cancelado");
        assert_eq!(error.code(), "redis.cancelled");

        router
            .run(&profile, &secret, &command(cleanup), false, &ctx)
            .await
            .expect("limpieza final");
    });
}

/// #62: el inspector pagina hash/set/zset grandes y nunca devuelve más de 10 000 elementos.
#[test]
#[ignore = "necesita servidores reales"]
fn f_10_2_live_redis_large_collections_are_capped_by_the_server() {
    let Some(p) = port("ARKA_LIVE_REDIS") else {
        return;
    };
    runtime().block_on(async {
        let profile = profile(ConnectionProfile::redis, p, None, None);
        let secret = password("arka-secret");
        let router = KeyValueRouter::new();
        let ctx = Ctx::new();
        let command = |text: &str| RedisCommand::parse(text).expect("comando válido");
        let cleanup = "DEL arka:big:hash arka:big:set arka:big:zset";
        router
            .run(&profile, &secret, &command(cleanup), false, &ctx)
            .await
            .expect("limpieza previa");

        for batch in 0..30 {
            let mut hset = String::from("HSET arka:big:hash");
            let mut sadd = String::from("SADD arka:big:set");
            let mut zadd = String::from("ZADD arka:big:zset");
            for item in 0..500 {
                let n = batch * 500 + item;
                hset.push_str(&format!(" f{n} v{n}"));
                sadd.push_str(&format!(" m{n}"));
                zadd.push_str(&format!(" {n} m{n}"));
            }
            for text in [&hset, &sadd, &zadd] {
                router
                    .run(&profile, &secret, &command(text), false, &ctx)
                    .await
                    .expect("carga");
            }
        }

        let hash = router
            .key(&profile, &secret, "arka:big:hash", &ctx)
            .await
            .expect("hash");
        let KeyValue::Hash(fields) = hash.value() else {
            panic!("se esperaba un hash");
        };
        assert_eq!(fields.len(), 10_000);

        let set = router
            .key(&profile, &secret, "arka:big:set", &ctx)
            .await
            .expect("set");
        let KeyValue::Set(members) = set.value() else {
            panic!("se esperaba un set");
        };
        assert_eq!(members.len(), 10_000);

        let zset = router
            .key(&profile, &secret, "arka:big:zset", &ctx)
            .await
            .expect("zset");
        let KeyValue::ZSet(scores) = zset.value() else {
            panic!("se esperaba un zset");
        };
        assert_eq!(scores.len(), 10_000);

        router
            .run(&profile, &secret, &command(cleanup), false, &ctx)
            .await
            .expect("limpieza final");
    });
}

async fn run_sql(
    executor: &dyn QueryExecutor,
    profile: &ConnectionProfile,
    secret: &ConnectionSecrets,
    sql: &str,
) {
    executor
        .execute(
            profile,
            secret,
            &SqlStatement::new(sql).expect("SQL válido"),
            QueryOptions::default(),
            &Ctx::new(),
        )
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error:?}"));
}

/// Ejecuta un fixture versionado sentencia a sentencia (sin `;` dentro de literales).
async fn run_script(
    executor: &dyn QueryExecutor,
    profile: &ConnectionProfile,
    secret: &ConnectionSecrets,
    script: &str,
) {
    let cleaned = script
        .lines()
        .filter(|line| !line.trim_start().starts_with("--"))
        .collect::<Vec<_>>()
        .join("\n");
    for statement in cleaned.split(';').map(str::trim) {
        if !statement.is_empty() {
            run_sql(executor, profile, secret, statement).await;
        }
    }
}

fn update_patch(id: i64, name: &str) -> RowPatch {
    RowPatch::new(
        vec![CellEdit::new("id", CellValue::Int(id)).expect("id")],
        vec![CellEdit::new("name", CellValue::Text(name.to_owned())).expect("nombre")],
    )
    .expect("fila")
}

fn delete_patch(id: i64) -> RowPatch {
    RowPatch::new(
        vec![CellEdit::new("id", CellValue::Int(id)).expect("id")],
        Vec::new(),
    )
    .expect("fila")
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_08_live_postgres_data_pages_and_edits() {
    let Some(p) = port("ARKA_LIVE_POSTGRES") else {
        return;
    };
    runtime().block_on(async {
        let profile = profile(ConnectionProfile::postgres, p, Some("shop"), Some("arka"));
        let secret = password("arka-secret");
        let executor = PostgresQueryExecutor::new();
        let data = DataRouter::new();

        run_script(
            &executor,
            &profile,
            &secret,
            include_str!("fixtures/data_shop_postgres.sql"),
        )
        .await;

        let request = PageRequest::new(
            "shop",
            "public",
            "arka_data_fixture",
            1,
            0,
            Some("id".to_owned()),
            false,
        )
        .expect("página");
        let page = data
            .page(&profile, &secret, &request, &Ctx::new())
            .await
            .expect("página PostgreSQL");
        assert_eq!(page.columns().len(), 3);
        assert_eq!(page.rows().len(), 1);
        assert_eq!(page.rows()[0][0], CellValue::Int(1));
        assert_eq!(page.rows()[0][1], CellValue::Text("Ana".to_owned()));
        assert_eq!(page.total(), Some(2));
        assert_eq!(page.next_offset(), Some(1));

        let update = DataApplyRequest::new(
            "shop",
            "public",
            "arka_data_fixture",
            vec![update_patch(1, "Ana María")],
            None,
        )
        .expect("update");
        let result = data
            .apply(&profile, &secret, &update, &Ctx::new())
            .await
            .expect("update PostgreSQL");
        assert_eq!(result.affected(), 1);
        assert!(result.sql_preview().contains("$1"));
        assert!(!result.sql_preview().contains("Ana María"));

        let page = data
            .page(&profile, &secret, &request, &Ctx::new())
            .await
            .expect("releer");
        assert_eq!(
            page.rows()[0][1],
            CellValue::Text("Ana María".to_owned()),
            "el update se persiste"
        );

        let delete = DataApplyRequest::new(
            "shop",
            "public",
            "arka_data_fixture",
            vec![delete_patch(2)],
            None,
        )
        .expect("delete");
        let result = data
            .apply(&profile, &secret, &delete, &Ctx::new())
            .await
            .expect("delete PostgreSQL");
        assert_eq!(result.affected(), 1);

        let locked = profile.clone().with_read_only(ReadOnlyPolicy::Locked);
        let error = data
            .apply(&locked, &secret, &update, &Ctx::new())
            .await
            .expect_err("solo lectura");
        assert_eq!(error.code(), "data.read-only");
        let page = data
            .page(&locked, &secret, &request, &Ctx::new())
            .await
            .expect("lectura en solo lectura");
        assert_eq!(page.rows().len(), 1);

        run_sql(
            &executor,
            &profile,
            &secret,
            "CREATE TABLE arka_data_no_pk (name text)",
        )
        .await;
        let no_pk = DataApplyRequest::new(
            "shop",
            "public",
            "arka_data_no_pk",
            vec![update_patch(1, "X")],
            None,
        )
        .expect("petición");
        let error = data
            .apply(&profile, &secret, &no_pk, &Ctx::new())
            .await
            .expect_err("sin PK");
        assert_eq!(error.code(), "data.no-primary-key");

        run_sql(
            &executor,
            &profile,
            &secret,
            "DROP TABLE IF EXISTS arka_data_fixture",
        )
        .await;
        run_sql(
            &executor,
            &profile,
            &secret,
            "DROP TABLE IF EXISTS arka_data_no_pk",
        )
        .await;
    });
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_08_live_mysql_data_pages_and_edits() {
    let Some(p) = port("ARKA_LIVE_MYSQL") else {
        return;
    };
    runtime().block_on(async {
        let profile = profile(ConnectionProfile::mysql, p, Some("shop"), Some("arka"));
        let secret = password("arka-secret");
        let executor = MySqlQueryExecutor::new();
        let data = DataRouter::new();

        run_script(
            &executor,
            &profile,
            &secret,
            include_str!("fixtures/data_shop_mysql.sql"),
        )
        .await;

        let request = PageRequest::new(
            "shop",
            "shop",
            "arka_data_fixture",
            10,
            0,
            Some("id".to_owned()),
            false,
        )
        .expect("página");
        let page = data
            .page(&profile, &secret, &request, &Ctx::new())
            .await
            .expect("página MySQL");
        assert_eq!(page.columns().len(), 3);
        assert_eq!(page.rows().len(), 2);
        assert_eq!(page.rows()[0][0], CellValue::Int(1));
        assert_eq!(page.rows()[0][1], CellValue::Text("Ana".to_owned()));
        assert_eq!(page.total(), Some(2));

        let update = DataApplyRequest::new(
            "shop",
            "shop",
            "arka_data_fixture",
            vec![update_patch(1, "Ana María")],
            None,
        )
        .expect("update");
        let result = data
            .apply(&profile, &secret, &update, &Ctx::new())
            .await
            .expect("update MySQL");
        assert_eq!(result.affected(), 1);
        assert!(result.sql_preview().contains("?"));
        assert!(!result.sql_preview().contains("Ana María"));

        let page = data
            .page(&profile, &secret, &request, &Ctx::new())
            .await
            .expect("releer");
        assert_eq!(
            page.rows()[0][1],
            CellValue::Text("Ana María".to_owned()),
            "el update se persiste"
        );

        let delete = DataApplyRequest::new(
            "shop",
            "shop",
            "arka_data_fixture",
            vec![delete_patch(2)],
            None,
        )
        .expect("delete");
        let result = data
            .apply(&profile, &secret, &delete, &Ctx::new())
            .await
            .expect("delete MySQL");
        assert_eq!(result.affected(), 1);

        let locked = profile.clone().with_read_only(ReadOnlyPolicy::Locked);
        let error = data
            .apply(&locked, &secret, &update, &Ctx::new())
            .await
            .expect_err("solo lectura");
        assert_eq!(error.code(), "data.read-only");
        let page = data
            .page(&locked, &secret, &request, &Ctx::new())
            .await
            .expect("lectura en solo lectura");
        assert_eq!(page.rows().len(), 1);

        run_sql(
            &executor,
            &profile,
            &secret,
            "CREATE TABLE arka_data_no_pk (name VARCHAR(100))",
        )
        .await;
        let no_pk = DataApplyRequest::new(
            "shop",
            "shop",
            "arka_data_no_pk",
            vec![update_patch(1, "X")],
            None,
        )
        .expect("petición");
        let error = data
            .apply(&profile, &secret, &no_pk, &Ctx::new())
            .await
            .expect_err("sin PK");
        assert_eq!(error.code(), "data.no-primary-key");

        run_sql(
            &executor,
            &profile,
            &secret,
            "DROP TABLE IF EXISTS arka_data_fixture",
        )
        .await;
        run_sql(
            &executor,
            &profile,
            &secret,
            "DROP TABLE IF EXISTS arka_data_no_pk",
        )
        .await;
    });
}
