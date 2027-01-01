// SPDX-License-Identifier: GPL-3.0-or-later

//! Modelo normalizado del catálogo. Inmutable una vez construido.

use std::collections::HashSet;

use crate::connections::{ConnectionId, EngineKind};
use crate::shared::{AppResult, DomainError, Timestamp};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TableKind {
    Table,
    View,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CatalogState {
    Fresh,
    Stale,
    Refreshing,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    name: String,
    ordinal: u32,
    data_type: String,
    nullable: bool,
    is_primary_key: bool,
    default_value: Option<String>,
    attributes: Option<String>,
}

impl Column {
    pub fn new(
        name: impl Into<String>,
        ordinal: u32,
        data_type: impl Into<String>,
        nullable: bool,
        is_primary_key: bool,
        default_value: Option<String>,
    ) -> AppResult<Self> {
        let name = name.into();
        let data_type = data_type.into();

        validate_name("catalog.invalid-column", &name, "columna")?;
        if ordinal == 0 {
            return Err(DomainError::new(
                "catalog.invalid-column",
                "El ordinal de una columna empieza en 1",
            ));
        }
        if data_type.trim().is_empty() {
            return Err(DomainError::new(
                "catalog.invalid-column",
                "El tipo de una columna no puede estar vacío",
            ));
        }

        Ok(Self {
            name,
            ordinal,
            data_type,
            nullable,
            is_primary_key,
            default_value,
            attributes: None,
        })
    }

    /// Atributos propios del motor que van en la definición (`AUTO_INCREMENT`, `ON UPDATE …`,
    /// `GENERATED ALWAYS AS (…)`), ya en su sintaxis SQL.
    pub fn with_attributes(mut self, attributes: Option<String>) -> Self {
        self.attributes = attributes.filter(|value| !value.trim().is_empty());
        self
    }

    pub fn attributes(&self) -> Option<&str> {
        self.attributes.as_deref()
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn ordinal(&self) -> u32 {
        self.ordinal
    }

    pub fn data_type(&self) -> &str {
        &self.data_type
    }

    pub fn nullable(&self) -> bool {
        self.nullable
    }

    pub fn is_primary_key(&self) -> bool {
        self.is_primary_key
    }

    pub fn default_value(&self) -> Option<&str> {
        self.default_value.as_deref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignKey {
    name: Option<String>,
    columns: Vec<String>,
    referenced_schema: Option<String>,
    referenced_table: String,
    referenced_columns: Vec<String>,
    on_delete: Option<String>,
    on_update: Option<String>,
}

impl ForeignKey {
    pub fn new(
        name: Option<String>,
        columns: Vec<String>,
        referenced_table: impl Into<String>,
        referenced_columns: Vec<String>,
        on_delete: Option<String>,
        on_update: Option<String>,
    ) -> AppResult<Self> {
        let referenced_table = referenced_table.into();

        if columns.is_empty() {
            return Err(DomainError::new(
                "catalog.invalid-foreign-key",
                "Una clave foránea necesita al menos una columna",
            ));
        }
        validate_name(
            "catalog.invalid-foreign-key",
            &referenced_table,
            "tabla referenciada",
        )?;

        // SQLite devuelve columnas referenciadas vacías cuando apunta a la PK implícita.
        if !referenced_columns.is_empty() && referenced_columns.len() != columns.len() {
            return Err(DomainError::new(
                "catalog.invalid-foreign-key",
                "Las columnas de la clave foránea no están alineadas",
            ));
        }

        Ok(Self {
            name,
            columns,
            referenced_schema: None,
            referenced_table,
            referenced_columns,
            on_delete,
            on_update,
        })
    }

    /// Esquema de la tabla referenciada, solo si no es el de la propia tabla.
    pub fn with_referenced_schema(mut self, schema: Option<String>) -> Self {
        self.referenced_schema = schema.filter(|value| !value.trim().is_empty());
        self
    }

    pub fn referenced_schema(&self) -> Option<&str> {
        self.referenced_schema.as_deref()
    }

    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    pub fn columns(&self) -> &[String] {
        &self.columns
    }

    pub fn referenced_table(&self) -> &str {
        &self.referenced_table
    }

    pub fn referenced_columns(&self) -> &[String] {
        &self.referenced_columns
    }

    pub fn on_delete(&self) -> Option<&str> {
        self.on_delete.as_deref()
    }

    pub fn on_update(&self) -> Option<&str> {
        self.on_update.as_deref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    name: String,
    kind: TableKind,
    columns: Vec<Column>,
    primary_key: Vec<String>,
    foreign_keys: Vec<ForeignKey>,
    size_bytes: Option<u64>,
}

impl Table {
    pub fn new(
        name: impl Into<String>,
        kind: TableKind,
        columns: Vec<Column>,
        primary_key: Vec<String>,
        foreign_keys: Vec<ForeignKey>,
    ) -> AppResult<Self> {
        let name = name.into();
        validate_name("catalog.invalid-table", &name, "tabla")?;

        if columns.is_empty() {
            return Err(DomainError::new(
                "catalog.invalid-table",
                "Una tabla necesita al menos una columna",
            ));
        }

        let column_names: HashSet<&str> = columns.iter().map(Column::name).collect();
        if column_names.len() != columns.len() {
            return Err(DomainError::new(
                "catalog.invalid-table",
                "Una tabla no puede tener columnas duplicadas",
            ));
        }

        for pk in &primary_key {
            if !column_names.contains(pk.as_str()) {
                return Err(DomainError::new(
                    "catalog.invalid-table",
                    "La clave primaria referencia una columna inexistente",
                )
                .with_detail("table", name.clone())
                .with_detail("column", pk.clone()));
            }
        }

        for foreign_key in &foreign_keys {
            for column in foreign_key.columns() {
                if !column_names.contains(column.as_str()) {
                    return Err(DomainError::new(
                        "catalog.invalid-table",
                        "Una clave foránea referencia una columna inexistente",
                    )
                    .with_detail("table", name.clone())
                    .with_detail("column", column.clone()));
                }
            }
        }

        Ok(Self {
            name,
            kind,
            columns,
            primary_key,
            foreign_keys,
            size_bytes: None,
        })
    }

    pub fn with_size_bytes(mut self, size_bytes: Option<u64>) -> Self {
        self.size_bytes = size_bytes;
        self
    }

    pub fn size_bytes(&self) -> Option<u64> {
        self.size_bytes
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn kind(&self) -> TableKind {
        self.kind
    }

    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    pub fn primary_key(&self) -> &[String] {
        &self.primary_key
    }

    pub fn foreign_keys(&self) -> &[ForeignKey] {
        &self.foreign_keys
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schema {
    name: String,
    tables: Vec<Table>,
}

impl Schema {
    pub fn new(name: impl Into<String>, tables: Vec<Table>) -> AppResult<Self> {
        let name = name.into();
        validate_name("catalog.invalid-schema", &name, "esquema")?;

        let mut seen = HashSet::new();
        for table in &tables {
            if !seen.insert(table.name()) {
                return Err(DomainError::new(
                    "catalog.invalid-schema",
                    "Un esquema no puede tener tablas duplicadas",
                )
                .with_detail("schema", name.clone())
                .with_detail("table", table.name().to_owned()));
            }
        }

        Ok(Self { name, tables })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn tables(&self) -> &[Table] {
        &self.tables
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Database {
    name: String,
    schemas: Vec<Schema>,
}

impl Database {
    pub fn new(name: impl Into<String>, schemas: Vec<Schema>) -> AppResult<Self> {
        let name = name.into();
        validate_name("catalog.invalid-database", &name, "base de datos")?;

        let mut seen = HashSet::new();
        for schema in &schemas {
            if !seen.insert(schema.name()) {
                return Err(DomainError::new(
                    "catalog.invalid-database",
                    "Una base de datos no puede tener esquemas duplicados",
                )
                .with_detail("database", name.clone())
                .with_detail("schema", schema.name().to_owned()));
            }
        }

        Ok(Self { name, schemas })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn schemas(&self) -> &[Schema] {
        &self.schemas
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogSnapshot {
    connection: ConnectionId,
    engine: EngineKind,
    server_version: String,
    databases: Vec<Database>,
    refreshed_at: Timestamp,
    state: CatalogState,
}

impl CatalogSnapshot {
    pub fn new(
        connection: ConnectionId,
        engine: EngineKind,
        server_version: impl Into<String>,
        databases: Vec<Database>,
        refreshed_at: Timestamp,
        state: CatalogState,
    ) -> AppResult<Self> {
        let server_version = server_version.into();

        if server_version.trim().is_empty() {
            return Err(DomainError::new(
                "catalog.invalid-snapshot",
                "La versión del servidor no puede estar vacía",
            ));
        }

        let mut seen = HashSet::new();
        for database in &databases {
            if !seen.insert(database.name()) {
                return Err(DomainError::new(
                    "catalog.invalid-snapshot",
                    "El catálogo no puede tener bases de datos duplicadas",
                )
                .with_detail("database", database.name().to_owned()));
            }
        }

        Ok(Self {
            connection,
            engine,
            server_version,
            databases,
            refreshed_at,
            state,
        })
    }

    pub fn connection(&self) -> &ConnectionId {
        &self.connection
    }

    pub fn engine(&self) -> EngineKind {
        self.engine
    }

    pub fn server_version(&self) -> &str {
        &self.server_version
    }

    pub fn databases(&self) -> &[Database] {
        &self.databases
    }

    pub fn refreshed_at(&self) -> Timestamp {
        self.refreshed_at
    }

    pub fn state(&self) -> CatalogState {
        self.state
    }
}

fn validate_name(code: &'static str, value: &str, subject: &'static str) -> AppResult<()> {
    if value.trim().is_empty() {
        return Err(DomainError::new(
            code,
            format!("El nombre de la {subject} no puede estar vacío"),
        ));
    }
    if value.contains('\0') {
        return Err(DomainError::new(
            code,
            format!("El nombre de la {subject} contiene un carácter no válido"),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(name: &str, ordinal: u32) -> Column {
        Column::new(name, ordinal, "TEXT", true, ordinal == 1, None).expect("columna")
    }

    #[test]
    fn f_02_1_table_rejects_duplicate_columns_and_unknown_primary_key() {
        let duplicate = Table::new(
            "customers",
            TableKind::Table,
            vec![column("id", 1), column("id", 2)],
            vec![],
            vec![],
        );
        assert_eq!(duplicate.unwrap_err().code(), "catalog.invalid-table");

        let unknown_pk = Table::new(
            "customers",
            TableKind::Table,
            vec![column("id", 1)],
            vec!["missing".to_owned()],
            vec![],
        );
        assert_eq!(unknown_pk.unwrap_err().code(), "catalog.invalid-table");
    }

    #[test]
    fn f_02_1_table_size_is_optional() {
        let table = Table::new("t", TableKind::Table, vec![column("id", 1)], vec![], vec![])
            .expect("tabla");
        assert_eq!(table.size_bytes(), None);
        assert_eq!(table.with_size_bytes(Some(16)).size_bytes(), Some(16));
    }

    #[test]
    fn f_02_1_foreign_key_keeps_columns_aligned() {
        let error = ForeignKey::new(
            None,
            vec!["customer_id".to_owned(), "tenant_id".to_owned()],
            "customers",
            vec!["id".to_owned()],
            Some("CASCADE".to_owned()),
            None,
        )
        .unwrap_err();

        assert_eq!(error.code(), "catalog.invalid-foreign-key");

        // SQLite puede omitir las columnas referenciadas cuando apunta a la PK implícita.
        let implicit = ForeignKey::new(
            None,
            vec!["customer_id".to_owned()],
            "customers",
            vec![],
            None,
            None,
        )
        .expect("FK implícita válida");
        assert!(implicit.referenced_columns().is_empty());
    }

    #[test]
    fn f_02_1_catalog_rejects_duplicate_databases() {
        let table = Table::new(
            "customers",
            TableKind::Table,
            vec![column("id", 1)],
            vec!["id".to_owned()],
            vec![],
        )
        .expect("tabla");
        let schema = Schema::new("main", vec![table]).expect("esquema");
        let database = Database::new("main", vec![schema.clone()]).expect("base");

        let error = CatalogSnapshot::new(
            ConnectionId::new("conn-1").expect("id"),
            EngineKind::Sqlite,
            "3.45.0",
            vec![database.clone(), database],
            Timestamp::from_unix_millis(1),
            CatalogState::Fresh,
        )
        .unwrap_err();

        assert_eq!(error.code(), "catalog.invalid-snapshot");
    }
}
