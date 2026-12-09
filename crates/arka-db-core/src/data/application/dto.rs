// SPDX-License-Identifier: GPL-3.0-or-later

//! Conversiones de dominio a DTO del contrato para `data`.

use arka_db_contract::data::{DataApplyResultDto, DataPageDto};
use arka_db_contract::query::CellValueDto;

use crate::data::domain::{CellEdit, DataApplyResult, DataPage};
use crate::query::{cell_to_dto, column_to_dto, CellValue};
use crate::shared::AppResult;

/// Convierte una celda del contrato al value object del dominio, validando el valor.
pub fn cell_from_dto(value: CellValueDto) -> CellValue {
    match value {
        CellValueDto::Null => CellValue::Null,
        CellValueDto::Bool(value) => CellValue::Bool(value),
        CellValueDto::Int(value) => CellValue::Int(value),
        CellValueDto::Float(value) => CellValue::Float(value),
        CellValueDto::Decimal(value) => CellValue::Decimal(value),
        CellValueDto::Text(value) => CellValue::Text(value),
        CellValueDto::Bytes(value) => CellValue::Bytes(value),
        CellValueDto::Json(value) => CellValue::Json(value),
        CellValueDto::Date(value) => CellValue::Date(value),
        CellValueDto::Time(value) => CellValue::Time(value),
        CellValueDto::Timestamp(value) => CellValue::Timestamp(value),
    }
}

pub fn change_from_dto(change: arka_db_contract::data::ColumnChangeDto) -> AppResult<CellEdit> {
    CellEdit::new(change.column, cell_from_dto(change.value))
}

pub fn page_to_dto(page: &DataPage) -> DataPageDto {
    DataPageDto {
        columns: page.columns().iter().map(column_to_dto).collect(),
        rows: page
            .rows()
            .iter()
            .map(|row| row.iter().map(cell_to_dto).collect())
            .collect(),
        total: page.total(),
        next_offset: page.next_offset(),
    }
}

pub fn apply_result_to_dto(result: &DataApplyResult) -> DataApplyResultDto {
    DataApplyResultDto {
        affected: result.affected(),
        sql_preview: result.sql_preview().to_owned(),
    }
}
