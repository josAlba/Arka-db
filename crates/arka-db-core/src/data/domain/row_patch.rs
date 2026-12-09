// SPDX-License-Identifier: GPL-3.0-or-later

//! Cambio de una fila identificada por su clave primaria (F-08.2, F-08.3).

use std::collections::HashSet;

use crate::shared::{AppResult, DomainError};

use super::CellEdit;

/// Clave primaria original + columnas modificadas.
///
/// Un `changes` vacío representa un borrado. La PK nunca se puede omitir: sin ella el motor
/// no podría construir un `WHERE` seguro y la edición quedaría deshabilitada.
#[derive(Debug, Clone, PartialEq)]
pub struct RowPatch {
    primary_key: Vec<CellEdit>,
    changes: Vec<CellEdit>,
}

impl RowPatch {
    pub fn new(primary_key: Vec<CellEdit>, changes: Vec<CellEdit>) -> AppResult<Self> {
        if primary_key.is_empty() {
            return Err(DomainError::new(
                "data.primary-key-required",
                "La fila necesita su clave primaria para editarse o borrarse",
            ));
        }

        let mut seen = HashSet::new();
        for edit in primary_key.iter().chain(changes.iter()) {
            if !seen.insert(edit.column()) {
                return Err(DomainError::new(
                    "data.duplicate-column",
                    "Una fila no puede repetir la misma columna",
                )
                .with_detail("column", edit.column()));
            }
        }

        Ok(Self {
            primary_key,
            changes,
        })
    }

    pub fn primary_key(&self) -> &[CellEdit] {
        &self.primary_key
    }

    pub fn changes(&self) -> &[CellEdit] {
        &self.changes
    }

    /// `true` si la fila se elimina en vez de actualizarse.
    pub fn is_delete(&self) -> bool {
        self.changes.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::query::CellValue;

    fn edit(column: &str) -> CellEdit {
        CellEdit::new(column, CellValue::Text("x".to_owned())).expect("cambio")
    }

    #[test]
    fn f_08_3_row_patch_requires_a_primary_key() {
        let error = RowPatch::new(Vec::new(), vec![edit("name")]).expect_err("sin PK");
        assert_eq!(error.code(), "data.primary-key-required");
    }

    #[test]
    fn f_08_2_row_patch_rejects_duplicate_columns() {
        let error = RowPatch::new(vec![edit("id")], vec![edit("id")]).expect_err("duplicada");
        assert_eq!(error.code(), "data.duplicate-column");

        let error =
            RowPatch::new(vec![edit("id"), edit("id")], Vec::new()).expect_err("PK duplicada");
        assert_eq!(error.code(), "data.duplicate-column");

        let error = RowPatch::new(vec![edit("id")], vec![edit("a"), edit("a")])
            .expect_err("cambios duplicados");
        assert_eq!(error.code(), "data.duplicate-column");
    }

    #[test]
    fn f_08_3_an_empty_change_list_is_a_delete() {
        let patch = RowPatch::new(vec![edit("id")], Vec::new()).expect("borrado");
        assert!(patch.is_delete());
        assert_eq!(patch.primary_key().len(), 1);
        assert!(patch.changes().is_empty());
    }
}
