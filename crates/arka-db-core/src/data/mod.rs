// SPDX-License-Identifier: GPL-3.0-or-later

//! Contexto `data`: navegación y edición de filas con seguridad (F-08).

pub mod application;
pub mod domain;

pub use application::{
    apply_result_to_dto, cell_from_dto, change_from_dto, page_to_dto, ApplyDataChangesHandler,
    DataReader, DataWriter, ReadDataPageHandler,
};
pub use domain::{
    split_offset, CellEdit, DataApplyRequest, DataApplyResult, DataPage, PageRequest, RowPatch,
};
