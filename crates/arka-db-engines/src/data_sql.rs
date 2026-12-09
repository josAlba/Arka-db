// SPDX-License-Identifier: GPL-3.0-or-later

//! Utilidades compartidas para generar SQL de datos.
//!
//! Los identificadores siempre se citan según el dialecto y los valores nunca se interpolan:
//! la vista previa usa placeholders (`$1` o `?`) y la ejecución usa binding nativo.

use arka_db_core::connections::ConnectionProfile;
use arka_db_core::data::{DataApplyRequest, RowPatch};
use arka_db_core::shared::{AppResult, DomainError};

/// Dialecto de citado y de placeholders para el SQL de datos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DataDialect {
    Postgres,
    MySql,
    Sqlite,
}

impl DataDialect {
    pub(crate) fn quote(self, identifier: &str) -> AppResult<String> {
        ensure_identifier(identifier)?;
        Ok(match self {
            Self::Postgres | Self::Sqlite => format!("\"{}\"", identifier.replace('"', "\"\"")),
            Self::MySql => format!("`{}`", identifier.replace('`', "``")),
        })
    }

    pub(crate) fn placeholder(self, index: usize) -> String {
        match self {
            Self::Postgres => format!("${index}"),
            Self::MySql | Self::Sqlite => "?".to_owned(),
        }
    }
}

/// Resuelve el nombre cualificado (`esquema.tabla`) y cita cada parte.
pub(crate) fn qualified_name(dialect: DataDialect, schema: &str, table: &str) -> AppResult<String> {
    Ok(format!(
        "{}.{}",
        dialect.quote(schema)?,
        dialect.quote(table)?
    ))
}

/// Vista previa de los cambios, sin literales de valores.
pub(crate) fn preview(
    dialect: DataDialect,
    schema: &str,
    table: &str,
    patches: &[RowPatch],
) -> AppResult<String> {
    let target = qualified_name(dialect, schema, table)?;
    let mut statements = Vec::with_capacity(patches.len());

    for patch in patches {
        let mut index = 1usize;
        if patch.is_delete() {
            let mut conditions = Vec::with_capacity(patch.primary_key().len());
            for edit in patch.primary_key() {
                conditions.push(format!(
                    "{} = {}",
                    dialect.quote(edit.column())?,
                    dialect.placeholder(index)
                ));
                index += 1;
            }
            statements.push(format!(
                "DELETE FROM {target} WHERE {}",
                conditions.join(" AND ")
            ));
        } else {
            let mut assignments = Vec::with_capacity(patch.changes().len());
            for edit in patch.changes() {
                assignments.push(format!(
                    "{} = {}",
                    dialect.quote(edit.column())?,
                    dialect.placeholder(index)
                ));
                index += 1;
            }
            let mut conditions = Vec::with_capacity(patch.primary_key().len());
            for edit in patch.primary_key() {
                conditions.push(format!(
                    "{} = {}",
                    dialect.quote(edit.column())?,
                    dialect.placeholder(index)
                ));
                index += 1;
            }
            statements.push(format!(
                "UPDATE {target} SET {} WHERE {}",
                assignments.join(", "),
                conditions.join(" AND ")
            ));
        }
    }

    Ok(statements.join(";\n"))
}

/// Guardias de seguridad que repite cada adaptador de escritura.
pub(crate) fn guard_write(
    profile: &ConnectionProfile,
    request: &DataApplyRequest,
) -> AppResult<()> {
    if profile.read_only().is_locked() {
        return Err(DomainError::new(
            "data.read-only",
            "La conexión está en solo lectura: desbloquea la sesión para editar datos",
        )
        .with_detail("connection", profile.id().as_str()));
    }

    if profile.environment().is_production()
        && request.confirm_typed() != Some(profile.name().as_str())
    {
        return Err(DomainError::new(
            "data.confirmation-required",
            "La confirmación tipada no coincide con el nombre de la conexión",
        )
        .with_detail("connection", profile.id().as_str())
        .with_detail("expected", profile.name().as_str()));
    }

    Ok(())
}

pub(crate) fn ensure_identifier(identifier: &str) -> AppResult<()> {
    if identifier.trim().is_empty() {
        return Err(DomainError::new(
            "data.invalid-identifier",
            "El identificador no puede estar vacío",
        ));
    }
    if identifier.contains('\0') {
        return Err(DomainError::new(
            "data.invalid-identifier",
            "El identificador contiene un carácter nulo no permitido",
        ));
    }
    if identifier.chars().any(char::is_control) {
        return Err(DomainError::new(
            "data.invalid-identifier",
            "El identificador contiene caracteres de control",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use arka_db_core::data::CellEdit;
    use arka_db_core::query::CellValue;

    use super::*;

    fn edit(column: &str) -> CellEdit {
        CellEdit::new(column, CellValue::Text("x".to_owned())).expect("cambio")
    }

    #[test]
    fn f_08_5_identifiers_are_quoted_per_dialect() {
        assert_eq!(
            DataDialect::Postgres.quote("customers").expect("pg"),
            "\"customers\""
        );
        assert_eq!(
            DataDialect::Sqlite.quote("customers").expect("sqlite"),
            "\"customers\""
        );
        assert_eq!(
            DataDialect::MySql.quote("customers").expect("mysql"),
            "`customers`"
        );
        assert_eq!(
            DataDialect::Postgres.quote("a\"b").expect("escape pg"),
            "\"a\"\"b\""
        );
        assert_eq!(
            DataDialect::MySql.quote("a`b").expect("escape mysql"),
            "`a``b`"
        );
    }

    #[test]
    fn f_08_5_preview_uses_placeholders_and_no_literals() {
        let patch =
            RowPatch::new(vec![edit("id")], vec![edit("name"), edit("email")]).expect("fila");
        let sql = preview(DataDialect::Postgres, "public", "customers", &[patch]).expect("preview");

        assert_eq!(
            sql,
            "UPDATE \"public\".\"customers\" SET \"name\" = $1, \"email\" = $2 WHERE \"id\" = $3"
        );
        assert!(!sql.contains("'x'"));
    }

    #[test]
    fn f_08_3_preview_delete_uses_the_primary_key() {
        let patch = RowPatch::new(vec![edit("id")], Vec::new()).expect("fila");
        let sql = preview(DataDialect::MySql, "shop", "customers", &[patch]).expect("preview");
        assert_eq!(sql, "DELETE FROM `shop`.`customers` WHERE `id` = ?");
    }

    #[test]
    fn f_08_5_identifiers_reject_nul_and_controls() {
        assert_eq!(
            ensure_identifier("a\0b").expect_err("nul").code(),
            "data.invalid-identifier"
        );
        assert_eq!(
            ensure_identifier("a\nb").expect_err("control").code(),
            "data.invalid-identifier"
        );
        assert_eq!(
            ensure_identifier("  ").expect_err("vacío").code(),
            "data.invalid-identifier"
        );
    }
}
