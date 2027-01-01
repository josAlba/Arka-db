// SPDX-License-Identifier: GPL-3.0-or-later

//! Dominio de consultas. Rust puro: sin E/S, async, serde ni reloj del sistema.

mod result;
mod script;
mod statement;
mod syntax;

pub use result::{
    CellValue, ColumnMeta, PhaseStatus, PhaseTiming, QueryOptions, QueryOutcome, QueryPhase,
    RowBatch, SessionScope,
};
pub use script::SqlScript;
pub use statement::{SqlStatement, StatementKind, TransactionControl};
pub use syntax::SqlSyntax;
