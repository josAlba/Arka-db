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
    let mut grouped: BTreeMap<String, Vec<(String, String, String, String)>> = BTreeMap::new();
    for row in rows {
        grouped.entry(row.get(0)).or_default().push((
            row.get(1),
            row.get(2),
            row.get(3),
            row.get(4),
        ));
    }
    grouped
        .into_iter()
        .map(|(name, parts)| {
            let first = parts.first().ok_or_else(|| {
                DomainError::new("pg.introspection_failed", "Clave foránea PostgreSQL vacía")
            })?;
            ForeignKey::new(
                Some(name),
                parts.iter().map(|part| part.0.clone()).collect(),
                first.1.clone(),
                parts.iter().map(|part| part.2.clone()).collect(),
                Some(first.3.clone()),
                None,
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
