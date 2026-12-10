// SPDX-License-Identifier: GPL-3.0-or-later

//! PostgreSQL catalog adapter. Queries are fixed and all user data is obtained as parameters.

use std::{collections::BTreeMap, sync::Arc};

use arka_db_core::catalog::application::CatalogReader;
use arka_db_core::catalog::{
    CatalogSnapshot, CatalogState, Column, Database, ForeignKey, Schema, Table, TableKind,
};
use arka_db_core::connections::{ConnectionProfile, EngineKind};
use arka_db_core::connections::{ConnectionSecrets, TlsMode};
use arka_db_core::shared::{AppResult, Clock, DomainError};
use postgres_native_tls::MakeTlsConnector;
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
    ) -> AppResult<CatalogSnapshot> {
        let client = connect(profile, secrets).await?;
        read_snapshot(&client, profile, self.clock.as_ref()).await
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

async fn read_snapshot(
    client: &Client,
    profile: &ConnectionProfile,
    clock: &dyn Clock,
) -> AppResult<CatalogSnapshot> {
    let version = client
        .query_one("SELECT current_setting('server_version')", &[])
        .await
        .map_err(pg_error)?
        .get::<_, String>(0);
    let rows = client
        .query(
            "SELECT table_schema, table_name, table_type,
                    pg_total_relation_size(to_regclass(format('%I.%I', table_schema, table_name)))
             FROM information_schema.tables
             WHERE table_schema NOT IN ('pg_catalog', 'information_schema')
             ORDER BY table_schema, table_name",
            &[],
        )
        .await
        .map_err(pg_error)?;
    let mut schemas: Vec<(String, Vec<Table>)> = Vec::new();
    for row in rows {
        let schema_name: String = row.get(0);
        let table_name: String = row.get(1);
        let kind = if row.get::<_, String>(2) == "VIEW" {
            TableKind::View
        } else {
            TableKind::Table
        };
        let columns = client
            .query(
                "SELECT c.column_name, c.ordinal_position, c.data_type, c.is_nullable,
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
                        ),
                        c.column_default
                 FROM information_schema.columns c
                 WHERE c.table_schema = $1 AND c.table_name = $2
                 ORDER BY c.ordinal_position",
                &[&schema_name, &table_name],
            )
            .await
            .map_err(pg_error)?
            .into_iter()
            .map(|column| {
                let nullable: String = column.get(3);
                Column::new(
                    column.get::<_, String>(0),
                    column.get::<_, i32>(1) as u32,
                    column.get::<_, String>(2),
                    nullable == "YES",
                    column.get(4),
                    column.get(5),
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        if columns.is_empty() {
            continue;
        }
        let primary_key = columns
            .iter()
            .filter(|column| column.is_primary_key())
            .map(|column| column.name().to_owned())
            .collect();
        let foreign_keys = read_foreign_keys(client, &schema_name, &table_name).await?;
        let size_bytes = row
            .get::<_, Option<i64>>(3)
            .and_then(|size| u64::try_from(size).ok());
        let table = Table::new(table_name, kind, columns, primary_key, foreign_keys)?
            .with_size_bytes(size_bytes);
        if let Some((_, tables)) = schemas.iter_mut().find(|(name, _)| name == &schema_name) {
            tables.push(table);
        } else {
            schemas.push((schema_name, vec![table]));
        }
    }
    let schema_models = schemas
        .into_iter()
        .map(|(name, tables)| Schema::new(name, tables))
        .collect::<Result<Vec<_>, _>>()?;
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

async fn read_foreign_keys(
    client: &Client,
    schema: &str,
    table: &str,
) -> AppResult<Vec<ForeignKey>> {
    let rows = client
        .query(
            "SELECT tc.constraint_name, kcu.column_name, ccu.table_name,
                    ccu.column_name, rc.delete_rule, rc.update_rule, kcu.ordinal_position
             FROM information_schema.table_constraints tc
             JOIN information_schema.key_column_usage kcu
               ON kcu.constraint_name = tc.constraint_name
              AND kcu.table_schema = tc.table_schema
              AND kcu.table_name = tc.table_name
             JOIN information_schema.constraint_column_usage ccu
               ON ccu.constraint_name = tc.constraint_name
              AND ccu.constraint_schema = tc.table_schema
             LEFT JOIN information_schema.referential_constraints rc
               ON rc.constraint_name = tc.constraint_name
              AND rc.constraint_schema = tc.table_schema
             WHERE tc.constraint_type = 'FOREIGN KEY'
               AND tc.table_schema = $1 AND tc.table_name = $2
             ORDER BY tc.constraint_name, kcu.ordinal_position",
            &[&schema, &table],
        )
        .await
        .map_err(pg_error)?;
    let parts = rows
        .iter()
        .map(|row| {
            Ok(ForeignKeyPart {
                name: row.try_get(0)?,
                column: row.try_get(1)?,
                referenced_table: row.try_get(2)?,
                referenced_column: row.try_get(3)?,
                // `LEFT JOIN`: sin privilegios sobre la tabla referenciada no hay fila y llega NULL.
                delete_rule: row.try_get(4)?,
                update_rule: row.try_get(5)?,
            })
        })
        .collect::<Result<Vec<_>, tokio_postgres::Error>>()
        .map_err(pg_error)?;
    foreign_keys_from_parts(parts)
}

/// Una columna de una clave foránea tal como la devuelve `information_schema`.
struct ForeignKeyPart {
    name: String,
    column: String,
    referenced_table: String,
    referenced_column: String,
    delete_rule: Option<String>,
    update_rule: Option<String>,
}

/// Agrupa las columnas por restricción; una regla NULL se trata como ausente (#47).
fn foreign_keys_from_parts(parts: Vec<ForeignKeyPart>) -> AppResult<Vec<ForeignKey>> {
    let mut grouped: BTreeMap<String, Vec<ForeignKeyPart>> = BTreeMap::new();
    for part in parts {
        grouped.entry(part.name.clone()).or_default().push(part);
    }
    grouped
        .into_iter()
        .map(|(name, parts)| {
            let first = parts.first().ok_or_else(|| {
                DomainError::new("pg.introspection_failed", "Clave foránea PostgreSQL vacía")
            })?;
            ForeignKey::new(
                Some(name),
                parts.iter().map(|part| part.column.clone()).collect(),
                first.referenced_table.clone(),
                parts
                    .iter()
                    .map(|part| part.referenced_column.clone())
                    .collect(),
                first.delete_rule.clone(),
                first.update_rule.clone(),
            )
        })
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
    DomainError::new(code, message).with_detail("cause", error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(
        name: &str,
        column: &str,
        delete_rule: Option<&str>,
        update_rule: Option<&str>,
    ) -> ForeignKeyPart {
        ForeignKeyPart {
            name: name.to_owned(),
            column: column.to_owned(),
            referenced_table: "customers".to_owned(),
            referenced_column: format!("ref_{column}"),
            delete_rule: delete_rule.map(str::to_owned),
            update_rule: update_rule.map(str::to_owned),
        }
    }

    /// #47 · Con permisos parciales `referential_constraints` no tiene fila: las reglas llegan
    /// NULL y la clave foránea se conserva sin acciones, sin pánico.
    #[test]
    fn f_02_foreign_key_without_referential_constraints_keeps_rules_absent() {
        let keys =
            foreign_keys_from_parts(vec![part("orders_customer_fk", "customer_id", None, None)])
                .expect("clave foránea");

        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].name(), Some("orders_customer_fk"));
        assert_eq!(keys[0].on_delete(), None);
        assert_eq!(keys[0].on_update(), None);
    }

    #[test]
    fn f_02_foreign_key_groups_columns_and_keeps_both_rules() {
        let keys = foreign_keys_from_parts(vec![
            part("orders_pair_fk", "a", Some("CASCADE"), Some("NO ACTION")),
            part("orders_pair_fk", "b", Some("CASCADE"), Some("NO ACTION")),
        ])
        .expect("clave foránea");

        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].columns(), ["a".to_owned(), "b".to_owned()]);
        assert_eq!(
            keys[0].referenced_columns(),
            ["ref_a".to_owned(), "ref_b".to_owned()]
        );
        assert_eq!(keys[0].on_delete(), Some("CASCADE"));
        assert_eq!(keys[0].on_update(), Some("NO ACTION"));
    }
}
