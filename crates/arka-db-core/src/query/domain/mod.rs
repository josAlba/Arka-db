// SPDX-License-Identifier: GPL-3.0-or-later

//! Dominio de consultas. Rust puro: sin E/S, async, serde ni reloj del sistema.

mod result;
mod statement;

pub use result::{
    CellValue, ColumnMeta, PhaseStatus, PhaseTiming, QueryOptions, QueryOutcome, QueryPhase,
    RowBatch,
};
pub use statement::{SqlStatement, StatementKind};
