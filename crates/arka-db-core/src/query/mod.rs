// SPDX-License-Identifier: GPL-3.0-or-later

//! Contexto `query`: editor, ejecución, resultados y cancelación.

pub mod application;
pub mod domain;

pub use application::{
    cell_to_dto, column_to_dto, error_dto, kind_to_dto, phase_to_dto, preview_to_dto,
    query_started_to_dto, row_batch_to_dto, statement_to_dto, summary_to_dto, syntax_for,
    ConfirmationSigner, ConnectionReader, ExecuteQueryHandler, PreviewQueryHandler, QueryExecutor,
    QueryRecord, QueryRecordState, QueryRecorder, QueryRisk, CONFIRMATION_TTL_MS,
};
pub use domain::{
    CellValue, ColumnMeta, PhaseStatus, PhaseTiming, QueryOptions, QueryOutcome, QueryPhase,
    RowBatch, SessionScope, SqlScript, SqlStatement, SqlSyntax, StatementKind, TransactionControl,
};

/// Los adaptadores no dependen del contrato; lo reciben reexportado por el núcleo.
pub use arka_db_contract::query::{
    QueryConfirmationDto, QUERY_FAILED, QUERY_FINISHED, QUERY_PHASE, QUERY_ROWS, QUERY_STARTED,
    QUERY_STATEMENT,
};
pub use arka_db_contract::StreamEvent;
