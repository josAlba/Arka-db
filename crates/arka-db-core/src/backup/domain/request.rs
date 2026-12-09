// SPDX-License-Identifier: GPL-3.0-or-later

use crate::backup::domain::path::{
    validate_artifact_path, validate_destination, validate_object_name,
};
use crate::backup::domain::{DumpContent, DumpFormat, DumpScope};
use crate::connections::domain::ConnectionId;
use crate::shared::AppResult;

/// Petición de dump ya validada por el dominio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DumpRequest {
    connection: ConnectionId,
    scope: DumpScope,
    schema: Option<String>,
    tables: Vec<String>,
    content: DumpContent,
    format: DumpFormat,
    destination: String,
    overwrite: bool,
}

impl DumpRequest {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        connection: ConnectionId,
        scope: DumpScope,
        schema: Option<String>,
        tables: Vec<String>,
        content: DumpContent,
        format: DumpFormat,
        destination: impl Into<String>,
        overwrite: bool,
    ) -> AppResult<Self> {
        let destination = validate_artifact_path(&destination.into(), format, "destino")?;

        let schema = match (scope, schema) {
            (DumpScope::Database, None) => None,
            (DumpScope::Database, Some(_)) => {
                return Err(invalid_scope(
                    "El dump de base completa no acepta un esquema",
                ));
            }
            (DumpScope::Schema, None) => {
                return Err(invalid_scope(
                    "El dump por esquema necesita el nombre del esquema",
                ));
            }
            (DumpScope::Schema, Some(schema)) => Some(validate_object_name(&schema, "esquema")?),
            (DumpScope::Tables, Some(schema)) => Some(validate_object_name(&schema, "esquema")?),
            (DumpScope::Tables, None) => None,
        };

        if scope == DumpScope::Database && !tables.is_empty() {
            return Err(invalid_scope(
                "El dump de base completa no acepta una lista de tablas",
            ));
        }
        if scope == DumpScope::Schema && !tables.is_empty() {
            return Err(invalid_scope(
                "El dump por esquema no acepta una lista de tablas",
            ));
        }
        if scope == DumpScope::Tables && tables.is_empty() {
            return Err(invalid_scope(
                "El dump por tablas necesita al menos una tabla",
            ));
        }

        let tables = tables
            .iter()
            .map(|table| validate_object_name(table, "tabla"))
            .collect::<AppResult<Vec<_>>>()?;

        Ok(Self {
            connection,
            scope,
            schema,
            tables,
            content,
            format,
            destination,
            overwrite,
        })
    }

    pub fn connection(&self) -> &ConnectionId {
        &self.connection
    }

    pub fn scope(&self) -> DumpScope {
        self.scope
    }

    pub fn schema(&self) -> Option<&str> {
        self.schema.as_deref()
    }

    pub fn tables(&self) -> &[String] {
        &self.tables
    }

    pub fn content(&self) -> DumpContent {
        self.content
    }

    pub fn format(&self) -> DumpFormat {
        self.format
    }

    pub fn destination(&self) -> &str {
        &self.destination
    }

    pub fn overwrite(&self) -> bool {
        self.overwrite
    }
}

/// Petición de restauración ya validada por el dominio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreRequest {
    connection: ConnectionId,
    source: String,
    format: DumpFormat,
    destination: Option<String>,
    confirm_typed: Option<String>,
}

impl RestoreRequest {
    pub fn new(
        connection: ConnectionId,
        source: impl Into<String>,
        format: DumpFormat,
        destination: Option<String>,
        confirm_typed: Option<String>,
    ) -> AppResult<Self> {
        let source = validate_artifact_path(&source.into(), format, "origen")?;
        let destination = destination
            .map(|value| validate_destination(&value, "restauración"))
            .transpose()?;
        if let Some(typed) = confirm_typed.as_deref() {
            if typed.contains('\0') || typed.chars().any(char::is_control) {
                return Err(invalid_scope(
                    "La confirmación tipada contiene caracteres no válidos",
                ));
            }
        }

        Ok(Self {
            connection,
            source,
            format,
            destination,
            confirm_typed,
        })
    }

    pub fn connection(&self) -> &ConnectionId {
        &self.connection
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn format(&self) -> DumpFormat {
        self.format
    }

    pub fn destination(&self) -> Option<&str> {
        self.destination.as_deref()
    }

    pub fn confirm_typed(&self) -> Option<&str> {
        self.confirm_typed.as_deref()
    }
}

fn invalid_scope(message: &str) -> crate::shared::DomainError {
    crate::shared::DomainError::new("backup.invalid-scope", message)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id() -> ConnectionId {
        ConnectionId::new("conn-1").expect("id")
    }

    #[test]
    fn f_18_1_dump_validates_scope_names_and_destination() {
        let dump = DumpRequest::new(
            id(),
            DumpScope::Schema,
            Some("public".to_owned()),
            Vec::new(),
            DumpContent::Schema,
            DumpFormat::Sql,
            "/tmp/shop.sql",
            false,
        )
        .expect("petición válida");

        assert_eq!(dump.scope(), DumpScope::Schema);
        assert_eq!(dump.schema(), Some("public"));
        assert_eq!(dump.destination(), "/tmp/shop.sql");
        assert!(!dump.overwrite());
    }

    #[test]
    fn f_18_1_dump_rejects_incoherent_scope_and_extension() {
        let no_schema = DumpRequest::new(
            id(),
            DumpScope::Schema,
            None,
            Vec::new(),
            DumpContent::Data,
            DumpFormat::Sql,
            "/tmp/shop.sql",
            true,
        )
        .unwrap_err();
        assert_eq!(no_schema.code(), "backup.invalid-scope");

        let no_tables = DumpRequest::new(
            id(),
            DumpScope::Tables,
            None,
            Vec::new(),
            DumpContent::Data,
            DumpFormat::Sql,
            "/tmp/shop.sql",
            true,
        )
        .unwrap_err();
        assert_eq!(no_tables.code(), "backup.invalid-scope");

        let wrong_extension = DumpRequest::new(
            id(),
            DumpScope::Database,
            None,
            Vec::new(),
            DumpContent::SchemaAndData,
            DumpFormat::PostgresCustom,
            "/tmp/shop.sql",
            true,
        )
        .unwrap_err();
        assert_eq!(wrong_extension.code(), "backup.extension-mismatch");
    }

    #[test]
    fn f_18_2_restore_validates_source_and_keeps_the_typed_confirmation() {
        let restore = RestoreRequest::new(
            id(),
            "/tmp/shop.sql",
            DumpFormat::Sql,
            Some("shop_restore".to_owned()),
            Some("shop".to_owned()),
        )
        .expect("petición válida");

        assert_eq!(restore.source(), "/tmp/shop.sql");
        assert_eq!(restore.destination(), Some("shop_restore"));
        assert_eq!(restore.confirm_typed(), Some("shop"));
    }

    #[test]
    fn f_18_2_restore_rejects_a_source_with_the_wrong_extension() {
        let error =
            RestoreRequest::new(id(), "/tmp/shop.sqlite", DumpFormat::Sql, None, None).unwrap_err();

        assert_eq!(error.code(), "backup.extension-mismatch");
    }
}
