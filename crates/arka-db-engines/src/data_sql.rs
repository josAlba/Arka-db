// SPDX-License-Identifier: GPL-3.0-or-later

//! Utilidades compartidas para generar SQL de datos.
//!
//! Los identificadores siempre se citan según el dialecto y los valores nunca se interpolan:
//! la vista previa usa placeholders (`$1` o `?`) y la ejecución usa binding nativo.

use arka_db_core::connections::ConnectionProfile;
use arka_db_core::data::{DataApplyRequest, PageRequest, RowPatch};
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

    /// Igualdad que trata `NULL = NULL` como cierto: un valor original nulo también se protege.
    pub(crate) fn null_safe_equals(self, column: &str, value: &str) -> String {
        match self {
            Self::Postgres => format!("{column} IS NOT DISTINCT FROM {value}"),
            Self::MySql => format!("{column} <=> {value}"),
            Self::Sqlite => format!("{column} IS {value}"),
        }
    }
}

/// Concurrencia optimista (F-08.4, #67): si la sentencia no tocó ninguna fila, alguien la
/// cambió o la borró desde que se leyó. El adaptador revierte la transacción y no sobrescribe.
pub(crate) fn ensure_row_matched(affected: u64, row: usize) -> AppResult<()> {
    if affected == 0 {
        return Err(DomainError::new(
            "data.conflict",
            "La fila cambió o se borró desde que se leyó: recarga los datos y vuelve a editar",
        )
        .with_detail("row", (row + 1).to_string()));
    }
    Ok(())
}

/// `ORDER BY` de una página: la columna pedida y la clave primaria como desempate, en el mismo
/// sentido para que el motor pueda recorrer un índice. Sin columna pedida manda la clave
/// primaria; sin ninguna de las dos no hay orden.
pub(crate) fn order_clause(
    request: &PageRequest,
    primary_key: &[String],
    expression: impl Fn(&str) -> AppResult<String>,
) -> AppResult<String> {
    let direction = if request.order_by().is_some() && request.descending() {
        "DESC"
    } else {
        "ASC"
    };
    let tie_breakers = primary_key
        .iter()
        .map(String::as_str)
        .filter(|column| Some(*column) != request.order_by());
    let columns = request
        .order_by()
        .into_iter()
        .chain(tie_breakers)
        .map(|column| Ok(format!("{} {direction}", expression(column)?)))
        .collect::<AppResult<Vec<_>>>()?;
    Ok(if columns.is_empty() {
        String::new()
    } else {
        format!(" ORDER BY {}", columns.join(", "))
    })
}

/// Filas que se piden: una más que la página para saber si hay siguiente sin contar la tabla.
pub(crate) fn fetch_limit(request: &PageRequest) -> i64 {
    i64::from(request.limit()) + 1
}

/// Descarta la fila de sobra y devuelve el offset de la página siguiente, si la hay.
pub(crate) fn take_next_offset<T>(rows: &mut Vec<T>, request: &PageRequest) -> Option<u32> {
    let limit = request.limit() as usize;
    if rows.len() <= limit {
        return None;
    }
    rows.truncate(limit);
    request.offset().checked_add(request.limit())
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
            push_expected(dialect, patch, &mut index, &mut conditions)?;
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
            push_expected(dialect, patch, &mut index, &mut conditions)?;
            statements.push(format!(
                "UPDATE {target} SET {} WHERE {}",
                assignments.join(", "),
                conditions.join(" AND ")
            ));
        }
    }

    Ok(statements.join(";\n"))
}

fn push_expected(
    dialect: DataDialect,
    patch: &RowPatch,
    index: &mut usize,
    conditions: &mut Vec<String>,
) -> AppResult<()> {
    for edit in patch.expected() {
        conditions.push(
            dialect.null_safe_equals(&dialect.quote(edit.column())?, &dialect.placeholder(*index)),
        );
        *index += 1;
    }
    Ok(())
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

    fn page_request(order_by: Option<&str>, descending: bool) -> PageRequest {
        PageRequest::new("", "", "t", 2, 4, order_by.map(str::to_owned), descending)
            .expect("página")
    }

    #[test]
    fn f_08_1_the_primary_key_orders_and_breaks_ties() {
        let key = ["b".to_owned(), "a".to_owned()];
        let clause = |order_by, descending, key: &[String]| {
            order_clause(&page_request(order_by, descending), key, |column| {
                DataDialect::Postgres.quote(column)
            })
            .expect("orden")
        };
        assert_eq!(clause(None, false, &key), " ORDER BY \"b\" ASC, \"a\" ASC");
        assert_eq!(
            clause(Some("name"), true, &key),
            " ORDER BY \"name\" DESC, \"b\" DESC, \"a\" DESC"
        );
        assert_eq!(
            clause(Some("a"), false, &key),
            " ORDER BY \"a\" ASC, \"b\" ASC"
        );
        assert_eq!(clause(None, false, &[]), "");
    }

    #[test]
    fn f_08_1_the_extra_row_decides_the_next_offset() {
        let request = page_request(None, false);
        assert_eq!(fetch_limit(&request), 3);
        let mut full = vec![1, 2, 3];
        assert_eq!(take_next_offset(&mut full, &request), Some(6));
        assert_eq!(full, [1, 2]);
        assert_eq!(take_next_offset(&mut full, &request), None);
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
    fn f_08_4_issue_67_preview_adds_null_safe_conditions_for_the_original_values() {
        let patch = RowPatch::new(vec![edit("id")], vec![edit("name")])
            .expect("fila")
            .with_expected(vec![edit("name"), edit("updated_at")])
            .expect("originales");

        let pg = preview(
            DataDialect::Postgres,
            "public",
            "customers",
            std::slice::from_ref(&patch),
        )
        .expect("pg");
        assert_eq!(
            pg,
            "UPDATE \"public\".\"customers\" SET \"name\" = $1 WHERE \"id\" = $2 \
             AND \"name\" IS NOT DISTINCT FROM $3 AND \"updated_at\" IS NOT DISTINCT FROM $4"
        );

        let mysql = preview(
            DataDialect::MySql,
            "shop",
            "customers",
            std::slice::from_ref(&patch),
        )
        .expect("mysql");
        assert!(mysql.ends_with("WHERE `id` = ? AND `name` <=> ? AND `updated_at` <=> ?"));

        let sqlite = preview(DataDialect::Sqlite, "main", "customers", &[patch]).expect("sqlite");
        assert!(sqlite.ends_with("WHERE \"id\" = ? AND \"name\" IS ? AND \"updated_at\" IS ?"));
    }

    #[test]
    fn f_08_4_issue_67_zero_affected_rows_is_a_stable_conflict() {
        let error = ensure_row_matched(0, 2).expect_err("conflicto");
        assert_eq!(error.code(), "data.conflict");
        assert_eq!(error.details().get("row").map(String::as_str), Some("3"));
        ensure_row_matched(1, 0).expect("fila encontrada");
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
