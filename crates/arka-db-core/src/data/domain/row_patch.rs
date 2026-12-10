// SPDX-License-Identifier: GPL-3.0-or-later

//! Cambio de una fila identificada por su clave primaria (F-08.2, F-08.3).

use std::collections::HashSet;

use crate::shared::{AppResult, DomainError};

use super::CellEdit;

/// Clave primaria original + columnas modificadas + valores originales esperados.
///
/// Un `changes` vacío representa un borrado. La PK nunca se puede omitir: sin ella el motor
/// no podría construir un `WHERE` seguro y la edición quedaría deshabilitada.
///
/// `expected` son los valores que la fila tenía al leerla (columnas editadas y, si existe, la
/// versión o `updated_at`). Entran en el `WHERE` para la concurrencia optimista (F-08.4, #67):
/// si otra persona cambió la fila, la sentencia no afecta a ninguna y el adaptador devuelve
/// `data.conflict` en vez de sobrescribir.
#[derive(Debug, Clone, PartialEq)]
pub struct RowPatch {
    primary_key: Vec<CellEdit>,
    changes: Vec<CellEdit>,
    expected: Vec<CellEdit>,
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
            expected: Vec::new(),
        })
    }

    /// Añade los valores originales que la fila debe conservar para aplicar el cambio.
    pub fn with_expected(mut self, expected: Vec<CellEdit>) -> AppResult<Self> {
        let mut seen: HashSet<&str> = self.primary_key.iter().map(CellEdit::column).collect();
        for edit in &expected {
            if !seen.insert(edit.column()) {
                return Err(DomainError::new(
                    "data.duplicate-column",
                    "Un valor original no puede repetir una columna ni la clave primaria",
                )
                .with_detail("column", edit.column()));
            }
        }
        self.expected = expected;
        Ok(self)
    }

    pub fn expected(&self) -> &[CellEdit] {
        &self.expected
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

    #[test]
    fn f_08_4_issue_67_a_patch_carries_the_original_values_for_optimistic_concurrency() {
        let patch = RowPatch::new(vec![edit("id")], vec![edit("name")])
            .expect("fila")
            .with_expected(vec![edit("name"), edit("updated_at")])
            .expect("originales");

        let columns: Vec<_> = patch.expected().iter().map(CellEdit::column).collect();
        assert_eq!(columns, vec!["name", "updated_at"]);
        assert!(RowPatch::new(vec![edit("id")], vec![edit("name")])
            .expect("fila")
            .expected()
            .is_empty());
    }

    #[test]
    fn f_08_4_issue_67_expected_values_cannot_repeat_columns_or_the_primary_key() {
        let base = RowPatch::new(vec![edit("id")], vec![edit("name")]).expect("fila");

        let error = base
            .clone()
            .with_expected(vec![edit("name"), edit("name")])
            .expect_err("duplicada");
        assert_eq!(error.code(), "data.duplicate-column");

        let error = base
            .with_expected(vec![edit("id")])
            .expect_err("la PK ya está en el WHERE");
        assert_eq!(error.code(), "data.duplicate-column");
    }
}
