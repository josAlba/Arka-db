// SPDX-License-Identifier: GPL-3.0-or-later

//! Conjunto de cambios que se aplica en una sola operación (F-08.2, F-08.3).

use crate::shared::{AppResult, DomainError};

use super::{PageRequest, RowPatch};

/// Cambios de una tabla. Se aplican en una transacción cuando el motor lo permite.
#[derive(Debug, Clone, PartialEq)]
pub struct DataApplyRequest {
    database: Option<String>,
    schema: Option<String>,
    table: String,
    patches: Vec<RowPatch>,
    confirm_typed: Option<String>,
}

impl DataApplyRequest {
    pub fn new(
        database: impl Into<String>,
        schema: impl Into<String>,
        table: impl Into<String>,
        patches: Vec<RowPatch>,
        confirm_typed: Option<String>,
    ) -> AppResult<Self> {
        if patches.is_empty() {
            return Err(DomainError::new(
                "data.no-changes",
                "La petición no contiene ningún cambio que aplicar",
            ));
        }

        // Reutiliza la validación y normalización de nombres de una página.
        let target = PageRequest::new(database, schema, table, 1, 0, None, false)?;

        Ok(Self {
            database: target.database().map(str::to_owned),
            schema: target.schema().map(str::to_owned),
            table: target.table().to_owned(),
            patches,
            confirm_typed,
        })
    }

    pub fn database(&self) -> Option<&str> {
        self.database.as_deref()
    }

    pub fn schema(&self) -> Option<&str> {
        self.schema.as_deref()
    }

    pub fn table(&self) -> &str {
        &self.table
    }

    pub fn patches(&self) -> &[RowPatch] {
        &self.patches
    }

    pub fn confirm_typed(&self) -> Option<&str> {
        self.confirm_typed.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::data::domain::CellEdit;
    use crate::query::CellValue;

    fn patch() -> RowPatch {
        let id = CellEdit::new("id", CellValue::Int(1)).expect("id");
        let name = CellEdit::new("name", CellValue::Text("Ana".to_owned())).expect("nombre");
        RowPatch::new(vec![id], vec![name]).expect("fila")
    }

    #[test]
    fn f_08_4_apply_request_requires_at_least_one_change() {
        let error = DataApplyRequest::new("shop", "public", "customers", Vec::new(), None)
            .expect_err("sin cambios");
        assert_eq!(error.code(), "data.no-changes");
    }

    #[test]
    fn f_08_4_apply_request_keeps_table_and_confirmation() {
        let request = DataApplyRequest::new(
            "shop",
            "public",
            " customers ",
            vec![patch()],
            Some("Tienda".to_owned()),
        )
        .expect("petición");

        assert_eq!(request.database(), Some("shop"));
        assert_eq!(request.schema(), Some("public"));
        assert_eq!(request.table(), "customers");
        assert_eq!(request.patches().len(), 1);
        assert_eq!(request.confirm_typed(), Some("Tienda"));
    }
}
