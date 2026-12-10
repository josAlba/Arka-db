// SPDX-License-Identifier: GPL-3.0-or-later

//! Lectura y edición de datos para PostgreSQL (F-08).
//!
//! Las celdas se leen como texto (`col::text`) para conservar decimales, fechas y JSON sin
//! depender de tipos binarios del driver. Las escrituras usan el protocolo extendido: cada valor
//! viaja como parámetro de texto y el cast al tipo real de la columna lo aplica el servidor.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use arka_db_core::connections::{ConnectionProfile, ConnectionSecrets};
use arka_db_core::data::{
    CellEdit, DataApplyRequest, DataApplyResult, DataPage, DataReader, DataWriter, PageRequest,
    RowPatch,
};
use arka_db_core::query::{CellValue, ColumnMeta};
use arka_db_core::shared::{AppResult, Ctx, DomainError};
use postgres_native_tls::MakeTlsConnector;
use tokio_postgres::types::ToSql;
use tokio_postgres::Client;

use super::catalog::{connect, pg_error, tls_connector};
use crate::data_sql::{ensure_row_matched, guard_write, preview, qualified_name, DataDialect};

const CANCEL_POLL: Duration = Duration::from_millis(50);
const CANCEL_TIMEOUT: Duration = Duration::from_secs(5);
const COUNT_TIMEOUT: Duration = Duration::from_secs(5);

/// Adaptador de datos PostgreSQL.
pub struct PostgresData;

impl PostgresData {
    pub fn new() -> Self {
        Self
    }
}

impl Default for PostgresData {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl DataReader for PostgresData {
    async fn page(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        request: &PageRequest,
        ctx: &Ctx,
    ) -> AppResult<DataPage> {
        let client = connect(profile, secrets).await?;
        let connector = tls_connector(profile)?;
        let schema = request.schema().unwrap_or("public").to_owned();

        let stop = Arc::new(AtomicBool::new(false));
        let cancel_task = spawn_cancel_watcher(
            client.cancel_token(),
            connector,
            ctx.clone(),
            Arc::clone(&stop),
        );
        let outcome = page_client(&client, &schema, request, ctx).await;
        stop.store(true, Ordering::SeqCst);
        let _ = cancel_task.await;

        outcome
    }
}

#[async_trait::async_trait]
impl DataWriter for PostgresData {
    async fn apply(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        request: &DataApplyRequest,
        ctx: &Ctx,
    ) -> AppResult<DataApplyResult> {
        guard_write(profile, request)?;
        let mut client = connect(profile, secrets).await?;
        let connector = tls_connector(profile)?;
        let schema = request.schema().unwrap_or("public").to_owned();

        let stop = Arc::new(AtomicBool::new(false));
        let cancel_task = spawn_cancel_watcher(
            client.cancel_token(),
            connector,
            ctx.clone(),
            Arc::clone(&stop),
        );
        let outcome = apply_client(&mut client, &schema, request, ctx).await;
        stop.store(true, Ordering::SeqCst);
        let _ = cancel_task.await;

        outcome
    }
}

fn spawn_cancel_watcher(
    token: tokio_postgres::CancelToken,
    connector: MakeTlsConnector,
    ctx: Ctx,
    stop: Arc<AtomicBool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            if ctx.is_cancelled() {
                let _ = tokio::time::timeout(CANCEL_TIMEOUT, token.cancel_query(connector)).await;
                break;
            }
            tokio::time::sleep(CANCEL_POLL).await;
        }
    })
}

async fn page_client(
    client: &Client,
    schema: &str,
    request: &PageRequest,
    ctx: &Ctx,
) -> AppResult<DataPage> {
    if ctx.is_cancelled() {
        return Err(cancelled());
    }
    let shape = read_shape(client, schema, request.table()).await?;
    let select = select_sql(schema, request, &shape)?;

    let limit = i64::from(request.limit());
    let offset = i64::from(request.offset());
    let rows = client
        .query(&select, &[&limit, &offset])
        .await
        .map_err(|error| pg_data_error(error, ctx))?;

    let mut data = Vec::with_capacity(rows.len());
    for row in &rows {
        let mut values = Vec::with_capacity(shape.columns.len());
        for (index, column) in shape.columns.iter().enumerate() {
            let text = row
                .try_get::<_, Option<String>>(index)
                .map_err(|error| pg_data_error(error, ctx))?;
            values.push(cell_from_pg_text(text, column));
        }
        data.push(values);
    }

    let total = count_rows(client, schema, request.table(), ctx).await;
    if ctx.is_cancelled() {
        return Err(cancelled());
    }
    let next_offset = next_offset(request.offset(), request.limit(), data.len(), total);

    let columns = shape
        .columns
        .iter()
        .map(|column| {
            ColumnMeta::new(
                column.name.as_str(),
                column.data_type.as_str(),
                column.nullable,
            )
        })
        .collect::<AppResult<Vec<_>>>()?;

    DataPage::new(columns, data, total, next_offset)
}

async fn apply_client(
    client: &mut Client,
    schema: &str,
    request: &DataApplyRequest,
    ctx: &Ctx,
) -> AppResult<DataApplyResult> {
    if ctx.is_cancelled() {
        return Err(cancelled());
    }
    let shape = read_shape(client, schema, request.table()).await?;
    if shape.primary_key.is_empty() {
        return Err(DomainError::new(
            "data.no-primary-key",
            "La tabla no tiene clave primaria: la edición está deshabilitada",
        )
        .with_detail("table", request.table()));
    }
    for patch in request.patches() {
        validate_patch(patch, &shape, request.table())?;
    }

    let sql_preview = preview(
        DataDialect::Postgres,
        schema,
        request.table(),
        request.patches(),
    )?;

    let transaction = client
        .transaction()
        .await
        .map_err(|error| pg_data_error(error, ctx))?;
    let mut affected = 0u64;

    for (row, patch) in request.patches().iter().enumerate() {
        if ctx.is_cancelled() {
            let _ = transaction.rollback().await;
            return Err(cancelled());
        }

        let (sql, values) = patch_sql(schema, request.table(), patch, &shape)?;
        let params: Vec<&(dyn ToSql + Sync)> = values
            .iter()
            .map(|value| value as &(dyn ToSql + Sync))
            .collect();
        match transaction.execute(&sql, &params).await {
            Ok(count) => {
                if let Err(conflict) = ensure_row_matched(count, row) {
                    let _ = transaction.rollback().await;
                    return Err(conflict);
                }
                affected = affected.saturating_add(count);
            }
            Err(error) => {
                let _ = transaction.rollback().await;
                return Err(pg_data_error(error, ctx));
            }
        }
    }

    transaction
        .commit()
        .await
        .map_err(|error| pg_data_error(error, ctx))?;

    DataApplyResult::new(affected, sql_preview)
}

async fn read_shape(client: &Client, schema: &str, table: &str) -> AppResult<TableShape> {
    let rows = client
        .query(
            "SELECT c.column_name, c.data_type, c.udt_name, c.is_nullable,
                    EXISTS (
                        SELECT 1
                        FROM information_schema.table_constraints tc
                        JOIN information_schema.key_column_usage k
                          ON k.constraint_name = tc.constraint_name
                         AND k.table_schema = tc.table_schema
                         AND k.table_name = tc.table_name
                        WHERE tc.constraint_type = 'PRIMARY KEY'
                          AND tc.table_schema = c.table_schema
                          AND tc.table_name = c.table_name
                          AND k.column_name = c.column_name
                    )
             FROM information_schema.columns c
             WHERE c.table_schema = $1 AND c.table_name = $2
             ORDER BY c.ordinal_position",
            &[&schema, &table],
        )
        .await
        .map_err(|error| pg_data_error(error, &Ctx::new()))?;

    if rows.is_empty() {
        return Err(DomainError::new(
            "data.unknown-table",
            "No existe la tabla o vista solicitada",
        )
        .with_detail("schema", schema)
        .with_detail("table", table));
    }

    let mut columns = Vec::with_capacity(rows.len());
    let mut primary_key = Vec::new();
    for row in rows {
        let name: String = row.get(0);
        let data_type: String = row.get(1);
        let udt_name: String = row.get(2);
        let nullable: String = row.get(3);
        let is_primary_key: bool = row.get(4);
        if is_primary_key {
            primary_key.push(name.clone());
        }
        columns.push(ColumnShape {
            name,
            data_type,
            udt_name,
            nullable: nullable == "YES",
        });
    }

    Ok(TableShape {
        columns,
        primary_key,
    })
}

#[derive(Debug)]
struct ColumnShape {
    name: String,
    data_type: String,
    udt_name: String,
    nullable: bool,
}

#[derive(Debug)]
struct TableShape {
    columns: Vec<ColumnShape>,
    primary_key: Vec<String>,
}

impl TableShape {
    fn has_column(&self, name: &str) -> bool {
        self.columns.iter().any(|column| column.name == name)
    }

    fn column(&self, name: &str) -> AppResult<&ColumnShape> {
        self.columns
            .iter()
            .find(|column| column.name == name)
            .ok_or_else(|| unknown_column(name))
    }
}

fn select_sql(schema: &str, request: &PageRequest, shape: &TableShape) -> AppResult<String> {
    let dialect = DataDialect::Postgres;
    let target = qualified_name(dialect, schema, request.table())?;
    let columns = shape
        .columns
        .iter()
        .map(|column| {
            Ok(format!(
                "{}::text AS {}",
                dialect.quote(&column.name)?,
                dialect.quote(&column.name)?
            ))
        })
        .collect::<AppResult<Vec<_>>>()?
        .join(", ");

    let order = match request.order_by() {
        Some(column) => {
            if !shape.has_column(column) {
                return Err(unknown_column(column));
            }
            format!(
                " ORDER BY {} {}",
                dialect.quote(column)?,
                if request.descending() { "DESC" } else { "ASC" }
            )
        }
        None => String::new(),
    };

    Ok(format!(
        "SELECT {columns} FROM {target}{order} LIMIT $1 OFFSET $2"
    ))
}

async fn count_rows(client: &Client, schema: &str, table: &str, ctx: &Ctx) -> Option<u64> {
    if ctx.is_cancelled() {
        return None;
    }
    let target = qualified_name(DataDialect::Postgres, schema, table).ok()?;
    let count = format!("SELECT COUNT(*) FROM {target}");
    match tokio::time::timeout(COUNT_TIMEOUT, client.query_one(&count, &[])).await {
        Ok(Ok(row)) => row
            .try_get::<_, i64>(0)
            .ok()
            .and_then(|total| u64::try_from(total).ok()),
        _ => None,
    }
}

fn validate_patch(patch: &RowPatch, shape: &TableShape, table: &str) -> AppResult<()> {
    let actual: HashSet<&str> = shape.primary_key.iter().map(String::as_str).collect();
    let given: HashSet<&str> = patch.primary_key().iter().map(CellEdit::column).collect();
    if given != actual || patch.primary_key().len() != shape.primary_key.len() {
        return Err(DomainError::new(
            "data.invalid-primary-key",
            "La clave primaria enviada no coincide con la de la tabla",
        )
        .with_detail("table", table));
    }
    for edit in patch
        .primary_key()
        .iter()
        .chain(patch.changes().iter())
        .chain(patch.expected().iter())
    {
        if !shape.has_column(edit.column()) {
            return Err(unknown_column(edit.column()));
        }
    }
    Ok(())
}

fn patch_sql(
    schema: &str,
    table: &str,
    patch: &RowPatch,
    shape: &TableShape,
) -> AppResult<(String, Vec<Option<String>>)> {
    let dialect = DataDialect::Postgres;
    let target = qualified_name(dialect, schema, table)?;
    let mut values = Vec::with_capacity(patch.primary_key().len() + patch.changes().len());
    let mut index = 1usize;

    if patch.is_delete() {
        let mut conditions = Vec::with_capacity(patch.primary_key().len());
        for edit in patch.primary_key() {
            conditions.push(format!(
                "{} = {}::text::{}",
                dialect.quote(edit.column())?,
                dialect.placeholder(index),
                cast_type(shape, edit.column())?
            ));
            index += 1;
            values.push(pg_text(edit.value()));
        }
        push_expected(patch, shape, &mut index, &mut conditions, &mut values)?;
        return Ok((
            format!("DELETE FROM {target} WHERE {}", conditions.join(" AND ")),
            values,
        ));
    }

    let mut assignments = Vec::with_capacity(patch.changes().len());
    for edit in patch.changes() {
        assignments.push(format!(
            "{} = {}::text::{}",
            dialect.quote(edit.column())?,
            dialect.placeholder(index),
            cast_type(shape, edit.column())?
        ));
        index += 1;
        values.push(pg_text(edit.value()));
    }
    let mut conditions = Vec::with_capacity(patch.primary_key().len());
    for edit in patch.primary_key() {
        conditions.push(format!(
            "{} = {}::text::{}",
            dialect.quote(edit.column())?,
            dialect.placeholder(index),
            cast_type(shape, edit.column())?
        ));
        index += 1;
        values.push(pg_text(edit.value()));
    }
    push_expected(patch, shape, &mut index, &mut conditions, &mut values)?;

    Ok((
        format!(
            "UPDATE {target} SET {} WHERE {}",
            assignments.join(", "),
            conditions.join(" AND ")
        ),
        values,
    ))
}

/// Valores originales en el `WHERE` (concurrencia optimista, #67).
///
/// Se comparan las formas de texto canónicas del tipo (`col::text` frente a
/// `$n::text::tipo::text`): así funciona también con tipos sin operador `=` (como `json`) y
/// con formatos de fecha o número distintos al leerlos. `IS NOT DISTINCT FROM` protege los
/// originales `NULL`.
fn push_expected(
    patch: &RowPatch,
    shape: &TableShape,
    index: &mut usize,
    conditions: &mut Vec<String>,
    values: &mut Vec<Option<String>>,
) -> AppResult<()> {
    let dialect = DataDialect::Postgres;
    for edit in patch.expected() {
        conditions.push(dialect.null_safe_equals(
            &format!("{}::text", dialect.quote(edit.column())?),
            &format!(
                "{}::text::{}::text",
                dialect.placeholder(*index),
                cast_type(shape, edit.column())?
            ),
        ));
        *index += 1;
        values.push(pg_text(edit.value()));
    }
    Ok(())
}

fn cast_type<'a>(shape: &'a TableShape, column: &str) -> AppResult<&'a str> {
    let column = shape.column(column)?;
    let udt = column.udt_name.as_str();
    if is_type_identifier(udt) {
        Ok(udt)
    } else {
        Err(DomainError::new(
            "data.unsupported-type",
            "El tipo de la columna no se puede usar como parámetro",
        )
        .with_detail("column", column.name.clone())
        .with_detail("type", udt))
    }
}

fn is_type_identifier(value: &str) -> bool {
    let mut characters = value.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

fn pg_text(value: &CellValue) -> Option<String> {
    match value {
        CellValue::Null => None,
        CellValue::Bool(value) => Some(if *value { "true" } else { "false" }.to_owned()),
        CellValue::Int(value) => Some(value.to_string()),
        CellValue::Float(value) => Some(value.to_string()),
        CellValue::Decimal(value)
        | CellValue::Text(value)
        | CellValue::Json(value)
        | CellValue::Date(value)
        | CellValue::Time(value)
        | CellValue::Timestamp(value) => Some(value.clone()),
        CellValue::Bytes(value) => {
            let hex = value
                .strip_prefix("0x")
                .or_else(|| value.strip_prefix("0X"))
                .unwrap_or(value);
            Some(format!("\\x{hex}"))
        }
    }
}

fn cell_from_pg_text(text: Option<String>, column: &ColumnShape) -> CellValue {
    cell_from_pg_type(text, &column.udt_name)
}

/// Convierte el texto de una celda según el nombre del tipo PostgreSQL (`udt_name` o el nombre
/// del OID). Un tipo desconocido es texto: el valor literal nunca se reinterpreta (#57).
pub(super) fn cell_from_pg_type(text: Option<String>, type_name: &str) -> CellValue {
    let Some(text) = text else {
        return CellValue::Null;
    };
    match type_name {
        "bool" => match text.as_str() {
            "t" | "true" | "1" => CellValue::Bool(true),
            "f" | "false" | "0" => CellValue::Bool(false),
            _ => CellValue::Text(text),
        },
        "int2" | "int4" | "int8" | "oid" => text
            .parse::<i64>()
            .map(CellValue::Int)
            .unwrap_or_else(|_| CellValue::Text(text)),
        "float4" | "float8" => text
            .parse::<f64>()
            .map(CellValue::Float)
            .unwrap_or_else(|_| CellValue::Text(text)),
        "numeric" | "money" => CellValue::Decimal(text),
        "json" | "jsonb" => CellValue::Json(text),
        "date" => CellValue::Date(text),
        "time" | "timetz" => CellValue::Time(text),
        "timestamp" | "timestamptz" => CellValue::Timestamp(text),
        "bytea" => CellValue::Bytes(pg_bytea_to_hex(&text)),
        _ => CellValue::Text(text),
    }
}

fn pg_bytea_to_hex(text: &str) -> String {
    let hex = text
        .strip_prefix("\\x")
        .or_else(|| text.strip_prefix("0x"))
        .unwrap_or(text);
    format!("0x{hex}")
}

fn next_offset(offset: u32, limit: u32, rows: usize, total: Option<u64>) -> Option<u32> {
    if rows < limit as usize {
        return None;
    }
    let next = offset.saturating_add(limit);
    match total {
        Some(total) if u64::from(next) >= total => None,
        _ => Some(next),
    }
}

fn unknown_column(column: &str) -> DomainError {
    DomainError::new("data.invalid-column", "La columna no existe en la tabla")
        .with_detail("column", column)
}

fn cancelled() -> DomainError {
    DomainError::new("data.cancelled", "La operación de datos fue cancelada")
}

fn pg_data_error(error: tokio_postgres::Error, ctx: &Ctx) -> DomainError {
    if ctx.is_cancelled() {
        return cancelled();
    }
    let mapped = pg_error(error);
    match mapped.code() {
        "pg.auth_failed" | "pg.connection_failed" => mapped,
        "pg.unknown_table" => DomainError::new(
            "data.unknown-table",
            "No existe la tabla o vista solicitada",
        )
        .with_detail("cause", mapped.message().to_owned()),
        _ => DomainError::new(
            "data.execution-failed",
            "No se pudo ejecutar la operación de datos PostgreSQL",
        )
        .with_detail("cause", mapped.message().to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_core::data::CellEdit;

    fn column(name: &str, udt: &str) -> ColumnShape {
        ColumnShape {
            name: name.to_owned(),
            data_type: udt.to_owned(),
            udt_name: udt.to_owned(),
            nullable: true,
        }
    }

    #[test]
    fn f_08_4_issue_67_original_values_are_compared_by_canonical_text_and_null_safe() {
        let shape = TableShape {
            columns: vec![column("id", "int4"), column("doc", "json")],
            primary_key: vec!["id".to_owned()],
        };
        let edit = |column: &str, value: CellValue| CellEdit::new(column, value).expect("celda");
        let patch = RowPatch::new(
            vec![edit("id", CellValue::Int(1))],
            vec![edit("doc", CellValue::Json("{}".to_owned()))],
        )
        .expect("fila")
        .with_expected(vec![edit("doc", CellValue::Null)])
        .expect("original");

        let (sql, values) = patch_sql("public", "docs", &patch, &shape).expect("sql");

        assert_eq!(
            sql,
            "UPDATE \"public\".\"docs\" SET \"doc\" = $1::text::json WHERE \"id\" = $2::text::int4 \
             AND \"doc\"::text IS NOT DISTINCT FROM $3::text::json::text"
        );
        assert_eq!(values.len(), 3);
        assert_eq!(values[2], None, "el original NULL viaja como NULL");
    }
}
