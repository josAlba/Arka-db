// SPDX-License-Identifier: GPL-3.0-or-later

//! Conversiones de dominio a DTO del contrato para `query`.

use arka_db_contract::query::{
    CellValueDto, ColumnMetaDto, QueryPhaseDto, QueryPhaseDtoKind, QueryPhaseStatusDto,
    QueryPreviewDto, QueryStartedDto, QueryStatementDto, QueryStatementStateDto, QuerySummaryDto,
    RowBatchDto, StatementKindDto, StatementPreviewDto,
};
use arka_db_contract::ErrorDto;

use crate::query::domain::{
    CellValue, ColumnMeta, PhaseStatus, PhaseTiming, QueryOutcome, QueryPhase, RowBatch, SqlScript,
    SqlStatement, StatementKind,
};
use crate::shared::DomainError;

pub fn kind_to_dto(kind: StatementKind) -> StatementKindDto {
    match kind {
        StatementKind::Select => StatementKindDto::Select,
        StatementKind::Insert => StatementKindDto::Insert,
        StatementKind::Update => StatementKindDto::Update,
        StatementKind::Delete => StatementKindDto::Delete,
        StatementKind::Ddl => StatementKindDto::Ddl,
        StatementKind::Other => StatementKindDto::Other,
    }
}

pub fn cell_to_dto(value: &CellValue) -> CellValueDto {
    match value {
        CellValue::Null => CellValueDto::Null,
        CellValue::Bool(value) => CellValueDto::Bool(*value),
        CellValue::Int(value) => CellValueDto::Int(*value),
        CellValue::Float(value) => CellValueDto::Float(*value),
        CellValue::Decimal(value) => CellValueDto::Decimal(value.clone()),
        CellValue::Text(value) => CellValueDto::Text(value.clone()),
        CellValue::Bytes(value) => CellValueDto::Bytes(value.clone()),
        CellValue::Json(value) => CellValueDto::Json(value.clone()),
        CellValue::Date(value) => CellValueDto::Date(value.clone()),
        CellValue::Time(value) => CellValueDto::Time(value.clone()),
        CellValue::Timestamp(value) => CellValueDto::Timestamp(value.clone()),
    }
}

pub fn column_to_dto(column: &ColumnMeta) -> ColumnMetaDto {
    ColumnMetaDto {
        name: column.name().to_owned(),
        data_type: column.data_type().to_owned(),
        nullable: column.nullable(),
    }
}

pub fn row_batch_to_dto(batch: &RowBatch) -> RowBatchDto {
    RowBatchDto {
        index: batch.index(),
        rows: batch
            .rows()
            .iter()
            .map(|row| row.iter().map(cell_to_dto).collect())
            .collect(),
    }
}

pub fn query_started_to_dto(columns: &[ColumnMeta], kind: StatementKind) -> QueryStartedDto {
    QueryStartedDto {
        columns: columns.iter().map(column_to_dto).collect(),
        kind: kind_to_dto(kind),
    }
}

pub fn phase_to_dto(timing: &PhaseTiming) -> QueryPhaseDto {
    QueryPhaseDto {
        phase: phase_kind_to_dto(timing.phase()),
        status: phase_status_to_dto(timing.status()),
        duration_ms: timing.duration_ms(),
        detail: timing.detail().map(str::to_owned),
    }
}

fn phase_kind_to_dto(phase: QueryPhase) -> QueryPhaseDtoKind {
    match phase {
        QueryPhase::Connect => QueryPhaseDtoKind::Connect,
        QueryPhase::Prepare => QueryPhaseDtoKind::Prepare,
        QueryPhase::Send => QueryPhaseDtoKind::Send,
        QueryPhase::Execute => QueryPhaseDtoKind::Execute,
        QueryPhase::FirstRow => QueryPhaseDtoKind::FirstRow,
        QueryPhase::Stream => QueryPhaseDtoKind::Stream,
        QueryPhase::Finish => QueryPhaseDtoKind::Finish,
    }
}

fn phase_status_to_dto(status: PhaseStatus) -> QueryPhaseStatusDto {
    match status {
        PhaseStatus::Pending => QueryPhaseStatusDto::Pending,
        PhaseStatus::Running => QueryPhaseStatusDto::Running,
        PhaseStatus::Done => QueryPhaseStatusDto::Done,
        PhaseStatus::Skipped => QueryPhaseStatusDto::Skipped,
        PhaseStatus::Failed => QueryPhaseStatusDto::Failed,
    }
}

pub fn summary_to_dto(
    outcome: &QueryOutcome,
    statements: Vec<QueryStatementDto>,
) -> QuerySummaryDto {
    QuerySummaryDto {
        columns: outcome.columns().iter().map(column_to_dto).collect(),
        rows: outcome.rows(),
        affected_rows: outcome.affected_rows(),
        duration_ms: outcome.duration_ms(),
        cancelled: outcome.cancelled(),
        kind: kind_to_dto(outcome.kind()),
        phases: outcome.phases().iter().map(phase_to_dto).collect(),
        truncated: statements.iter().any(|statement| statement.truncated),
        statements,
    }
}

/// Estado inicial de una sentencia, listo para completarse con su duración y resultado.
pub fn statement_to_dto(
    index: usize,
    statement: &SqlStatement,
    state: QueryStatementStateDto,
) -> QueryStatementDto {
    let range = statement.range();
    QueryStatementDto {
        index: u32::try_from(index).unwrap_or(u32::MAX),
        start: range.start,
        end: range.end,
        state,
        duration_ms: None,
        rows: None,
        affected_rows: None,
        error: None,
        truncated: false,
    }
}

/// Vista previa del script con sus rangos, riesgo y token de confirmación.
pub fn preview_to_dto(
    script: &SqlScript,
    destructive: bool,
    requires_typed_confirmation: bool,
    token: Option<String>,
    expires_in_ms: u64,
) -> QueryPreviewDto {
    QueryPreviewDto {
        statements: script
            .statements()
            .iter()
            .enumerate()
            .map(|(index, statement)| {
                let range = statement.range();
                StatementPreviewDto {
                    index: u32::try_from(index).unwrap_or(u32::MAX),
                    start: range.start,
                    end: range.end,
                    kind: kind_to_dto(statement.kind()),
                    write: statement.is_write(),
                    destructive: statement.is_destructive(),
                }
            })
            .collect(),
        destructive,
        requires_confirmation: destructive,
        requires_typed_confirmation,
        token,
        expires_in_ms,
    }
}

pub fn error_dto(error: &DomainError) -> ErrorDto {
    ErrorDto {
        code: error.code().to_owned(),
        message: error.message().to_owned(),
        details: error.details().clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_07_7_summary_maps_measured_and_skipped_phases() {
        let phases = vec![
            PhaseTiming::new(QueryPhase::Connect, PhaseStatus::Done, Some(7), None),
            PhaseTiming::new(
                QueryPhase::Prepare,
                PhaseStatus::Skipped,
                None,
                Some("protocolo simple".to_owned()),
            ),
        ];
        let outcome = QueryOutcome::new(Vec::new(), 0, None, 42, false, StatementKind::Select)
            .with_phases(phases);

        let summary = summary_to_dto(&outcome, Vec::new());

        assert_eq!(summary.duration_ms, 42);
        assert_eq!(summary.phases.len(), 2);
        assert_eq!(summary.phases[1].phase, QueryPhaseDtoKind::Prepare);
        assert_eq!(summary.phases[1].status, QueryPhaseStatusDto::Skipped);
        assert_eq!(summary.phases[1].duration_ms, None);
        assert_eq!(
            summary.phases[1].detail.as_deref(),
            Some("protocolo simple")
        );
    }
}
