// SPDX-License-Identifier: GPL-3.0-or-later

//! Resultado de aplicar cambios (F-08.2, F-08.5).

use crate::shared::{AppResult, DomainError};

/// Filas afectadas y SQL generado con identificadores citados y placeholders.
///
/// La vista previa nunca contiene literales de valores: el SQL que se ejecuta usa parámetros.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataApplyResult {
    affected: u64,
    sql_preview: String,
}

impl DataApplyResult {
    pub fn new(affected: u64, sql_preview: impl Into<String>) -> AppResult<Self> {
        let sql_preview = sql_preview.into();
        if sql_preview.trim().is_empty() {
            return Err(DomainError::new(
                "data.invalid-sql-preview",
                "El SQL de vista previa no puede estar vacío",
            ));
        }
        Ok(Self {
            affected,
            sql_preview,
        })
    }

    pub fn affected(&self) -> u64 {
        self.affected
    }

    pub fn sql_preview(&self) -> &str {
        &self.sql_preview
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_08_2_apply_result_keeps_rows_and_preview() {
        let result = DataApplyResult::new(2, "UPDATE \"t\" SET \"a\" = $1 WHERE \"id\" = $2")
            .expect("resultado");
        assert_eq!(result.affected(), 2);
        assert!(result.sql_preview().contains("$1"));
        assert!(!result.sql_preview().contains("'"));
    }

    #[test]
    fn f_08_5_apply_result_rejects_an_empty_preview() {
        assert_eq!(
            DataApplyResult::new(0, "  ").expect_err("vacío").code(),
            "data.invalid-sql-preview"
        );
    }
}
