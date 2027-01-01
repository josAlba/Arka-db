// SPDX-License-Identifier: GPL-3.0-or-later

//! Valores, metadatos y resumen de un resultado (F-07.1, F-07.2).

use std::time::Duration;

use crate::shared::{AppResult, DomainError};

use super::StatementKind;

/// Valor de una celda. Decimales y fechas se guardan como texto para no perder precisión.
#[derive(Debug, Clone, PartialEq)]
pub enum CellValue {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Decimal(String),
    Text(String),
    Bytes(String),
    Json(String),
    Date(String),
    Time(String),
    Timestamp(String),
}

/// Metadato de una columna del resultado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnMeta {
    name: String,
    data_type: String,
    nullable: bool,
}

impl ColumnMeta {
    pub fn new(
        name: impl Into<String>,
        data_type: impl Into<String>,
        nullable: bool,
    ) -> AppResult<Self> {
        let name = name.into();
        let data_type = data_type.into();

        if name.trim().is_empty() {
            return Err(DomainError::new(
                "query.invalid-column",
                "El nombre de la columna no puede estar vacío",
            ));
        }
        if data_type.trim().is_empty() {
            return Err(DomainError::new(
                "query.invalid-column",
                "El tipo de la columna no puede estar vacío",
            ));
        }

        Ok(Self {
            name,
            data_type,
            nullable,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn data_type(&self) -> &str {
        &self.data_type
    }

    pub fn nullable(&self) -> bool {
        self.nullable
    }
}

/// Lote de filas que el motor emite por streaming.
#[derive(Debug, Clone, PartialEq)]
pub struct RowBatch {
    index: u32,
    rows: Vec<Vec<CellValue>>,
}

impl RowBatch {
    pub fn new(index: u32, rows: Vec<Vec<CellValue>>) -> Self {
        Self { index, rows }
    }

    pub fn index(&self) -> u32 {
        self.index
    }

    pub fn rows(&self) -> &[Vec<CellValue>] {
        &self.rows
    }
}

/// Fase de la línea de tiempo de una consulta (F-07.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QueryPhase {
    Connect,
    Prepare,
    Send,
    Execute,
    FirstRow,
    Stream,
    Finish,
}

impl QueryPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Connect => "connect",
            Self::Prepare => "prepare",
            Self::Send => "send",
            Self::Execute => "execute",
            Self::FirstRow => "firstrow",
            Self::Stream => "stream",
            Self::Finish => "finish",
        }
    }
}

/// Estado de una fase de la línea de tiempo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PhaseStatus {
    Pending,
    Running,
    Done,
    Skipped,
    Failed,
}

impl PhaseStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Done => "done",
            Self::Skipped => "skipped",
            Self::Failed => "failed",
        }
    }
}

/// Estado, duración y detalle de una fase.
///
/// Una fase no medida no lleva duración `0`: se marca [`PhaseStatus::Skipped`] con su motivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhaseTiming {
    phase: QueryPhase,
    status: PhaseStatus,
    duration_ms: Option<u64>,
    detail: Option<String>,
}

impl PhaseTiming {
    pub fn new(
        phase: QueryPhase,
        status: PhaseStatus,
        duration_ms: Option<u64>,
        detail: Option<String>,
    ) -> Self {
        Self {
            phase,
            status,
            duration_ms,
            detail,
        }
    }

    pub fn phase(&self) -> QueryPhase {
        self.phase
    }

    pub fn status(&self) -> PhaseStatus {
        self.status
    }

    pub fn duration_ms(&self) -> Option<u64> {
        self.duration_ms
    }

    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }
}

/// Resumen final de una ejecución.
#[derive(Debug, Clone, PartialEq)]
pub struct QueryOutcome {
    columns: Vec<ColumnMeta>,
    rows: u64,
    affected_rows: Option<u64>,
    duration_ms: u64,
    cancelled: bool,
    kind: StatementKind,
    phases: Vec<PhaseTiming>,
    truncated: bool,
}

impl QueryOutcome {
    pub fn new(
        columns: Vec<ColumnMeta>,
        rows: u64,
        affected_rows: Option<u64>,
        duration_ms: u64,
        cancelled: bool,
        kind: StatementKind,
    ) -> Self {
        Self {
            columns,
            rows,
            affected_rows,
            duration_ms,
            cancelled,
            kind,
            phases: Vec::new(),
            truncated: false,
        }
    }

    /// La duración la mide la aplicación con el `Clock`; el adaptador no decide el tiempo.
    pub fn with_duration_ms(mut self, duration_ms: u64) -> Self {
        self.duration_ms = duration_ms;
        self
    }

    /// Fases completadas por el adaptador, en el orden en que ocurrieron.
    pub fn with_phases(mut self, phases: Vec<PhaseTiming>) -> Self {
        self.phases = phases;
        self
    }

    /// Marca que había más filas y se cortó en el límite (F-07.1).
    pub fn with_truncated(mut self, truncated: bool) -> Self {
        self.truncated = truncated;
        self
    }

    pub fn truncated(&self) -> bool {
        self.truncated
    }

    pub fn columns(&self) -> &[ColumnMeta] {
        &self.columns
    }

    pub fn rows(&self) -> u64 {
        self.rows
    }

    pub fn affected_rows(&self) -> Option<u64> {
        self.affected_rows
    }

    pub fn duration_ms(&self) -> u64 {
        self.duration_ms
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled
    }

    pub fn kind(&self) -> StatementKind {
        self.kind
    }

    pub fn phases(&self) -> &[PhaseTiming] {
        &self.phases
    }
}

/// Sesión del motor en la que corre una sentencia (ADR-0019).
///
/// Todas las sentencias con el mismo ámbito, conexión y base comparten **una** conexión del
/// motor: así `BEGIN`, `USE`, las variables y las tablas temporales significan lo que dicen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SessionScope {
    /// Sesión del editor SQL de una base abierta.
    #[default]
    Editor,
    /// Sesión aparte para migraciones: el editor no puede intercalar sentencias.
    Migration,
}

/// Opciones de ejecución por sentencia (F-07.2, #46).
///
/// Las dos se acotan aquí y no en la UI: un cliente IPC no puede pedir más de
/// [`QueryOptions::MAX_ROWS`] filas ni un tiempo máximo superior a una hora.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryOptions {
    pub max_rows: u32,
    /// Tiempo máximo de una sentencia en milisegundos; `0` = sin límite.
    statement_timeout_ms: u32,
    session: SessionScope,
    starts_script: bool,
}

impl QueryOptions {
    pub const DEFAULT_MAX_ROWS: u32 = 10_000;
    /// Tope duro de filas por sentencia (el mismo que el ajuste «Límite de filas»).
    pub const MAX_ROWS: u32 = 100_000;
    /// Tope del tiempo máximo de sentencia (el mismo que el ajuste «Timeout de sentencia»).
    pub const MAX_STATEMENT_TIMEOUT_MS: u32 = 3_600_000;

    /// `0` usa el valor por defecto; por encima de [`Self::MAX_ROWS`] se acota.
    pub fn new(max_rows: u32) -> Self {
        if max_rows == 0 {
            Self::default()
        } else {
            Self {
                max_rows: max_rows.min(Self::MAX_ROWS),
                ..Self::default()
            }
        }
    }

    pub fn from_optional(max_rows: Option<u32>) -> Self {
        max_rows.map(Self::new).unwrap_or_default()
    }

    /// `0` desactiva el límite; por encima de una hora se acota.
    pub fn with_statement_timeout_ms(self, statement_timeout_ms: u32) -> Self {
        Self {
            statement_timeout_ms: statement_timeout_ms.min(Self::MAX_STATEMENT_TIMEOUT_MS),
            ..self
        }
    }

    pub fn with_session(self, session: SessionScope) -> Self {
        Self { session, ..self }
    }

    pub fn session(&self) -> SessionScope {
        self.session
    }

    /// Primera sentencia de un script: el adaptador vuelve a la base del espacio de trabajo si
    /// una ejecución anterior la cambió con `USE`.
    pub fn with_script_start(self, starts_script: bool) -> Self {
        Self {
            starts_script,
            ..self
        }
    }

    pub fn starts_script(&self) -> bool {
        self.starts_script
    }

    /// Tiempo máximo de la sentencia, si hay límite.
    pub fn statement_timeout(&self) -> Option<Duration> {
        (self.statement_timeout_ms > 0)
            .then(|| Duration::from_millis(u64::from(self.statement_timeout_ms)))
    }

    /// Error estable cuando el motor cancela la sentencia por superar el tiempo máximo.
    pub fn timeout_error(&self) -> DomainError {
        DomainError::new(
            "query.timeout",
            "La sentencia superó el tiempo máximo de ejecución y se canceló",
        )
        .with_detail("timeoutMs", self.statement_timeout_ms.to_string())
    }
}

impl Default for QueryOptions {
    fn default() -> Self {
        Self {
            max_rows: Self::DEFAULT_MAX_ROWS,
            statement_timeout_ms: 0,
            session: SessionScope::Editor,
            starts_script: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_07_2_query_options_default_to_ten_thousand_rows() {
        assert_eq!(QueryOptions::default().max_rows, 10_000);
        assert_eq!(QueryOptions::new(0).max_rows, 10_000);
        assert_eq!(QueryOptions::new(500).max_rows, 500);
        assert_eq!(QueryOptions::from_optional(Some(100)).max_rows, 100);
        assert_eq!(QueryOptions::from_optional(None).max_rows, 10_000);
    }

    /// #46 · Un cliente IPC no puede pedir más de 100 000 filas: se acota en el dominio.
    #[test]
    fn f_07_2_max_rows_is_capped_at_one_hundred_thousand() {
        assert_eq!(QueryOptions::MAX_ROWS, 100_000);
        assert_eq!(QueryOptions::new(100_000).max_rows, 100_000);
        assert_eq!(QueryOptions::new(100_001).max_rows, 100_000);
        assert_eq!(QueryOptions::new(u32::MAX).max_rows, 100_000);
        assert_eq!(
            QueryOptions::from_optional(Some(4_000_000_000)).max_rows,
            100_000
        );
    }

    /// #46 · `statement_timeout_ms` viaja en las opciones; 0 = sin límite y se acota a una hora.
    #[test]
    fn f_07_2_statement_timeout_is_optional_and_capped_at_one_hour() {
        assert_eq!(QueryOptions::default().statement_timeout(), None);
        assert_eq!(
            QueryOptions::default()
                .with_statement_timeout_ms(0)
                .statement_timeout(),
            None
        );
        let options = QueryOptions::new(500).with_statement_timeout_ms(1_500);
        assert_eq!(options.max_rows, 500);
        assert_eq!(
            options.statement_timeout(),
            Some(std::time::Duration::from_millis(1_500))
        );
        assert_eq!(
            QueryOptions::default()
                .with_statement_timeout_ms(u32::MAX)
                .statement_timeout(),
            Some(std::time::Duration::from_millis(3_600_000))
        );
    }

    #[test]
    fn f_07_2_a_timed_out_statement_has_a_stable_error() {
        let error = QueryOptions::default()
            .with_statement_timeout_ms(250)
            .timeout_error();
        assert_eq!(error.code(), "query.timeout");
    }

    #[test]
    fn f_07_2_an_outcome_can_be_marked_cancelled_and_retimed() {
        let columns = vec![ColumnMeta::new("id", "INTEGER", false).expect("columna")];
        let outcome = QueryOutcome::new(columns, 0, None, 0, true, StatementKind::Select)
            .with_duration_ms(42);

        assert!(outcome.cancelled());
        assert_eq!(outcome.duration_ms(), 42);
        assert_eq!(outcome.rows(), 0);
        assert_eq!(outcome.columns().len(), 1);
    }

    #[test]
    fn f_07_7_unmeasured_phases_are_skipped_with_a_reason() {
        let timing = PhaseTiming::new(
            QueryPhase::Prepare,
            PhaseStatus::Skipped,
            None,
            Some("protocolo simple".to_owned()),
        );

        assert_eq!(timing.phase(), QueryPhase::Prepare);
        assert_eq!(timing.status(), PhaseStatus::Skipped);
        assert_eq!(timing.duration_ms(), None);
        assert_eq!(timing.detail(), Some("protocolo simple"));
    }

    #[test]
    fn f_07_7_done_phases_carry_a_duration_and_the_total_is_not_the_sum() {
        let phases = vec![
            PhaseTiming::new(QueryPhase::Connect, PhaseStatus::Done, Some(7), None),
            PhaseTiming::new(
                QueryPhase::Execute,
                PhaseStatus::Done,
                Some(20),
                Some("3 filas".to_owned()),
            ),
        ];
        let outcome = QueryOutcome::new(Vec::new(), 3, None, 298, false, StatementKind::Select)
            .with_phases(phases);

        assert_eq!(outcome.phases().len(), 2);
        assert_eq!(outcome.phases()[0].phase(), QueryPhase::Connect);
        assert_eq!(outcome.phases()[1].duration_ms(), Some(20));
        assert_eq!(
            outcome.phases()[1].detail(),
            Some("3 filas"),
            "el detalle no incluye literales"
        );
        assert_eq!(outcome.duration_ms(), 298, "el total se mide aparte");
    }

    #[test]
    fn f_07_7_new_outcomes_start_without_phases() {
        let outcome = QueryOutcome::new(Vec::new(), 0, None, 0, false, StatementKind::Select);
        assert!(outcome.phases().is_empty());
        assert_eq!(outcome.with_phases(Vec::new()).phases().len(), 0);
    }

    #[test]
    fn f_07_1_column_metadata_needs_a_name_and_a_type() {
        assert_eq!(
            ColumnMeta::new(" ", "INTEGER", true)
                .expect_err("nombre")
                .code(),
            "query.invalid-column"
        );
        assert_eq!(
            ColumnMeta::new("id", " ", true).expect_err("tipo").code(),
            "query.invalid-column"
        );
    }
}
