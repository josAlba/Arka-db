// SPDX-License-Identifier: GPL-3.0-or-later

//! PostgreSQL catalog adapter. Queries are fixed and all user data is obtained as parameters.

use std::{collections::BTreeMap, sync::Arc};

use arka_db_core::catalog::application::CatalogReader;
use arka_db_core::catalog::{
    CatalogSnapshot, CatalogState, Column, Database, ForeignKey, Schema, Table, TableKind,
};
use arka_db_core::connections::{ConnectionProfile, EngineKind};
use arka_db_core::connections::{ConnectionSecrets, TlsMode};
use arka_db_core::shared::{AppResult, Clock, Ctx, DomainError};
use postgres_native_tls::MakeTlsConnector;

use crate::catalog_router::ensure_catalog_active as ensure_active;
use tokio_postgres::{config::SslMode, Client};

pub struct PostgresCatalogReader {
    clock: Arc<dyn Clock>,
}

impl PostgresCatalogReader {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self { clock }
    }
}

#[async_trait::async_trait]
impl CatalogReader for PostgresCatalogReader {
    async fn snapshot(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        ctx: &Ctx,
    ) -> AppResult<CatalogSnapshot> {
        ensure_active(ctx)?;
        let client = connect(profile, secrets).await?;
        read_snapshot(&client, profile, self.clock.as_ref(), ctx).await
    }
}

/// Configuración de conexión compartida por catálogo y ejecución.
pub(crate) fn config(
    profile: &ConnectionProfile,
    secrets: &ConnectionSecrets,
) -> AppResult<tokio_postgres::Config> {
    let target = profile.location().server_target().ok_or_else(|| {
        DomainError::new(
            "pg.invalid-location",
            "La conexión PostgreSQL no tiene destino",
        )
    })?;
    let mut config = tokio_postgres::Config::new();
    config.host(target.host()).port(target.port());
    if let Some(user) = target.username() {
        config.user(user);
    }
    config.dbname(target.database().unwrap_or("postgres"));
    if let Some(password) = secrets.password.as_deref() {
        config.password(password);
    }
    config
        .connect_timeout(std::time::Duration::from_secs(10))
        .ssl_mode(match profile.tls() {
            TlsMode::Disable => SslMode::Disable,
            TlsMode::Prefer => SslMode::Prefer,
            TlsMode::Require | TlsMode::VerifyFull => SslMode::Require,
        });
    Ok(config)
}

/// Conector TLS con la verificación que pide el perfil.
pub(crate) fn tls_connector(profile: &ConnectionProfile) -> AppResult<MakeTlsConnector> {
    let verify = profile.tls() == TlsMode::VerifyFull;
    let connector = native_tls::TlsConnector::builder()
        .danger_accept_invalid_certs(!verify)
        .danger_accept_invalid_hostnames(!verify)
        .build()
        .map_err(|error| {
            DomainError::new("pg.tls_failed", "No se pudo preparar TLS")
                .with_detail("cause", error.to_string())
        })?;
    Ok(MakeTlsConnector::new(connector))
}

/// Abre un cliente y deja el hilo de conexión corriendo en segundo plano.
///
/// Si el perfil está bloqueado, la sesión nace en solo lectura también en el motor: la
/// comprobación semántica del núcleo es un error temprano, no la única garantía (F-07.8).
pub(crate) async fn connect(
    profile: &ConnectionProfile,
    secrets: &ConnectionSecrets,
) -> AppResult<Client> {
    let config = config(profile, secrets)?;
    let connector = tls_connector(profile)?;
    let (client, connection) = config.connect(connector).await.map_err(pg_error)?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    if profile.read_only().is_locked() {
        client
            .batch_execute("SET default_transaction_read_only = on")
            .await
            .map_err(pg_error)?;
    }
    Ok(client)
}

/// `(esquema, tabla, tipo, tamaño)`.
type TableRow = (String, String, String, Option<i64>);

/// `(esquema, tabla, columna, ordinal, tipo, admite nulos, posición en la PK, valor por
/// defecto)`.
type PgColumnRow = (
    String,
    String,
    String,
    i32,
    String,
    String,
    Option<i32>,
    Option<String>,
);

/// Una columna de una clave foránea, ya ordenadas por su posición en la clave.
struct PgKeyRow {
    schema: String,
    table: String,
    constraint: String,
    column: String,
    referenced_schema: String,
    referenced_table: String,
    referenced_column: String,
    /// Las reglas pueden faltar (#47).
    on_delete: Option<String>,
    on_update: Option<String>,
}

/// Introspección con un número constante de consultas (#64): versión, tablas, columnas y
/// claves foráneas de todos los esquemas de usuario, en vez de dos consultas por tabla.
async fn read_snapshot(
    client: &Client,
    profile: &ConnectionProfile,
    clock: &dyn Clock,
    ctx: &Ctx,
) -> AppResult<CatalogSnapshot> {
    ensure_active(ctx)?;
    let version = client
        .query_one("SELECT current_setting('server_version')", &[])
        .await
        .map_err(pg_error)?
        .get::<_, String>(0);
    ensure_active(ctx)?;
    let tables: Vec<TableRow> = client
        .query(
            "SELECT table_schema, table_name, table_type,
                    pg_total_relation_size(to_regclass(format('%I.%I', table_schema, table_name)))
             FROM information_schema.tables
             WHERE table_schema NOT IN ('pg_catalog', 'information_schema')
             ORDER BY table_schema, table_name",
            &[],
        )
        .await
        .map_err(pg_error)?
        .into_iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
        .collect();
    ensure_active(ctx)?;
    let columns: Vec<PgColumnRow> = client
        .query(
            // `format_type` conserva longitud, precisión, arrays y nombres citados, que
            // `information_schema.data_type` pierde.
            "SELECT c.table_schema, c.table_name, c.column_name, c.ordinal_position::int4,
                    format_type(a.atttypid, a.atttypmod), c.is_nullable,
                    array_position(pk.indkey::int2[], a.attnum), c.column_default
             FROM information_schema.columns c
             JOIN pg_catalog.pg_namespace n ON n.nspname = c.table_schema
             JOIN pg_catalog.pg_class r
               ON r.relnamespace = n.oid AND r.relname = c.table_name
             JOIN pg_catalog.pg_attribute a
               ON a.attrelid = r.oid AND a.attnum = c.ordinal_position
             LEFT JOIN pg_catalog.pg_index pk ON pk.indrelid = r.oid AND pk.indisprimary
             WHERE c.table_schema NOT IN ('pg_catalog', 'information_schema')
             ORDER BY c.table_schema, c.table_name, c.ordinal_position",
            &[],
        )
        .await
        .map_err(pg_error)?
        .into_iter()
        .map(|row| {
            (
                row.get(0),
                row.get(1),
                row.get(2),
                row.get(3),
                row.get(4),
                row.get(5),
                row.get(6),
                row.get(7),
            )
        })
        .collect();
    ensure_active(ctx)?;
    // `pg_constraint` identifica la clave por tabla: dos tablas pueden repetir el nombre de la
    // restricción. `conkey` y `confkey` van emparejados y en orden.
    let keys: Vec<PgKeyRow> = client
        .query(
            "SELECT n.nspname, r.relname, con.conname, a.attname,
                    fn.nspname, fr.relname, fa.attname,
                    CASE con.confdeltype WHEN 'a' THEN 'NO ACTION' WHEN 'r' THEN 'RESTRICT'
                         WHEN 'c' THEN 'CASCADE' WHEN 'n' THEN 'SET NULL'
                         WHEN 'd' THEN 'SET DEFAULT' END,
                    CASE con.confupdtype WHEN 'a' THEN 'NO ACTION' WHEN 'r' THEN 'RESTRICT'
                         WHEN 'c' THEN 'CASCADE' WHEN 'n' THEN 'SET NULL'
                         WHEN 'd' THEN 'SET DEFAULT' END
             FROM pg_catalog.pg_constraint con
             JOIN pg_catalog.pg_class r ON r.oid = con.conrelid
             JOIN pg_catalog.pg_namespace n ON n.oid = r.relnamespace
             JOIN pg_catalog.pg_class fr ON fr.oid = con.confrelid
             JOIN pg_catalog.pg_namespace fn ON fn.oid = fr.relnamespace
             CROSS JOIN LATERAL unnest(con.conkey, con.confkey)
                  WITH ORDINALITY AS k (attnum, refnum, position)
             JOIN pg_catalog.pg_attribute a ON a.attrelid = r.oid AND a.attnum = k.attnum
             JOIN pg_catalog.pg_attribute fa ON fa.attrelid = fr.oid AND fa.attnum = k.refnum
             WHERE con.contype = 'f'
               AND n.nspname NOT IN ('pg_catalog', 'information_schema')
             ORDER BY n.nspname, r.relname, con.conname, k.position",
            &[],
        )
        .await
        .map_err(pg_error)?
        .iter()
        .map(|row| {
            Ok(PgKeyRow {
                schema: row.try_get(0)?,
                table: row.try_get(1)?,
                constraint: row.try_get(2)?,
                column: row.try_get(3)?,
                referenced_schema: row.try_get(4)?,
                referenced_table: row.try_get(5)?,
                referenced_column: row.try_get(6)?,
                on_delete: row.try_get(7)?,
                on_update: row.try_get(8)?,
            })
        })
        .collect::<Result<Vec<_>, tokio_postgres::Error>>()
        .map_err(pg_error)?;

    let schema_models = assemble_schemas(tables, columns, keys, ctx)?;
    let database_name = profile
        .location()
        .server_target()
        .and_then(|target| target.database())
        .unwrap_or("postgres")
        .to_owned();
    CatalogSnapshot::new(
        profile.id().clone(),
        EngineKind::Postgres,
        version,
        vec![Database::new(database_name, schema_models)?],
        clock.now(),
        CatalogState::Fresh,
    )
}

/// Agrupa las filas por lotes en esquemas y tablas, comprobando la cancelación entre tablas.
fn assemble_schemas(
    tables: Vec<TableRow>,
    columns: Vec<PgColumnRow>,
    keys: Vec<PgKeyRow>,
    ctx: &Ctx,
) -> AppResult<Vec<Schema>> {
    let mut columns_by_table: BTreeMap<(String, String), Vec<Column>> = BTreeMap::new();
    let mut primary_keys: BTreeMap<(String, String), BTreeMap<i32, String>> = BTreeMap::new();
    for (schema, table, name, ordinal, data_type, nullable, key_position, default_value) in columns
    {
        if let Some(position) = key_position {
            primary_keys
                .entry((schema.clone(), table.clone()))
                .or_default()
                .insert(position, name.clone());
        }
        columns_by_table
            .entry((schema, table))
            .or_default()
            .push(Column::new(
                name,
                u32::try_from(ordinal).unwrap_or_default(),
                data_type,
                nullable == "YES",
                key_position.is_some(),
                default_value,
            )?);
    }

    struct KeyParts {
        referenced_schema: String,
        referenced_table: String,
        columns: Vec<String>,
        referenced_columns: Vec<String>,
        on_delete: Option<String>,
        on_update: Option<String>,
    }
    let mut grouped_keys: BTreeMap<(String, String, String), KeyParts> = BTreeMap::new();
    for key in keys {
        let entry = grouped_keys
            .entry((key.schema, key.table, key.constraint))
            .or_insert_with(|| KeyParts {
                referenced_schema: key.referenced_schema,
                referenced_table: key.referenced_table,
                columns: Vec::new(),
                referenced_columns: Vec::new(),
                on_delete: key.on_delete,
                on_update: key.on_update,
            });
        entry.columns.push(key.column);
        entry.referenced_columns.push(key.referenced_column);
    }
    let mut keys_by_table: BTreeMap<(String, String), Vec<ForeignKey>> = BTreeMap::new();
    for ((schema, table, constraint), parts) in grouped_keys {
        let foreign = (parts.referenced_schema != schema).then_some(parts.referenced_schema);
        let foreign_key = ForeignKey::new(
            Some(constraint),
            parts.columns,
            parts.referenced_table,
            parts.referenced_columns,
            parts.on_delete,
            parts.on_update,
        )?
        .with_referenced_schema(foreign);
        keys_by_table
            .entry((schema, table))
            .or_default()
            .push(foreign_key);
    }

    let mut schemas: Vec<(String, Vec<Table>)> = Vec::new();
    for (schema_name, table_name, table_type, size) in tables {
        ensure_active(ctx)?;
        let key = (schema_name, table_name);
        let Some(columns) = columns_by_table.remove(&key) else {
            continue;
        };
        let primary_key = primary_keys
            .remove(&key)
            .unwrap_or_default()
            .into_values()
            .collect();
        let (schema_name, table_name) = key;
        let kind = if table_type == "VIEW" {
            TableKind::View
        } else {
            TableKind::Table
        };
        let foreign_keys = keys_by_table
            .remove(&(schema_name.clone(), table_name.clone()))
            .unwrap_or_default();
        let table = Table::new(table_name, kind, columns, primary_key, foreign_keys)?
            .with_size_bytes(size.and_then(|size| u64::try_from(size).ok()));
        if let Some((_, tables)) = schemas.iter_mut().find(|(name, _)| name == &schema_name) {
            tables.push(table);
        } else {
            schemas.push((schema_name, vec![table]));
        }
    }
    schemas
        .into_iter()
        .map(|(name, tables)| Schema::new(name, tables))
        .collect()
}

pub(crate) fn pg_error(error: tokio_postgres::Error) -> DomainError {
    let code = error
        .as_db_error()
        .map(|db| match db.code().code() {
            "28P01" | "28000" => "pg.auth_failed",
            "42P01" => "pg.unknown_table",
            _ => "pg.query_failed",
        })
        .unwrap_or("pg.connection_failed");
    let message = if code == "pg.auth_failed" {
        "Autenticación rechazada"
    } else {
        "No se pudo consultar PostgreSQL"
    };
    let mut mapped = DomainError::new(code, message).with_detail("cause", pg_cause(&error));
    if let Some(db) = error.as_db_error() {
        mapped = mapped.with_detail("sqlstate", db.code().code());
        if let Some(detail) = db.detail() {
            mapped = mapped.with_detail("detail", detail);
        }
        if let Some(hint) = db.hint() {
            mapped = mapped.with_detail("hint", hint);
        }
        if let Some(tokio_postgres::error::ErrorPosition::Original(position)) = db.position() {
            mapped = mapped.with_detail("position", position.to_string());
        }
    }
    mapped
}

/// Texto del servidor. `Display` de `tokio_postgres` se queda en «db error», que no dice nada
/// (F-07.3); en fallos de red se añade la causa original.
fn pg_cause(error: &tokio_postgres::Error) -> String {
    if let Some(db) = error.as_db_error() {
        return format!(
            "{}: {} (SQLSTATE {})",
            db.severity(),
            db.message(),
            db.code().code()
        );
    }
    let mut text = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        if !text.contains(&cause_text) {
            text.push_str(": ");
            text.push_str(&cause_text);
        }
        source = cause.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(schema: &str, name: &str) -> TableRow {
        (
            schema.to_owned(),
            name.to_owned(),
            "BASE TABLE".to_owned(),
            Some(8192),
        )
    }

    fn column(schema: &str, table: &str, name: &str, ordinal: i32, pk: bool) -> PgColumnRow {
        (
            schema.to_owned(),
            table.to_owned(),
            name.to_owned(),
            ordinal,
            "integer".to_owned(),
            "NO".to_owned(),
            pk.then_some(ordinal),
            None,
        )
    }

    fn key(table: &str, column: &str, referenced: &str) -> PgKeyRow {
        PgKeyRow {
            schema: "public".to_owned(),
            table: table.to_owned(),
            constraint: "fk_lines_order".to_owned(),
            column: column.to_owned(),
            referenced_schema: "public".to_owned(),
            referenced_table: "orders".to_owned(),
            referenced_column: referenced.to_owned(),
            on_delete: Some("CASCADE".to_owned()),
            on_update: Some("NO ACTION".to_owned()),
        }
    }

    /// #47 · Con permisos parciales las reglas llegan NULL: la clave se conserva sin acciones.
    #[test]
    fn f_02_foreign_key_with_null_rules_keeps_rules_absent() {
        let mut row = key("lines", "order_id", "id");
        row.on_delete = None;
        row.on_update = None;
        let schemas = assemble_schemas(
            vec![table("public", "lines")],
            vec![column("public", "lines", "order_id", 1, false)],
            vec![row],
            &Ctx::new(),
        )
        .expect("esquemas");

        let fk = &schemas[0].tables()[0].foreign_keys()[0];
        assert_eq!(fk.on_delete(), None);
        assert_eq!(fk.on_update(), None);
    }

    #[test]
    fn f_02_1_issue_64_batched_rows_are_grouped_per_table() {
        let schemas = assemble_schemas(
            vec![
                table("public", "lines"),
                table("public", "orders"),
                table("audit", "events"),
                table("public", "empty"),
            ],
            vec![
                column("public", "orders", "tenant_id", 1, true),
                column("public", "orders", "id", 2, true),
                column("public", "lines", "tenant_id", 1, false),
                column("public", "lines", "order_id", 2, false),
                column("audit", "events", "id", 1, true),
            ],
            vec![
                key("lines", "tenant_id", "tenant_id"),
                key("lines", "order_id", "id"),
            ],
            &Ctx::new(),
        )
        .expect("esquemas");

        assert_eq!(schemas.len(), 2);
        let public = schemas
            .iter()
            .find(|schema| schema.name() == "public")
            .expect("public");
        let names: Vec<_> = public.tables().iter().map(|table| table.name()).collect();
        assert_eq!(names, vec!["lines", "orders"], "sin columnas no hay tabla");

        let lines = &public.tables()[0];
        assert_eq!(lines.columns().len(), 2);
        assert_eq!(lines.foreign_keys().len(), 1);
        let fk = &lines.foreign_keys()[0];
        assert_eq!(fk.columns(), ["tenant_id", "order_id"]);
        assert_eq!(fk.referenced_columns(), ["tenant_id", "id"]);
        assert_eq!(fk.referenced_table(), "orders");
        assert_eq!(fk.on_delete(), Some("CASCADE"));
        assert_eq!(fk.on_update(), Some("NO ACTION"));

        let orders = &public.tables()[1];
        assert_eq!(orders.primary_key(), ["tenant_id", "id"]);
    }

    #[test]
    fn f_02_1_issue_64_cancelled_introspection_stops_between_tables() {
        let ctx = Ctx::new();
        ctx.cancel();

        let error = assemble_schemas(
            vec![table("public", "orders")],
            vec![column("public", "orders", "id", 1, true)],
            Vec::new(),
            &ctx,
        )
        .expect_err("cancelado");

        assert_eq!(error.code(), "catalog.cancelled");
    }
}
