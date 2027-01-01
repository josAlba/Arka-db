// SPDX-License-Identifier: GPL-3.0-or-later

//! Página de datos ya leída del motor (F-08.1).

use super::cell_edit::cell_as_read;
use crate::query::{CellValue, ColumnMeta};
use crate::shared::{AppResult, DomainError};

/// Filas y metadatos de una página. Todas las filas tienen exactamente una celda por columna.
#[derive(Debug, Clone, PartialEq)]
pub struct DataPage {
    columns: Vec<ColumnMeta>,
    rows: Vec<Vec<CellValue>>,
    total: Option<u64>,
    next_offset: Option<u32>,
}

impl DataPage {
    /// Cada celda queda en una forma que [`super::CellEdit`] acepta: lo leído siempre se puede
    /// devolver como clave primaria o valor original.
    pub fn new(
        columns: Vec<ColumnMeta>,
        rows: Vec<Vec<CellValue>>,
        total: Option<u64>,
        next_offset: Option<u32>,
    ) -> AppResult<Self> {
        for (index, row) in rows.iter().enumerate() {
            if row.len() != columns.len() {
                return Err(DomainError::new(
                    "data.incoherent-row",
                    "Una fila no tiene el mismo número de celdas que de columnas",
                )
                .with_detail("row", index.to_string())
                .with_detail("cells", row.len().to_string())
                .with_detail("columns", columns.len().to_string()));
            }
        }

        let rows = rows
            .into_iter()
            .map(|row| row.into_iter().map(cell_as_read).collect())
            .collect();
        Ok(Self {
            columns,
            rows,
            total,
            next_offset,
        })
    }

    pub fn columns(&self) -> &[ColumnMeta] {
        &self.columns
    }

    pub fn rows(&self) -> &[Vec<CellValue>] {
        &self.rows
    }

    pub fn total(&self) -> Option<u64> {
        self.total
    }

    pub fn next_offset(&self) -> Option<u32> {
        self.next_offset
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(name: &str) -> ColumnMeta {
        ColumnMeta::new(name, "INTEGER", true).expect("columna")
    }

    #[test]
    fn f_08_1_data_page_keeps_total_and_next_offset() {
        let page = DataPage::new(
            vec![column("id")],
            vec![vec![CellValue::Int(1)], vec![CellValue::Null]],
            Some(10),
            Some(2),
        )
        .expect("página");

        assert_eq!(page.columns().len(), 1);
        assert_eq!(page.rows().len(), 2);
        assert_eq!(page.total(), Some(10));
        assert_eq!(page.next_offset(), Some(2));
    }

    #[test]
    fn f_08_1_data_page_rejects_rows_that_do_not_match_the_columns() {
        let error = DataPage::new(vec![column("id")], vec![Vec::new()], None, None)
            .expect_err("fila incoherente");
        assert_eq!(error.code(), "data.incoherent-row");
    }
}
