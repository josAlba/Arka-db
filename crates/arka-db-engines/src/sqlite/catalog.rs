// SPDX-License-Identifier: GPL-3.0-or-later

//! Adaptador SQLite: introspección con `sqlite_schema` + `PRAGMA`.

use std::collections::BTreeMap;
use std::sync::Arc;

use arka_db_core::catalog::application::CatalogReader;
use arka_db_core::catalog::{
    CatalogSnapshot, CatalogState, Column, Database, ForeignKey, Schema, Table, TableKind,
};
use arka_db_core::connections::ConnectionSecrets;
use arka_db_core::connections::{ConnectionId, ConnectionProfile, EngineKind};
use arka_db_core::shared::{AppResult, Clock, Ctx, DomainError};

use crate::catalog_router::ensure_catalog_active;
use rusqlite::{Connection, OpenFlags};

pub struct SqliteCatalogReader {
    clock: Arc<dyn Clock>,
}

impl SqliteCatalogReader {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self { clock }
    }
}

#[async_trait::async_trait]
impl CatalogReader for SqliteCatalogReader {
    async fn snapshot(
        &self,
        profile: &ConnectionProfile,
        _secrets: &ConnectionSecrets,
        ctx: &Ctx,
    ) -> AppResult<CatalogSnapshot> {
        ensure_catalog_active(ctx)?;
        let path = profile
            .location()
            .sqlite_path()
            .ok_or_else(|| {
                DomainError::new(
                    "sqlite.invalid-location",
                    "La conexión no apunta a un archivo SQLite",
                )
            })?
            .as_str()
            .to_owned();

        let connection_id = profile.id().clone();
        let clock = Arc::clone(&self.clock);
        let ctx = ctx.clone();

        tokio::task::spawn_blocking(move || {
            read_snapshot(&connection_id, &path, clock.as_ref(), &ctx)
        })
        .await
        .map_err(|error| {
            DomainError::new(
                "sqlite.join-failed",
                "La lectura del catálogo se interrumpió",
            )
            .with_detail("cause", error.to_string())
        })?
    }
}

fn read_snapshot(
    connection_id: &ConnectionId,
    path: &str,
    clock: &dyn Clock,
    ctx: &Ctx,
) -> AppResult<CatalogSnapshot> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| {
        sqlite_error(
            "sqlite.open_failed",
            "No se pudo abrir el archivo SQLite en solo lectura",
            error,
        )
    })?;

    let server_version: String = connection
        .query_row("SELECT sqlite_version()", [], |row| row.get(0))
        .map_err(|error| {
            sqlite_error(
                "sqlite.introspection_failed",
                "No se pudo leer la versión de SQLite",
                error,
            )
        })?;

    let mut databases = Vec::new();
    for database in list_databases(&connection)? {
        let schema = read_schema(&connection, &database, ctx)?;
        databases.push(Database::new(database, vec![schema])?);
    }

    CatalogSnapshot::new(
        connection_id.clone(),
        EngineKind::Sqlite,
        server_version,
        databases,
        clock.now(),
        CatalogState::Fresh,
    )
}

fn list_databases(connection: &Connection) -> AppResult<Vec<String>> {
    let mut statement = connection
        .prepare("PRAGMA database_list")
        .map_err(|error| {
            sqlite_error(
                "sqlite.introspection_failed",
                "No se pudieron listar las bases SQLite",
                error,
            )
        })?;

    let rows = statement
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|error| {
            sqlite_error(
                "sqlite.introspection_failed",
                "No se pudieron listar las bases SQLite",
                error,
            )
        })?;

    let mut databases = Vec::new();
    for row in rows {
        databases.push(row.map_err(|error| {
            sqlite_error(
                "sqlite.introspection_failed",
                "No se pudieron listar las bases SQLite",
                error,
            )
        })?);
    }
    Ok(databases)
}

fn read_schema(connection: &Connection, database: &str, ctx: &Ctx) -> AppResult<Schema> {
    let sql = format!(
        "SELECT name, type FROM {}.sqlite_schema \
         WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' \
         ORDER BY name",
        quote_identifier(database)
    );

    let mut statement = connection.prepare(&sql).map_err(|error| {
        sqlite_error(
            "sqlite.introspection_failed",
            "No se pudieron listar las tablas SQLite",
            error,
        )
    })?;

    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|error| {
            sqlite_error(
                "sqlite.introspection_failed",
                "No se pudieron listar las tablas SQLite",
                error,
            )
        })?;

    let mut tables = Vec::new();
    for row in rows {
        ensure_catalog_active(ctx)?;
        let (name, object_type) = row.map_err(|error| {
            sqlite_error(
                "sqlite.introspection_failed",
                "No se pudieron listar las tablas SQLite",
                error,
            )
        })?;
        let kind = if object_type == "view" {
            TableKind::View
        } else {
            TableKind::Table
        };
        tables.push(read_table(connection, database, &name, kind)?);
    }

    Schema::new(database, tables)
}

#[derive(Debug)]
struct RawColumn {
    name: String,
    data_type: String,
    not_null: bool,
    default_value: Option<String>,
    primary_key_order: i64,
}

#[derive(Debug)]
struct RawForeignKey {
    id: i64,
    sequence: i64,
    table: String,
    from: String,
    to: Option<String>,
    on_update: String,
    on_delete: String,
}

fn read_table(
    connection: &Connection,
    database: &str,
    table: &str,
    kind: TableKind,
) -> AppResult<Table> {
    let raw_columns = read_columns(connection, database, table)?;

    let mut primary_key: Vec<(i64, String)> = raw_columns
        .iter()
        .filter(|column| column.primary_key_order > 0)
        .map(|column| (column.primary_key_order, column.name.clone()))
        .collect();
    primary_key.sort_by_key(|(order, _)| *order);
    let primary_key: Vec<String> = primary_key.into_iter().map(|(_, name)| name).collect();

    let mut columns = Vec::with_capacity(raw_columns.len());
    for (index, column) in raw_columns.into_iter().enumerate() {
        let ordinal = u32::try_from(index + 1).map_err(|_| {
            DomainError::new("sqlite.introspection_failed", "Demasiadas columnas")
                .with_detail("table", table.to_owned())
        })?;
        let data_type = if column.data_type.trim().is_empty() {
            "UNKNOWN".to_owned()
        } else {
            column.data_type
        };

        columns.push(Column::new(
            column.name,
            ordinal,
            data_type,
            !column.not_null,
            column.primary_key_order > 0,
            column.default_value,
        )?);
    }

    let foreign_keys = read_foreign_keys(connection, database, table)?;

    Table::new(table, kind, columns, primary_key, foreign_keys)
}

fn read_columns(connection: &Connection, database: &str, table: &str) -> AppResult<Vec<RawColumn>> {
    let sql = format!(
        "PRAGMA {}.table_info({})",
        quote_identifier(database),
        quote_identifier(table)
    );

    let mut statement = connection.prepare(&sql).map_err(|error| {
        sqlite_error(
            "sqlite.introspection_failed",
            "No se pudieron leer las columnas SQLite",
            error,
        )
    })?;

    let rows = statement
        .query_map([], |row| {
            Ok(RawColumn {
                name: row.get(1)?,
                data_type: row.get(2)?,
                not_null: row.get::<_, i64>(3)? != 0,
                default_value: row.get(4)?,
                primary_key_order: row.get(5)?,
            })
        })
        .map_err(|error| {
            sqlite_error(
                "sqlite.introspection_failed",
                "No se pudieron leer las columnas SQLite",
                error,
            )
        })?;

    let mut columns = Vec::new();
    for row in rows {
        columns.push(row.map_err(|error| {
            sqlite_error(
                "sqlite.introspection_failed",
                "No se pudieron leer las columnas SQLite",
                error,
            )
        })?);
    }
    Ok(columns)
}

fn read_foreign_keys(
    connection: &Connection,
    database: &str,
    table: &str,
) -> AppResult<Vec<ForeignKey>> {
    let sql = format!(
        "PRAGMA {}.foreign_key_list({})",
        quote_identifier(database),
        quote_identifier(table)
    );

    let mut statement = connection.prepare(&sql).map_err(|error| {
        sqlite_error(
            "sqlite.introspection_failed",
            "No se pudieron leer las claves foráneas SQLite",
            error,
        )
    })?;

    let rows = statement
        .query_map([], |row| {
            Ok(RawForeignKey {
                id: row.get(0)?,
                sequence: row.get(1)?,
                table: row.get(2)?,
                from: row.get(3)?,
                to: row.get(4)?,
                on_update: row.get(5)?,
                on_delete: row.get(6)?,
            })
        })
        .map_err(|error| {
            sqlite_error(
                "sqlite.introspection_failed",
                "No se pudieron leer las claves foráneas SQLite",
                error,
            )
        })?;

    let mut grouped: BTreeMap<i64, Vec<RawForeignKey>> = BTreeMap::new();
    for row in rows {
        let foreign_key = row.map_err(|error| {
            sqlite_error(
                "sqlite.introspection_failed",
                "No se pudieron leer las claves foráneas SQLite",
                error,
            )
        })?;
        grouped.entry(foreign_key.id).or_default().push(foreign_key);
    }

    let mut foreign_keys = Vec::with_capacity(grouped.len());
    for (_, mut group) in grouped {
        group.sort_by_key(|part| part.sequence);
        let first = group.first().ok_or_else(|| {
            DomainError::new(
                "sqlite.introspection_failed",
                "Una clave foránea SQLite quedó vacía",
            )
        })?;

        let columns = group.iter().map(|part| part.from.clone()).collect();
        let referenced_columns = group
            .iter()
            .filter_map(|part| part.to.clone())
            .filter(|column| !column.is_empty())
            .collect();

        foreign_keys.push(ForeignKey::new(
            None,
            columns,
            first.table.clone(),
            referenced_columns,
            Some(first.on_delete.clone()),
            Some(first.on_update.clone()),
        )?);
    }

    Ok(foreign_keys)
}

fn quote_identifier(identifier: &str) -> String {
    format!("\"{}\"", identifier.replace('"', "\"\""))
}

fn sqlite_error(code: &'static str, message: &'static str, error: rusqlite::Error) -> DomainError {
    DomainError::new(code, message).with_detail("cause", error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use arka_db_core::connections::{ConnectionName, Environment, SqlitePath};
    use arka_db_core::shared::{Clock, Timestamp};
    use std::path::Path;

    struct FixedClock;

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_unix_millis(42)
        }
    }

    fn profile(path: &Path) -> ConnectionProfile {
        ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("name"),
            SqlitePath::new(path.display().to_string()).expect("path"),
            Environment::Dev,
        )
        .expect("perfil")
    }

    #[tokio::test]
    async fn f_02_1_reads_tables_columns_primary_keys_foreign_keys_and_views() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("shop.db");

        {
            let connection = Connection::open(&path).expect("open");
            connection
                .execute_batch(
                    "PRAGMA foreign_keys = ON;
                     CREATE TABLE customers (
                         id INTEGER PRIMARY KEY,
                         name TEXT NOT NULL
                     );
                     CREATE TABLE orders (
                         id INTEGER PRIMARY KEY,
                         customer_id INTEGER NOT NULL,
                         total REAL NOT NULL DEFAULT 0,
                         FOREIGN KEY (customer_id) REFERENCES customers(id) ON DELETE CASCADE
                     );
                     CREATE VIEW order_totals AS
                         SELECT customer_id, SUM(total) AS total FROM orders GROUP BY customer_id;",
                )
                .expect("schema");
        }

        let reader = SqliteCatalogReader::new(Arc::new(FixedClock));
        let snapshot = reader
            .snapshot(&profile(&path), &ConnectionSecrets::default(), &Ctx::new())
            .await
            .expect("snapshot");

        assert_eq!(snapshot.engine(), EngineKind::Sqlite);
        assert!(!snapshot.server_version().is_empty());
        assert_eq!(snapshot.refreshed_at(), Timestamp::from_unix_millis(42));
        assert_eq!(snapshot.databases().len(), 1);

        let database = &snapshot.databases()[0];
        assert_eq!(database.name(), "main");
        let schema = &database.schemas()[0];
        assert_eq!(schema.name(), "main");

        let customers = schema
            .tables()
            .iter()
            .find(|table| table.name() == "customers")
            .expect("customers");
        assert_eq!(customers.kind(), TableKind::Table);
        assert_eq!(customers.primary_key(), ["id"]);
        assert_eq!(customers.columns()[0].data_type(), "INTEGER");
        assert!(!customers.columns()[1].nullable());

        let orders = schema
            .tables()
            .iter()
            .find(|table| table.name() == "orders")
            .expect("orders");
        assert_eq!(orders.foreign_keys().len(), 1);
        let foreign_key = &orders.foreign_keys()[0];
        assert_eq!(foreign_key.columns(), ["customer_id"]);
        assert_eq!(foreign_key.referenced_table(), "customers");
        assert_eq!(foreign_key.referenced_columns(), ["id"]);
        assert_eq!(foreign_key.on_delete(), Some("CASCADE"));

        let view = schema
            .tables()
            .iter()
            .find(|table| table.name() == "order_totals")
            .expect("view");
        assert_eq!(view.kind(), TableKind::View);
    }

    #[tokio::test]
    async fn f_02_1_missing_file_fails_with_a_stable_code() {
        let reader = SqliteCatalogReader::new(Arc::new(FixedClock));
        let missing = std::env::temp_dir().join("arka-db-missing-catalog-file.sqlite");

        let error = reader
            .snapshot(
                &profile(&missing),
                &ConnectionSecrets::default(),
                &Ctx::new(),
            )
            .await
            .expect_err("archivo inexistente");

        assert_eq!(error.code(), "sqlite.open_failed");
    }

    #[tokio::test]
    async fn f_02_1_issue_64_cancelled_snapshot_stops_with_a_stable_code() {
        let reader = SqliteCatalogReader::new(Arc::new(FixedClock));
        let missing = std::env::temp_dir().join("arka-db-cancelled-catalog-file.sqlite");
        let ctx = Ctx::new();
        ctx.cancel();

        let error = reader
            .snapshot(&profile(&missing), &ConnectionSecrets::default(), &ctx)
            .await
            .expect_err("cancelado");

        assert_eq!(error.code(), "catalog.cancelled");
    }
}
