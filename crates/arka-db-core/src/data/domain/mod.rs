// SPDX-License-Identifier: GPL-3.0-or-later

//! Dominio de datos. Rust puro: sin E/S, async, serde ni reloj del sistema.

mod apply_request;
mod apply_result;
mod cell_edit;
mod data_page;
mod page_request;
mod row_patch;

pub use apply_request::DataApplyRequest;
pub use apply_result::DataApplyResult;
pub use cell_edit::{split_offset, CellEdit};
pub use data_page::DataPage;
pub use page_request::PageRequest;
pub use row_patch::RowPatch;
