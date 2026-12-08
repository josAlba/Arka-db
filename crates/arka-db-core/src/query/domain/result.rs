// SPDX-License-Identifier: GPL-3.0-or-later

//! Valores, metadatos y resumen de un resultado (F-07.1, F-07.2).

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

/// Resumen final de una ejecución.
#[derive(Debug, Clone, PartialEq)]
pub struct QueryOutcome {
    columns: Vec<ColumnMeta>,
    rows: u64,
    affected_rows: Option<u64>,
    duration_ms: u64,
    cancelled: bool,
    kind: StatementKind,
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
        }
    }

    /// La duración la mide la aplicación con el `Clock`; el adaptador no decide el tiempo.
    pub fn with_duration_ms(mut self, duration_ms: u64) -> Self {
        self.duration_ms = duration_ms;
        self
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
}

/// Opciones de ejecución por sentencia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryOptions {
    pub max_rows: u32,
}

impl QueryOptions {
    pub const DEFAULT_MAX_ROWS: u32 = 10_000;

    pub fn new(max_rows: u32) -> Self {
        if max_rows == 0 {
            Self::default()
        } else {
            Self { max_rows }
        }
    }

    pub fn from_optional(max_rows: Option<u32>) -> Self {
        max_rows.map(Self::new).unwrap_or_default()
    }
}

impl Default for QueryOptions {
    fn default() -> Self {
        Self {
            max_rows: Self::DEFAULT_MAX_ROWS,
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
