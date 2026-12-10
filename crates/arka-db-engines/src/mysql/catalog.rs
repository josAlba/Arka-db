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
            let tables: Vec<(String, String, Option<u64>)> = connection.exec(
                "SELECT TABLE_NAME, TABLE_TYPE, CAST(DATA_LENGTH + INDEX_LENGTH AS UNSIGNED) FROM INFORMATION_SCHEMA.TABLES WHERE TABLE_SCHEMA = ? ORDER BY TABLE_NAME",
                (database.clone(),),
            ).await.map_err(mysql_error)?;
            let key_rows: Vec<KeyRow> = connection.exec(
                "SELECT TABLE_NAME, CONSTRAINT_NAME, COLUMN_NAME, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME
                 FROM INFORMATION_SCHEMA.KEY_COLUMN_USAGE
                 WHERE TABLE_SCHEMA = ? AND REFERENCED_TABLE_SCHEMA = TABLE_SCHEMA
                 ORDER BY TABLE_NAME, CONSTRAINT_NAME, ORDINAL_POSITION",
                (database.clone(),),
            ).await.map_err(mysql_error)?;
            let mut foreign_keys = group_foreign_keys(key_rows)?;
            // Una sola consulta por base en vez de una por tabla: con 200 tablas por SSH
            // el N+1 agotaba el timeout del mapa (F-02/#64).
            let column_rows: Vec<TableColumnRow> = connection
                .exec(
                    "SELECT TABLE_NAME, COLUMN_NAME, DATA_TYPE, IS_NULLABLE, COLUMN_KEY, COLUMN_DEFAULT, ORDINAL_POSITION
                     FROM INFORMATION_SCHEMA.COLUMNS WHERE TABLE_SCHEMA = ? ORDER BY TABLE_NAME, ORDINAL_POSITION",
                    (database.clone(),),
                )
                .await
                .map_err(mysql_error)?;
            let mut columns_by_table: BTreeMap<String, Vec<ColumnRow>> = BTreeMap::new();
            for (table_name, column_name, data_type, nullable, key, default_value, ordinal) in
                column_rows
            {
                columns_by_table.entry(table_name).or_default().push((
                    column_name,
                    data_type,
                    nullable,
                    key,
                    default_value,
                    ordinal,
                ));
            }
            let mut objects = Vec::with_capacity(tables.len());
            for (name, table_type, size_bytes) in tables {
                ensure_catalog_active(ctx)?;
                let columns = columns_by_table.remove(&name).unwrap_or_default();
                let mut domain_columns = Vec::with_capacity(columns.len());
                let mut primary_key = Vec::new();
                for (column_name, data_type, nullable, key, default_value, ordinal) in columns {
                    let is_pk = key == "PRI";
                    if is_pk {
                        primary_key.push(column_name.clone());
                    }
                    domain_columns.push(Column::new(
                        column_name,
                        ordinal,
                        data_type,
                        nullable == "YES",
                        is_pk,
                        default_value,
                    )?);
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

/// `(columna, tipo, admite nulos, clave, valor por defecto, ordinal)`.
type ColumnRow = (String, String, String, String, Option<String>, u32);

/// Igual que [`ColumnRow`] pero con el nombre de la tabla delante, para agrupar por lote.
type TableColumnRow = (String, String, String, String, String, Option<String>, u32);

/// `(tabla, restricción, columna, tabla referenciada, columna referenciada)`, ya ordenadas.
type KeyRow = (String, String, String, String, String);

/// `(tabla referenciada, columnas, columnas referenciadas)`.
type KeyColumns = (String, Vec<String>, Vec<String>);

fn group_foreign_keys(rows: Vec<KeyRow>) -> AppResult<BTreeMap<String, Vec<ForeignKey>>> {
    let mut grouped: BTreeMap<(String, String), KeyColumns> = BTreeMap::new();
    for (table, constraint, column, referenced_table, referenced_column) in rows {
        let entry = grouped
            .entry((table, constraint))
            .or_insert_with(|| (referenced_table, Vec::new(), Vec::new()));
        entry.1.push(column);
        entry.2.push(referenced_column);
    }

    let mut result: BTreeMap<String, Vec<ForeignKey>> = BTreeMap::new();
    for ((table, constraint), (referenced, columns, referenced_columns)) in grouped {
        result.entry(table).or_default().push(ForeignKey::new(
            Some(constraint),
            columns,
            referenced,
            referenced_columns,
            None,
            None,
        )?);
    }
    Ok(result)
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
                "orders".to_owned(),
                column.to_owned(),
            )
        };
        let keys = group_foreign_keys(vec![row("tenant_id"), row("order_id")]).expect("claves");

        assert_eq!(keys["lines"].len(), 1);
        assert_eq!(keys["lines"][0].columns(), ["tenant_id", "order_id"]);
    }
}
