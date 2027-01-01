// SPDX-License-Identifier: GPL-3.0-or-later

use arka_db_core::catalog::application::CatalogReader;
use arka_db_core::catalog::{
    CatalogSnapshot, CatalogState, Column, Database, ForeignKey, Schema, Table, TableKind,
};
use arka_db_core::connections::{ConnectionProfile, EngineKind, ServerTarget};
use arka_db_core::connections::{ConnectionSecrets, TlsMode};
use arka_db_core::shared::{AppResult, Clock, Ctx, DomainError};
use mysql_async::{prelude::Queryable, Conn, OptsBuilder, Pool, SslOpts};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

use crate::catalog_router::ensure_catalog_active;
use crate::connect_guard::{bounded_connect, CONNECT_TIMEOUT};

pub struct MysqlCatalogReader {
    clock: Arc<dyn Clock>,
}

impl MysqlCatalogReader {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self { clock }
    }
}

#[async_trait::async_trait]
impl CatalogReader for MysqlCatalogReader {
    async fn snapshot(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        ctx: &Ctx,
    ) -> AppResult<CatalogSnapshot> {
        let target = profile.location().server_target().ok_or_else(|| {
            DomainError::new(
                "mysql.invalid-location",
                "La conexión MySQL/MariaDB no tiene destino de red",
            )
        })?;
        let (pool, mut connection) = connect_cancellable(
            target,
            profile.tls(),
            secrets,
            profile.read_only().is_locked(),
            ctx,
        )
        .await?;
        let version: String = connection
            .query_first("SELECT VERSION()")
            .await
            .map_err(mysql_error)?
            .ok_or_else(|| {
                DomainError::new(
                    "mysql.introspection-failed",
                    "El servidor no devolvió versión",
                )
            })?;
        // MariaDB devuelve el valor por defecto ya como SQL desde 10.2.7; MySQL, el valor suelto.
        let literal_defaults =
            version.contains("MariaDB") && connection.server_version() >= (10, 2, 7);
        let databases: Vec<String> = connection
            .query("SELECT SCHEMA_NAME FROM INFORMATION_SCHEMA.SCHEMATA ORDER BY SCHEMA_NAME")
            .await
            .map_err(mysql_error)?;
        let databases: Vec<String> = databases
            .into_iter()
            .filter(|name| match target.database() {
                Some(wanted) => name == wanted,
                None => !SYSTEM_SCHEMAS.contains(&name.as_str()),
            })
            .collect();
        let mut result = Vec::with_capacity(databases.len());
        for database in databases {
            ensure_catalog_active(ctx)?;
            let tables: Vec<(String, String, Option<u64>, Option<String>)> = connection.exec(
                "SELECT TABLE_NAME, TABLE_TYPE, CAST(DATA_LENGTH + INDEX_LENGTH AS UNSIGNED), TABLE_COLLATION FROM INFORMATION_SCHEMA.TABLES WHERE TABLE_SCHEMA = ? ORDER BY TABLE_NAME",
                (database.clone(),),
            ).await.map_err(mysql_error)?;
            let key_rows: Vec<KeyRow> = connection.exec(
                "SELECT TABLE_NAME, CONSTRAINT_NAME, COLUMN_NAME, REFERENCED_TABLE_SCHEMA, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME
                 FROM INFORMATION_SCHEMA.KEY_COLUMN_USAGE
                 WHERE TABLE_SCHEMA = ? AND (REFERENCED_TABLE_NAME IS NOT NULL OR CONSTRAINT_NAME = 'PRIMARY')
                 ORDER BY TABLE_NAME, CONSTRAINT_NAME, ORDINAL_POSITION",
                (database.clone(),),
            ).await.map_err(mysql_error)?;
            let rule_rows: Vec<RuleRow> = connection
                .exec(
                    "SELECT TABLE_NAME, CONSTRAINT_NAME, DELETE_RULE, UPDATE_RULE
                     FROM INFORMATION_SCHEMA.REFERENTIAL_CONSTRAINTS WHERE CONSTRAINT_SCHEMA = ?",
                    (database.clone(),),
                )
                .await
                .map_err(mysql_error)?;
            let (mut primary_keys, mut foreign_keys) = group_keys(&database, key_rows, rule_rows)?;
            // Una sola consulta por base en vez de una por tabla: con 200 tablas por SSH
            // el N+1 agotaba el timeout del mapa (F-02/#64).
            let column_rows: Vec<ColumnRow> = connection
                .exec(
                    "SELECT TABLE_NAME, COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_DEFAULT, ORDINAL_POSITION, COALESCE(EXTRA, ''), COLLATION_NAME, COALESCE(COLUMN_COMMENT, '')
                     FROM INFORMATION_SCHEMA.COLUMNS WHERE TABLE_SCHEMA = ? ORDER BY TABLE_NAME, ORDINAL_POSITION",
                    (database.clone(),),
                )
                .await
                .map_err(mysql_error)?;
            let mut generated =
                generated_expressions(&mut connection, &database, &column_rows).await?;
            let mut columns_by_table: BTreeMap<String, Vec<ColumnRow>> = BTreeMap::new();
            for row in column_rows {
                columns_by_table.entry(row.0.clone()).or_default().push(row);
            }
            let mut objects = Vec::with_capacity(tables.len());
            for (name, table_type, size_bytes, table_collation) in tables {
                ensure_catalog_active(ctx)?;
                let columns = columns_by_table.remove(&name).unwrap_or_default();
                let mut domain_columns = Vec::with_capacity(columns.len());
                let primary_key: Vec<String> = primary_keys.remove(&name).unwrap_or_default();
                for row in columns {
                    let (
                        _,
                        column_name,
                        data_type,
                        nullable,
                        default,
                        ordinal,
                        extra,
                        collation,
                        comment,
                    ) = row;
                    let default_value = sql_default(default, &data_type, &extra, literal_defaults);
                    let expression = generated.remove(&(name.clone(), column_name.clone()));
                    let attributes = column_attributes(
                        &extra,
                        expression.as_deref(),
                        collation.filter(|value| Some(value) != table_collation.as_ref()),
                        &comment,
                    );
                    let is_pk = primary_key.contains(&column_name);
                    domain_columns.push(
                        Column::new(
                            column_name,
                            ordinal,
                            data_type,
                            nullable == "YES",
                            is_pk,
                            default_value,
                        )?
                        .with_attributes(attributes),
                    );
                }
                if !domain_columns.is_empty() {
                    let keys = foreign_keys.remove(&name).unwrap_or_default();
                    let table = Table::new(
                        name,
                        if table_type == "VIEW" {
                            TableKind::View
                        } else {
                            TableKind::Table
                        },
                        domain_columns,
                        primary_key,
                        keys,
                    )?;
                    objects.push(table.with_size_bytes(size_bytes));
                }
            }
            result.push(Database::new(
                database.clone(),
                vec![Schema::new(database, objects)?],
            )?);
        }
        let engine = match profile.engine() {
            EngineKind::MariaDb => EngineKind::MariaDb,
            _ => EngineKind::MySql,
        };
        let snapshot = CatalogSnapshot::new(
            profile.id().clone(),
            engine,
            version,
            result,
            self.clock.now(),
            CatalogState::Fresh,
        )?;
        // El pool espera a que vuelvan sus conexiones: hay que soltarla antes.
        drop(connection);
        pool.disconnect().await.map_err(mysql_error)?;
        Ok(snapshot)
    }
}

/// `(tabla, columna, tipo, admite nulos, valor por defecto, ordinal, extra, collation,
/// comentario)`.
type ColumnRow = (
    String,
    String,
    String,
    String,
    Option<String>,
    u32,
    String,
    Option<String>,
    String,
);

/// `(tabla, restricción, columna, base, tabla y columna referenciadas)`, ya ordenadas. Las tres
/// últimas son nulas en la clave primaria.
type KeyRow = (
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// `(tabla, restricción, ON DELETE, ON UPDATE)`.
type RuleRow = (String, String, String, String);

/// `(base y tabla referenciadas, columnas, columnas referenciadas)`.
type KeyColumns = (Option<String>, String, Vec<String>, Vec<String>);

/// Columnas de la clave primaria en el orden de la clave, por tabla.
type PrimaryKeys = BTreeMap<String, Vec<String>>;

fn group_keys(
    database: &str,
    rows: Vec<KeyRow>,
    rules: Vec<RuleRow>,
) -> AppResult<(PrimaryKeys, BTreeMap<String, Vec<ForeignKey>>)> {
    let mut rules: BTreeMap<(String, String), (String, String)> = rules
        .into_iter()
        .map(|(table, constraint, delete, update)| ((table, constraint), (delete, update)))
        .collect();
    let mut primary = PrimaryKeys::new();
    let mut grouped: BTreeMap<(String, String), KeyColumns> = BTreeMap::new();
    for (table, constraint, column, schema, referenced_table, referenced_column) in rows {
        let (Some(referenced_table), Some(referenced_column)) =
            (referenced_table, referenced_column)
        else {
            primary.entry(table).or_default().push(column);
            continue;
        };
        let entry = grouped.entry((table, constraint)).or_insert_with(|| {
            let schema = schema.filter(|schema| schema != database);
            (schema, referenced_table, Vec::new(), Vec::new())
        });
        entry.2.push(column);
        entry.3.push(referenced_column);
    }

    let mut result: BTreeMap<String, Vec<ForeignKey>> = BTreeMap::new();
    for (key, (schema, referenced, columns, referenced_columns)) in grouped {
        let (on_delete, on_update) = rules.remove(&key).unzip();
        let (table, constraint) = key;
        result.entry(table).or_default().push(
            ForeignKey::new(
                Some(constraint),
                columns,
                referenced,
                referenced_columns,
                on_delete,
                on_update,
            )?
            .with_referenced_schema(schema),
        );
    }
    Ok((primary, result))
}

fn is_generated(extra: &str) -> bool {
    let extra = extra.to_ascii_uppercase();
    extra.contains("VIRTUAL GENERATED") || extra.contains("STORED GENERATED")
}

/// Expresiones de las columnas generadas. Solo se consulta si hay alguna: los servidores
/// antiguos no tienen `GENERATION_EXPRESSION`.
async fn generated_expressions(
    connection: &mut Conn,
    database: &str,
    columns: &[ColumnRow],
) -> AppResult<BTreeMap<(String, String), String>> {
    if !columns.iter().any(|row| is_generated(&row.6)) {
        return Ok(BTreeMap::new());
    }
    let rows: Vec<(String, String, Option<String>)> = connection
        .exec(
            "SELECT TABLE_NAME, COLUMN_NAME, GENERATION_EXPRESSION
             FROM INFORMATION_SCHEMA.COLUMNS WHERE TABLE_SCHEMA = ?",
            (database.to_owned(),),
        )
        .await
        .map_err(mysql_error)?;
    Ok(rows
        .into_iter()
        .filter_map(|(table, column, expression)| Some(((table, column), expression?)))
        .collect())
}

/// Valor por defecto como fragmento SQL listo para `DEFAULT`.
///
/// `literal` indica que el servidor ya devuelve SQL (MariaDB). MySQL devuelve el contenido sin
/// comillas y marca las expresiones con `DEFAULT_GENERATED`.
fn sql_default(
    value: Option<String>,
    data_type: &str,
    extra: &str,
    literal: bool,
) -> Option<String> {
    let value = value?;
    if literal {
        return (value != "NULL").then_some(value);
    }
    let current_timestamp = value.to_ascii_uppercase().starts_with("CURRENT_TIMESTAMP");
    if extra.to_ascii_uppercase().contains("DEFAULT_GENERATED") {
        return Some(if current_timestamp {
            value
        } else {
            format!("({})", unescape_expression(&value))
        });
    }
    let data_type = data_type.to_ascii_lowercase();
    let base = data_type
        .split(|character: char| !character.is_ascii_alphanumeric())
        .next()
        .unwrap_or_default();
    let verbatim = match base {
        "timestamp" | "datetime" => current_timestamp,
        "bit" => value.starts_with("b'"),
        "binary" | "varbinary" => value.starts_with("0x"),
        "tinyint" | "smallint" | "mediumint" | "int" | "bigint" | "decimal" | "float"
        | "double" | "year" => value.parse::<f64>().is_ok(),
        _ => false,
    };
    Some(if verbatim { value } else { quoted(&value) })
}

/// MySQL guarda las expresiones con las comillas escapadas (`_utf8mb4\'x\'`).
fn unescape_expression(value: &str) -> String {
    value.replace("\\'", "'")
}

fn quoted(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "''"))
}

/// Lo que `MODIFY COLUMN` perdería si no se repite: columna generada, collation propia,
/// `ON UPDATE`, `AUTO_INCREMENT`, invisibilidad y comentario.
fn column_attributes(
    extra: &str,
    expression: Option<&str>,
    collation: Option<String>,
    comment: &str,
) -> Option<String> {
    let lower = extra.to_ascii_lowercase();
    let mut parts = Vec::new();
    match expression.filter(|_| is_generated(extra)) {
        Some(expression) => parts.push(format!(
            "GENERATED ALWAYS AS ({}) {}",
            unescape_expression(expression),
            if lower.contains("stored") {
                "STORED"
            } else {
                "VIRTUAL"
            }
        )),
        None => parts.extend(collation.map(|collation| format!("COLLATE {collation}"))),
    }
    if let Some(start) = lower.find("on update ") {
        let clause = lower[start + "on update ".len()..]
            .split_whitespace()
            .next()
            .unwrap_or_default();
        parts.push(format!("ON UPDATE {}", clause.to_ascii_uppercase()));
    }
    if lower.contains("auto_increment") {
        parts.push("AUTO_INCREMENT".to_owned());
    }
    if lower.contains("invisible") {
        parts.push("INVISIBLE".to_owned());
    }
    if !comment.is_empty() {
        parts.push(format!("COMMENT {}", quoted(comment)));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

const SYSTEM_SCHEMAS: [&str; 4] = ["information_schema", "mysql", "performance_schema", "sys"];

/// Abre una conexión con el plazo por defecto (#63): un host negro falla en segundos con
/// `mysql.connect-timeout` en lugar de esperar el timeout TCP del sistema.
pub(crate) async fn connect(
    target: &ServerTarget,
    tls: TlsMode,
    secrets: &ConnectionSecrets,
    read_only: bool,
) -> AppResult<(Pool, Conn)> {
    connect_cancellable(target, tls, secrets, read_only, &Ctx::new()).await
}

/// Igual que [`connect`], pero la espera se aborta en cuanto `ctx` se cancela.
pub(crate) async fn connect_cancellable(
    target: &ServerTarget,
    tls: TlsMode,
    secrets: &ConnectionSecrets,
    read_only: bool,
    ctx: &Ctx,
) -> AppResult<(Pool, Conn)> {
    connect_within(target, tls, secrets, read_only, ctx, CONNECT_TIMEOUT).await
}

async fn connect_within(
    target: &ServerTarget,
    tls: TlsMode,
    secrets: &ConnectionSecrets,
    read_only: bool,
    ctx: &Ctx,
    limit: Duration,
) -> AppResult<(Pool, Conn)> {
    bounded_connect(
        "mysql",
        open_connection(target, tls, secrets, read_only, false),
        ctx,
        limit,
    )
    .await
}

/// Conexión para la edición de datos: `CLIENT_FOUND_ROWS` hace que `affected_rows` cuente las
/// filas encontradas por el `WHERE`, que es lo que necesita la concurrencia optimista (#67).
pub(crate) async fn connect_for_data_writes(
    target: &ServerTarget,
    tls: TlsMode,
    secrets: &ConnectionSecrets,
    ctx: &Ctx,
) -> AppResult<(Pool, Conn)> {
    bounded_connect(
        "mysql",
        open_connection(target, tls, secrets, false, true),
        ctx,
        CONNECT_TIMEOUT,
    )
    .await
}

async fn open_connection(
    target: &ServerTarget,
    tls: TlsMode,
    secrets: &ConnectionSecrets,
    read_only: bool,
    found_rows: bool,
) -> AppResult<(Pool, Conn)> {
    let verify = tls == TlsMode::VerifyFull;
    let encrypted = SslOpts::default()
        .with_danger_accept_invalid_certs(!verify)
        .with_danger_skip_domain_validation(!verify);
    let attempts = match tls {
        TlsMode::Disable => vec![None],
        TlsMode::Prefer => vec![Some(encrypted), None],
        TlsMode::Require | TlsMode::VerifyFull => vec![Some(encrypted)],
    };

    let mut last = None;
    for ssl in attempts {
        let mut builder = OptsBuilder::default()
            .ip_or_hostname(target.host())
            .tcp_port(target.port())
            .user(target.username())
            .pass(secrets.password.as_deref())
            .db_name(target.database().map(str::to_owned))
            .ssl_opts(ssl)
            .client_found_rows(found_rows);
        if read_only {
            // Se aplica a cada conexión que abra el pool: no basta con la primera.
            builder = builder.init(vec!["SET SESSION TRANSACTION READ ONLY"]);
        }
        let pool = Pool::new(builder);
        match pool.get_conn().await {
            Ok(connection) => return Ok((pool, connection)),
            Err(error) => last = Some(mysql_error(error)),
        }
    }
    Err(last.unwrap_or_else(|| DomainError::new("mysql.connection-failed", "Sin intentos")))
}

pub(crate) fn mysql_error(error: mysql_async::Error) -> DomainError {
    let rejected = matches!(&error, mysql_async::Error::Server(server) if server.code == 1045);
    let base = if rejected {
        DomainError::new("mysql.auth-failed", "Autenticación rechazada")
    } else {
        DomainError::new(
            "mysql.connection-failed",
            "No se pudo consultar MySQL/MariaDB",
        )
    };
    base.with_detail("cause", error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::time::Instant;

    use arka_db_core::shared::CancelToken;

    /// Servidor «agujero negro» en loopback: acepta la conexión TCP y nunca envía el saludo.
    fn silent_server() -> (std::net::TcpListener, ServerTarget) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        let port = listener.local_addr().expect("puerto").port();
        let target =
            ServerTarget::new("127.0.0.1", port, None, Some("arka".to_owned())).expect("destino");
        (listener, target)
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
    }

    #[test]
    fn f_06_issue_63_connect_to_a_silent_host_fails_with_a_stable_error() {
        let (_listener, target) = silent_server();
        let started = Instant::now();

        let error = runtime()
            .block_on(connect_within(
                &target,
                TlsMode::Disable,
                &ConnectionSecrets::default(),
                false,
                &Ctx::new(),
                Duration::from_millis(300),
            ))
            .expect_err("plazo vencido");

        assert_eq!(error.code(), "mysql.connect-timeout");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn f_06_issue_63_connect_is_cancellable_before_the_server_answers() {
        let (_listener, target) = silent_server();
        let cancel = CancelToken::new();
        cancel.cancel();

        let error = runtime()
            .block_on(connect_cancellable(
                &target,
                TlsMode::Disable,
                &ConnectionSecrets::default(),
                false,
                &Ctx::with_cancel(cancel),
            ))
            .expect_err("cancelado");

        assert_eq!(error.code(), "mysql.cancelled");
    }

    #[test]
    fn f_02_1_composite_foreign_keys_are_grouped_by_constraint() {
        let row = |column: &str| {
            (
                "lines".to_owned(),
                "fk_order".to_owned(),
                column.to_owned(),
                Some("shop".to_owned()),
                Some("orders".to_owned()),
                Some(column.to_owned()),
            )
        };
        let primary = |column: &str| {
            let text = |value: &str| value.to_owned();
            (
                text("lines"),
                text("PRIMARY"),
                text(column),
                None,
                None,
                None,
            )
        };
        let rules = vec![(
            "lines".to_owned(),
            "fk_order".to_owned(),
            "CASCADE".to_owned(),
            "RESTRICT".to_owned(),
        )];
        let rows = vec![
            primary("b"),
            primary("a"),
            row("tenant_id"),
            row("order_id"),
        ];
        let (primary, keys) = group_keys("shop", rows, rules).expect("claves");

        assert_eq!(primary["lines"], ["b", "a"], "orden de la clave");
        assert_eq!(keys["lines"].len(), 1);
        let key = &keys["lines"][0];
        assert_eq!(key.columns(), ["tenant_id", "order_id"]);
        assert_eq!(key.referenced_schema(), None);
        assert_eq!(
            (key.on_delete(), key.on_update()),
            (Some("CASCADE"), Some("RESTRICT"))
        );
    }

    #[test]
    fn f_02_3_mysql_defaults_become_executable_sql() {
        let default = |value: &str, data_type: &str, extra: &str| {
            sql_default(Some(value.to_owned()), data_type, extra, false)
        };
        for (value, data_type, extra, expected) in [
            ("it's \\", "varchar(9)", "", "'it''s \\\\'"),
            ("", "char(1)", "", "''"),
            ("7", "varchar(9)", "", "'7'"),
            ("7", "int unsigned", "", "7"),
            ("1.50", "decimal(10,2)", "", "1.50"),
            ("b'101'", "bit(8)", "", "b'101'"),
            ("CURRENT_TIMESTAMP", "datetime", "", "CURRENT_TIMESTAMP"),
            ("2026-01-01", "date", "", "'2026-01-01'"),
            (
                "upper(_utf8mb4\\'x\\')",
                "varchar(9)",
                "DEFAULT_GENERATED",
                "(upper(_utf8mb4'x'))",
            ),
        ] {
            assert_eq!(default(value, data_type, extra).as_deref(), Some(expected));
        }
        let literal = |value: &str| sql_default(Some(value.to_owned()), "text", "", true);
        assert_eq!(literal("NULL"), None);
        assert_eq!(literal("'NULL'").as_deref(), Some("'NULL'"));
    }
}
