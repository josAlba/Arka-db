// SPDX-License-Identifier: GPL-3.0-or-later

//! Adaptadores de motores de datos.
//!
//! Cada motor se añade como un módulo nuevo que implementa los puertos del núcleo. La UI y el
//! dominio no conocen los drivers.

use std::time::Instant;

use arka_db_core::connections::{ConnectionProfile, EngineKind};
use arka_db_core::query::{
    phase_to_dto, query_started_to_dto, row_batch_to_dto, CellValue, ColumnMeta, PhaseStatus,
    PhaseTiming, QueryPhase, RowBatch, SqlStatement, StatementKind, StreamEvent, QUERY_PHASE,
    QUERY_ROWS, QUERY_STARTED,
};
use arka_db_core::shared::{AppResult, Ctx, DomainError};

mod backup;
mod backup_router;
mod catalog_router;
mod connect_guard;
mod data_router;
mod data_sql;
mod driver_registry;
mod health_router;
mod health_util;
pub mod influxdb;
mod keyvalue_router;
mod map_cache;
pub mod mysql;
pub mod postgres;
mod query_router;
pub mod redis;
mod session_cache;
pub mod sqlite;
pub mod tunnel;

pub use backup::{BackupSettings, MySqlBackup, PostgresBackup, SqliteBackup};
pub use backup_router::{DumpRouter, RestoreRouter};
pub use catalog_router::CatalogReaderRouter;
pub use data_router::DataRouter;
pub use driver_registry::StaticDriverRegistry;
pub use health_router::{HealthReaderRouter, HealthRouter, QueryStatsReaderRouter};
pub use influxdb::InfluxDbCatalogReader;
pub use keyvalue_router::KeyValueRouter;
pub use map_cache::{MapCatalogCache, DEFAULT_MAP_CACHE_TTL};
pub use mysql::{MySqlData, MySqlHealth, MySqlQueryExecutor, MysqlCatalogReader};
pub use postgres::{PostgresCatalogReader, PostgresData, PostgresHealth, PostgresQueryExecutor};
pub use query_router::QueryExecutorRouter;
pub use redis::{RedisCatalogReader, RedisHealth};
pub use sqlite::{SqliteCatalogReader, SqliteData, SqliteHealth, SqliteQueryExecutor};

/// Motores con adaptador real disponible en esta build.
pub const IMPLEMENTED_ENGINES: &[EngineKind] = &[
    EngineKind::Sqlite,
    EngineKind::MySql,
    EngineKind::MariaDb,
    EngineKind::Redis,
    EngineKind::Postgres,
    EngineKind::InfluxDb,
];

pub fn is_implemented(engine: EngineKind) -> bool {
    IMPLEMENTED_ENGINES.contains(&engine)
}

/// Rechaza una escritura en una conexión bloqueada antes de llegar al driver.
///
/// La UI no es la única guardia: el contrato de seguridad exige que el adaptador lo compruebe.
pub(crate) fn ensure_writable(
    profile: &ConnectionProfile,
    statement: &SqlStatement,
) -> AppResult<()> {
    if profile.read_only().is_locked() && statement.is_write() {
        return Err(DomainError::new(
            "query.read-only",
            "La conexión está en solo lectura: desbloquea la sesión para ejecutar escrituras",
        )
        .with_detail("connection", profile.id().as_str()));
    }
    Ok(())
}

/// Emite `query.started` con las columnas que el motor ya conoce.
pub(crate) fn emit_started(
    ctx: &Ctx,
    columns: &[ColumnMeta],
    kind: StatementKind,
) -> AppResult<()> {
    let payload = serde_json::to_value(query_started_to_dto(columns, kind)).map_err(|error| {
        DomainError::new(
            "query.serialization-failed",
            "No se pudo serializar el arranque de la consulta",
        )
        .with_detail("cause", error.to_string())
    })?;
    ctx.emit(StreamEvent::new(QUERY_STARTED, payload));
    Ok(())
}

/// Emite `query.rows` con un lote y vacía el búfer del adaptador.
pub(crate) fn emit_row_batch(
    ctx: &Ctx,
    index: u32,
    buffer: &mut Vec<Vec<CellValue>>,
) -> AppResult<()> {
    let batch = RowBatch::new(index, std::mem::take(buffer));
    let payload = serde_json::to_value(row_batch_to_dto(&batch)).map_err(|error| {
        DomainError::new(
            "query.serialization-failed",
            "No se pudo serializar un lote de filas",
        )
        .with_detail("cause", error.to_string())
    })?;
    ctx.emit(StreamEvent::new(QUERY_ROWS, payload));
    Ok(())
}

/// Emite el estado de una fase de la línea de tiempo (F-07.7).
///
/// Todos los adaptadores pasan por aquí para no repetir la serialización del DTO.
pub(crate) fn emit_phase(
    ctx: &Ctx,
    phase: QueryPhase,
    status: PhaseStatus,
    duration_ms: Option<u64>,
    detail: Option<String>,
) -> AppResult<()> {
    let timing = PhaseTiming::new(phase, status, duration_ms, detail);
    let payload = serde_json::to_value(phase_to_dto(&timing)).map_err(|error| {
        DomainError::new(
            "query.serialization-failed",
            "No se pudo serializar una fase de la consulta",
        )
        .with_detail("cause", error.to_string())
    })?;
    ctx.emit(StreamEvent::new(QUERY_PHASE, payload));
    Ok(())
}

/// Acumula las fases completadas y las emite en vivo.
///
/// `start` emite `Running`; `done`, `failed` y `skipped` emiten el estado final y lo guardan
/// para que el `QueryOutcome` lo devuelva al handler.
pub(crate) struct PhaseTimeline<'a> {
    ctx: &'a Ctx,
    phases: Vec<PhaseTiming>,
}

impl<'a> PhaseTimeline<'a> {
    pub(crate) fn new(ctx: &'a Ctx) -> Self {
        Self {
            ctx,
            phases: Vec::new(),
        }
    }

    pub(crate) fn start(&self, phase: QueryPhase) -> AppResult<()> {
        emit_phase(self.ctx, phase, PhaseStatus::Running, None, None)
    }

    pub(crate) fn done(
        &mut self,
        phase: QueryPhase,
        started: Instant,
        detail: Option<String>,
    ) -> AppResult<()> {
        self.record(phase, PhaseStatus::Done, Some(elapsed_ms(started)), detail)
    }

    pub(crate) fn failed(
        &mut self,
        phase: QueryPhase,
        started: Instant,
        detail: Option<String>,
    ) -> AppResult<()> {
        self.record(
            phase,
            PhaseStatus::Failed,
            Some(elapsed_ms(started)),
            detail,
        )
    }

    pub(crate) fn skipped(
        &mut self,
        phase: QueryPhase,
        detail: impl Into<String>,
    ) -> AppResult<()> {
        self.record(phase, PhaseStatus::Skipped, None, Some(detail.into()))
    }

    pub(crate) fn skip_remaining(&mut self, phases: &[QueryPhase], detail: &str) -> AppResult<()> {
        for phase in phases {
            self.skipped(*phase, detail)?;
        }
        Ok(())
    }

    pub(crate) fn take_phases(&mut self) -> Vec<PhaseTiming> {
        std::mem::take(&mut self.phases)
    }

    fn record(
        &mut self,
        phase: QueryPhase,
        status: PhaseStatus,
        duration_ms: Option<u64>,
        detail: Option<String>,
    ) -> AppResult<()> {
        emit_phase(self.ctx, phase, status, duration_ms, detail.clone())?;
        self.phases
            .push(PhaseTiming::new(phase, status, duration_ms, detail));
        Ok(())
    }
}

fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Cada cuánto se mira si el usuario canceló.
const CANCEL_POLL: std::time::Duration = std::time::Duration::from_millis(50);

/// Espera el turno de una sesión compartida; cancelar no obliga a esperar a la otra consulta.
pub(crate) async fn lock_session<'a, T>(
    session: &'a tokio::sync::Mutex<T>,
    ctx: &Ctx,
) -> AppResult<tokio::sync::MutexGuard<'a, T>> {
    let lock = session.lock();
    tokio::pin!(lock);
    loop {
        tokio::select! {
            guard = &mut lock => return Ok(guard),
            () = tokio::time::sleep(CANCEL_POLL) => {
                if ctx.is_cancelled() {
                    return Err(cancelled_waiting());
                }
            }
        }
    }
}

pub(crate) fn cancelled_waiting() -> DomainError {
    DomainError::new(
        "query.cancelled",
        "La consulta se canceló mientras esperaba su turno en la sesión",
    )
}

/// La sesión se cerró con una transacción abierta: seguir en otra guardaría cada sentencia por
/// separado sin que nadie lo haya pedido (ADR-0019).
pub(crate) fn transaction_lost() -> DomainError {
    DomainError::new(
        "query.transaction-lost",
        "Se perdió la conexión con una transacción abierta: el servidor la deshizo. Vuelve a empezarla con BEGIN",
    )
}

/// Vigila la cancelación y el tiempo máximo de una sentencia y ejecuta `cut` si hay que cortarla.
///
/// Terminar el vigilante es inmediato: no espera al siguiente sondeo.
pub(crate) struct CancelWatcher {
    stop: std::sync::Arc<tokio::sync::Notify>,
    task: tokio::task::JoinHandle<()>,
}

impl CancelWatcher {
    pub(crate) fn spawn<F>(ctx: Ctx, deadline: std::sync::Arc<StatementDeadline>, cut: F) -> Self
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        let stop = std::sync::Arc::new(tokio::sync::Notify::new());
        let stopped = std::sync::Arc::clone(&stop);
        let task = tokio::spawn(async move {
            loop {
                if ctx.is_cancelled() || deadline.expired() {
                    cut.await;
                    return;
                }
                tokio::select! {
                    () = stopped.notified() => return,
                    () = tokio::time::sleep(CANCEL_POLL) => {}
                }
            }
        });
        Self { stop, task }
    }

    /// Termina y, si ya estaba cortando la sentencia, espera a que acabe.
    pub(crate) async fn finish(self) {
        self.stop.notify_one();
        let _ = self.task.await;
    }
}

/// Tiempo máximo de una sentencia (F-07.2, #46).
///
/// El vigilante de cancelación de cada adaptador lo consulta junto al `Ctx`: al vencer, pide al
/// motor que corte la sentencia (`pg_cancel`, `KILL QUERY`, `sqlite3_interrupt`) y deja marcado
/// que el corte fue por tiempo, para devolver `query.timeout` y no un error genérico del driver.
pub(crate) struct StatementDeadline {
    timeout: Option<std::time::Duration>,
    deadline: std::sync::OnceLock<Instant>,
    fired: std::sync::atomic::AtomicBool,
}

impl StatementDeadline {
    pub(crate) fn start(options: &arka_db_core::query::QueryOptions) -> Self {
        let deadline = Self::waiting(options);
        deadline.arm();
        deadline
    }

    /// Sin arrancar: esperar turno en la sesión no consume el tiempo de la sentencia.
    pub(crate) fn waiting(options: &arka_db_core::query::QueryOptions) -> Self {
        Self {
            timeout: options.statement_timeout(),
            deadline: std::sync::OnceLock::new(),
            fired: std::sync::atomic::AtomicBool::new(false),
        }
    }

    pub(crate) fn arm(&self) {
        if let Some(timeout) = self.timeout {
            let _ = self.deadline.set(Instant::now() + timeout);
        }
    }

    /// `true` si el tiempo ya venció; desde entonces [`Self::fired`] también es `true`.
    pub(crate) fn expired(&self) -> bool {
        let expired = self
            .deadline
            .get()
            .is_some_and(|deadline| Instant::now() >= *deadline);
        if expired {
            self.fired.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        expired
    }

    /// `true` si el vigilante ya cortó la sentencia por tiempo.
    pub(crate) fn fired(&self) -> bool {
        self.fired.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Mutex;

    use arka_db_core::query::{PhaseStatus, QueryPhase, QUERY_PHASE};
    use arka_db_core::shared::EventSink;
    use serde_json::json;

    #[derive(Default)]
    struct RecordingSink {
        events: Mutex<Vec<StreamEvent>>,
    }

    impl EventSink for RecordingSink {
        fn emit(&self, event: StreamEvent) {
            self.events.lock().expect("lock").push(event);
        }
    }

    #[test]
    fn f_07_7_emit_phase_serializes_the_contract_dto() {
        let sink = std::sync::Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());

        emit_phase(
            &ctx,
            QueryPhase::Send,
            PhaseStatus::Done,
            Some(3),
            Some("select".to_owned()),
        )
        .expect("fase emitida");

        let events = sink.events.lock().expect("lock").clone();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, QUERY_PHASE);
        assert_eq!(events[0].payload["phase"], json!("send"));
        assert_eq!(events[0].payload["status"], json!("done"));
        assert_eq!(events[0].payload["durationMs"], json!(3));
        assert_eq!(events[0].payload["detail"], json!("select"));
    }

    #[test]
    fn f_00_xi_only_implemented_engines_are_announced() {
        assert!(is_implemented(EngineKind::Sqlite));
        assert!(is_implemented(EngineKind::MySql));
        assert!(is_implemented(EngineKind::MariaDb));
        assert!(is_implemented(EngineKind::Redis));
        assert!(is_implemented(EngineKind::Postgres));
        assert!(is_implemented(EngineKind::InfluxDb));
    }
}
