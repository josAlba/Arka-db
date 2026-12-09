// SPDX-License-Identifier: GPL-3.0-or-later

//! Consultas guardadas por la persona usuaria (F-11.2).

use std::collections::BTreeSet;

use super::validation::{optional_text, required_text};
use crate::shared::{AppResult, DomainError, Timestamp};

/// Identificador de una consulta guardada. No se reutiliza aunque se borre.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SavedQueryId(String);

impl SavedQueryId {
    pub fn new(value: impl Into<String>) -> AppResult<Self> {
        let value = required_text(
            &value.into(),
            "history.invalid-saved-query-id",
            "La consulta guardada necesita un identificador",
            "id",
        )?;
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Consulta guardada: nombre único por carpeta, SQL y etiquetas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedQuery {
    id: SavedQueryId,
    name: String,
    folder: Option<String>,
    connection: Option<String>,
    sql: String,
    tags: Vec<String>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

impl SavedQuery {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: SavedQueryId,
        name: impl Into<String>,
        folder: Option<String>,
        connection: Option<String>,
        sql: impl Into<String>,
        tags: Vec<String>,
        created_at: Timestamp,
        updated_at: Timestamp,
    ) -> AppResult<Self> {
        let name = required_text(
            &name.into(),
            "history.invalid-saved-query",
            "La consulta guardada necesita un nombre",
            "name",
        )?;
        let folder = optional_text(
            folder,
            "history.invalid-saved-query",
            "La carpeta de la consulta no es válida",
            "folder",
        )?;
        let connection = optional_text(
            connection,
            "history.invalid-saved-query",
            "La conexión de la consulta no es válida",
            "connection",
        )?;
        let sql = required_text(
            &sql.into(),
            "history.invalid-saved-query",
            "La consulta guardada necesita SQL",
            "sql",
        )?;
        let tags = valid_tags(tags)?;

        Ok(Self {
            id,
            name,
            folder,
            connection,
            sql,
            tags,
            created_at,
            updated_at,
        })
    }

    pub fn id(&self) -> &str {
        self.id.as_str()
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn folder(&self) -> Option<&str> {
        self.folder.as_deref()
    }
    pub fn connection(&self) -> Option<&str> {
        self.connection.as_deref()
    }
    pub fn sql(&self) -> &str {
        &self.sql
    }
    pub fn tags(&self) -> &[String] {
        &self.tags
    }
    pub fn created_at(&self) -> Timestamp {
        self.created_at
    }
    pub fn updated_at(&self) -> Timestamp {
        self.updated_at
    }
}

fn valid_tags(tags: Vec<String>) -> AppResult<Vec<String>> {
    let mut seen = BTreeSet::new();
    let mut normalized = Vec::with_capacity(tags.len());
    for tag in tags {
        let tag = tag.trim();
        if tag.is_empty() {
            return Err(DomainError::new(
                "history.invalid-saved-query",
                "Las etiquetas de una consulta guardada no pueden estar vacías",
            )
            .with_detail("field", "tags"));
        }
        if tag.contains('\0') {
            return Err(DomainError::new(
                "history.invalid-saved-query",
                "Las etiquetas de una consulta guardada no son válidas",
            )
            .with_detail("field", "tags"));
        }
        if !seen.insert(tag.to_owned()) {
            return Err(DomainError::new(
                "history.invalid-saved-query",
                "Las etiquetas de una consulta guardada no pueden repetirse",
            )
            .with_detail("field", "tags")
            .with_detail("tag", tag));
        }
        normalized.push(tag.to_owned());
    }
    Ok(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id() -> SavedQueryId {
        SavedQueryId::new("q-1").expect("id")
    }

    #[test]
    fn f_11_2_saved_query_validates_name_sql_and_tags() {
        assert_eq!(
            SavedQuery::new(
                id(),
                "   ",
                None,
                None,
                "SELECT 1",
                Vec::new(),
                Timestamp::from_unix_millis(1),
                Timestamp::from_unix_millis(1),
            )
            .expect_err("nombre vacío")
            .code(),
            "history.invalid-saved-query"
        );
        assert_eq!(
            SavedQuery::new(
                id(),
                "Clientes",
                None,
                None,
                "  ",
                Vec::new(),
                Timestamp::from_unix_millis(1),
                Timestamp::from_unix_millis(1),
            )
            .expect_err("sql vacío")
            .code(),
            "history.invalid-saved-query"
        );
        assert_eq!(
            SavedQuery::new(
                id(),
                "Clientes",
                None,
                None,
                "SELECT 1",
                vec!["ventas".to_owned(), "ventas".to_owned()],
                Timestamp::from_unix_millis(1),
                Timestamp::from_unix_millis(1),
            )
            .expect_err("etiquetas duplicadas")
            .code(),
            "history.invalid-saved-query"
        );
    }

    #[test]
    fn f_11_2_saved_query_normalizes_optional_text_and_tags() {
        let query = SavedQuery::new(
            SavedQueryId::new(" q-1 ").expect("id"),
            "  Clientes activos ",
            Some("  ".to_owned()),
            Some(" conn-1 ".to_owned()),
            " SELECT * FROM customers ",
            vec![" ventas ".to_owned(), "crm".to_owned()],
            Timestamp::from_unix_millis(10),
            Timestamp::from_unix_millis(20),
        )
        .expect("consulta válida");

        assert_eq!(query.id(), "q-1");
        assert_eq!(query.name(), "Clientes activos");
        assert_eq!(query.folder(), None);
        assert_eq!(query.connection(), Some("conn-1"));
        assert_eq!(query.sql(), "SELECT * FROM customers");
        assert_eq!(query.tags(), ["ventas", "crm"]);
        assert_eq!(query.created_at().as_unix_millis(), 10);
        assert_eq!(query.updated_at().as_unix_millis(), 20);
    }

    #[test]
    fn f_11_2_saved_query_rejects_an_empty_id() {
        assert_eq!(
            SavedQueryId::new("  ").expect_err("id vacío").code(),
            "history.invalid-saved-query-id"
        );
    }
}
