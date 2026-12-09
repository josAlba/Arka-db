// SPDX-License-Identifier: GPL-3.0-or-later

//! Petición de una página de datos (F-08.1).

use crate::shared::{AppResult, DomainError};

/// Página acotada de filas. El límite máximo evita que un grid accidental intente cargar una
/// tabla completa; el total y las páginas siguientes se piden aparte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageRequest {
    database: Option<String>,
    schema: Option<String>,
    table: String,
    limit: u32,
    offset: u32,
    order_by: Option<String>,
    descending: bool,
}

impl PageRequest {
    pub const DEFAULT_LIMIT: u32 = 100;
    pub const MAX_LIMIT: u32 = 1_000;

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        database: impl Into<String>,
        schema: impl Into<String>,
        table: impl Into<String>,
        limit: u32,
        offset: u32,
        order_by: Option<String>,
        descending: bool,
    ) -> AppResult<Self> {
        let database = optional_identifier(database.into(), "base de datos")?;
        let schema = optional_identifier(schema.into(), "esquema")?;
        let table = required_identifier(table.into(), "tabla")?;

        if !(1..=Self::MAX_LIMIT).contains(&limit) {
            return Err(DomainError::new(
                "data.invalid-limit",
                format!(
                    "El límite de la página debe estar entre 1 y {}",
                    Self::MAX_LIMIT
                ),
            )
            .with_detail("limit", limit.to_string()));
        }

        let order_by = order_by
            .map(|column| {
                let column = column.trim().to_owned();
                if column.is_empty() {
                    return Err(DomainError::new(
                        "data.invalid-column",
                        "La columna de orden no puede estar vacía",
                    ));
                }
                if column.contains('\0') {
                    return Err(DomainError::new(
                        "data.invalid-column",
                        "La columna de orden contiene un carácter no válido",
                    ));
                }
                Ok(column)
            })
            .transpose()?;

        Ok(Self {
            database,
            schema,
            table,
            limit,
            offset,
            order_by,
            descending,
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

    pub fn limit(&self) -> u32 {
        self.limit
    }

    pub fn offset(&self) -> u32 {
        self.offset
    }

    pub fn order_by(&self) -> Option<&str> {
        self.order_by.as_deref()
    }

    pub fn descending(&self) -> bool {
        self.descending
    }
}

fn optional_identifier(value: String, subject: &'static str) -> AppResult<Option<String>> {
    let value = value.trim().to_owned();
    if value.is_empty() {
        return Ok(None);
    }
    if value.contains('\0') {
        return Err(DomainError::new(
            "data.invalid-identifier",
            format!("El nombre de la {subject} contiene un carácter no válido"),
        ));
    }
    Ok(Some(value))
}

fn required_identifier(value: String, subject: &'static str) -> AppResult<String> {
    let value = value.trim().to_owned();
    if value.is_empty() {
        return Err(DomainError::new(
            "data.invalid-table",
            format!("El nombre de la {subject} no puede estar vacío"),
        ));
    }
    if value.contains('\0') {
        return Err(DomainError::new(
            "data.invalid-table",
            format!("El nombre de la {subject} contiene un carácter no válido"),
        ));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(limit: u32) -> AppResult<PageRequest> {
        PageRequest::new("shop", "public", "customers", limit, 0, None, false)
    }

    #[test]
    fn f_08_1_page_request_bounds_the_limit() {
        assert_eq!(request(0).expect_err("cero").code(), "data.invalid-limit");
        assert_eq!(
            request(PageRequest::MAX_LIMIT + 1)
                .expect_err("demasiado")
                .code(),
            "data.invalid-limit"
        );
        assert_eq!(request(1).expect("mínimo").limit(), 1);
        assert_eq!(
            request(PageRequest::MAX_LIMIT).expect("máximo").limit(),
            PageRequest::MAX_LIMIT
        );
    }

    #[test]
    fn f_08_1_page_request_normalizes_names_and_order() {
        let page = PageRequest::new(
            " shop ",
            " ",
            " customers ",
            50,
            20,
            Some(" name ".to_owned()),
            true,
        )
        .expect("página");

        assert_eq!(page.database(), Some("shop"));
        assert_eq!(page.schema(), None);
        assert_eq!(page.table(), "customers");
        assert_eq!(page.order_by(), Some("name"));
        assert!(page.descending());
        assert_eq!(page.offset(), 20);
    }

    #[test]
    fn f_08_1_page_request_rejects_empty_table_and_nul_identifiers() {
        assert_eq!(
            PageRequest::new("", "", " ", 10, 0, None, false)
                .expect_err("tabla")
                .code(),
            "data.invalid-table"
        );
        assert_eq!(
            PageRequest::new("", "", "a\0b", 10, 0, None, false)
                .expect_err("nul")
                .code(),
            "data.invalid-table"
        );
        assert_eq!(
            PageRequest::new("", "a\0b", "t", 10, 0, None, false)
                .expect_err("nul esquema")
                .code(),
            "data.invalid-identifier"
        );
    }
}
