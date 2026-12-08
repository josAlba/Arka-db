// SPDX-License-Identifier: GPL-3.0-or-later

//! Conversiones de dominio a DTO del contrato para `query`.

use arka_db_contract::query::{
    CellValueDto, ColumnMetaDto, QueryStartedDto, QuerySummaryDto, RowBatchDto, StatementKindDto,
};
use arka_db_contract::ErrorDto;

use crate::query::domain::{CellValue, ColumnMeta, QueryOutcome, RowBatch, StatementKind};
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

pub fn summary_to_dto(outcome: &QueryOutcome) -> QuerySummaryDto {
    QuerySummaryDto {
        columns: outcome.columns().iter().map(column_to_dto).collect(),
        rows: outcome.rows(),
        affected_rows: outcome.affected_rows(),
        duration_ms: outcome.duration_ms(),
        cancelled: outcome.cancelled(),
        kind: kind_to_dto(outcome.kind()),
    }
}

pub fn error_dto(error: &DomainError) -> ErrorDto {
    ErrorDto {
        code: error.code().to_owned(),
        message: error.message().to_owned(),
        details: error.details().clone(),
    }
}
