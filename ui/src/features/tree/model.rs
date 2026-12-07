// SPDX-License-Identifier: GPL-3.0-or-later

//! Árbol de la columna izquierda: entorno → conexión → bases → tablas → columnas.

use std::collections::{HashMap, HashSet};

use arka_db_contract::catalog::{CatalogSnapshotDto, TableDto, TableKindDto};
use arka_db_contract::connection::{
    ConnectionSummaryDto, ConnectionTargetDto, EngineKindDto, EnvironmentDto,
};
use arka_db_contract::map::{ServerNodeDto, ServerStatusDto};

const SEP: char = '\u{1f}';

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DbRef {
    pub connection: String,
    pub database: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TableRef {
    pub db: DbRef,
    pub schema: String,
    pub table: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RowKind {
    Group,
    Connection(String),
    Folder,
    Database(DbRef),
    Table(TableRef),
    View(TableRef),
    Column,
    Note,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Row {
    pub key: String,
    pub depth: u8,
    pub kind: RowKind,
    pub label: String,
    pub detail: String,
    pub size: Option<String>,
    pub expandable: bool,
    pub expanded: bool,
    pub production: bool,
    /// Motor, icono y color de una fila de conexión.
    pub look: Option<(EngineKindDto, Option<String>, Option<String>)>,
}

fn key(parts: &[&str]) -> String {
    parts.join(&SEP.to_string())
}

pub fn environment_label(environment: EnvironmentDto) -> &'static str {
    match environment {
        EnvironmentDto::Prod => "Prod",
        EnvironmentDto::Staging => "Staging",
        EnvironmentDto::Dev => "Dev",
    }
}

pub fn group_key(environment: EnvironmentDto) -> String {
    key(&["env", environment_label(environment)])
}

pub fn connection_key(connection: &str) -> String {
    key(&["conn", connection])
}

pub fn table_key(table: &TableRef) -> String {
    key(&[
        "table",
        &table.db.connection,
        &table.db.database,
        &table.schema,
        &table.table,
    ])
}

/// Claves que hay que expandir para que una tabla quede visible y abierta.
pub fn reveal_keys(table: &TableRef, environment: EnvironmentDto) -> Vec<String> {
    let DbRef {
        connection,
        database,
    } = &table.db;
    vec![
        group_key(environment),
        connection_key(connection),
        key(&["dbs", connection]),
        key(&["db", connection, database]),
        key(&["tables", connection, database]),
        key(&["views", connection, database]),
        table_key(table),
    ]
}

pub fn format_size(bytes: u64) -> String {
    let (value, unit) = match bytes {
        0..=1023 => return format!("{bytes}B"),
        1024..=1_048_575 => (bytes as f64 / 1024.0, "K"),
        1_048_576..=1_073_741_823 => (bytes as f64 / 1_048_576.0, "M"),
        _ => (bytes as f64 / 1_073_741_824.0, "G"),
    };
    if unit == "K" || value >= 100.0 {
        format!("{value:.0}{unit}")
    } else {
        format!("{value:.1}{unit}").replace('.', ",")
    }
}

struct Builder<'a> {
    expanded: &'a HashSet<String>,
    filter: String,
    rows: Vec<Row>,
}

impl Builder<'_> {
    fn matches(&self, text: &str) -> bool {
        !self.filter.is_empty() && text.to_lowercase().contains(&self.filter)
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        key: String,
        depth: u8,
        kind: RowKind,
        label: impl Into<String>,
        detail: impl Into<String>,
        expandable: bool,
        production: bool,
    ) -> bool {
        // Al filtrar, los contenedores se abren solos para mostrar las coincidencias.
        let filtering =
            !self.filter.is_empty() && !matches!(kind, RowKind::Table(_) | RowKind::View(_));
        let expanded = expandable && (filtering || self.expanded.contains(&key));
        self.rows.push(Row {
            key,
            depth,
            kind,
            label: label.into(),
            detail: detail.into(),
            size: None,
            expandable,
            expanded,
            production,
            look: None,
        });
        expanded
    }

    /// Descarta un contenedor filtrado que no ha aportado ninguna coincidencia.
    fn prune(&mut self, start: usize, label: &str) {
        if !self.filter.is_empty() && self.rows.len() == start + 1 && !self.matches(label) {
            self.rows.truncate(start);
        }
    }

    fn table(&mut self, reference: TableRef, table: &TableDto, label: String, production: bool) {
        if !self.filter.is_empty() && !self.matches(&table.name) {
            return;
        }
        let kind = match table.kind {
            TableKindDto::Table => RowKind::Table(reference.clone()),
            TableKindDto::View => RowKind::View(reference.clone()),
        };
        let open = self.push(table_key(&reference), 5, kind, label, "", true, production);
        if let (Some(size), Some(row)) = (table.size_bytes, self.rows.last_mut()) {
            row.size = Some(format_size(size));
        }
        if open {
            for column in &table.columns {
                let detail = if column.is_primary_key {
                    format!("{} · PK", column.data_type)
                } else {
                    column.data_type.clone()
                };
                let id = key(&[&table_key(&reference), &column.name]);
                self.push(
                    id,
                    6,
                    RowKind::Column,
                    &column.name,
                    detail,
                    false,
                    production,
                );
            }
        }
    }

    fn databases(&mut self, server: &ServerNodeDto, snapshot: &CatalogSnapshotDto) {
        let production = server.environment == EnvironmentDto::Prod;
        let folder = key(&["dbs", &server.id]);
        let start = self.rows.len();
        if !self.push(
            folder,
            2,
            RowKind::Folder,
            "Bases de datos",
            "",
            true,
            production,
        ) {
            return;
        }
        for database in &snapshot.databases {
            let db = DbRef {
                connection: server.id.clone(),
                database: database.name.clone(),
            };
            let db_start = self.rows.len();
            let id = key(&["db", &server.id, &database.name]);
            let kind = RowKind::Database(db.clone());
            if self.push(id, 3, kind, &database.name, "", true, production) {
                for (folder, title, wanted) in [
                    ("tables", "Tablas", TableKindDto::Table),
                    ("views", "Vistas", TableKindDto::View),
                ] {
                    let tables: Vec<_> = database
                        .schemas
                        .iter()
                        .flat_map(|schema| schema.tables.iter().map(move |t| (schema, t)))
                        .filter(|(_, table)| table.kind == wanted)
                        .collect();
                    if tables.is_empty() {
                        continue;
                    }
                    let folder_start = self.rows.len();
                    let id = key(&[folder, &server.id, &database.name]);
                    let count = tables.len().to_string();
                    if self.push(id, 4, RowKind::Folder, title, count, true, production) {
                        for (schema, table) in tables {
                            let label = if database.schemas.len() > 1 {
                                format!("{}.{}", schema.name, table.name)
                            } else {
                                table.name.clone()
                            };
                            let reference = TableRef {
                                db: db.clone(),
                                schema: schema.name.clone(),
                                table: table.name.clone(),
                            };
                            self.table(reference, table, label, production);
                        }
                    }
                    self.prune(folder_start, title);
                }
            }
            self.prune(db_start, &database.name);
        }
        self.prune(start, "");
    }
}

/// Filas visibles del árbol, en orden. `targets` aporta `host:puerto` o la ruta.
pub fn rows(
    servers: &[ServerNodeDto],
    targets: &HashMap<String, ConnectionSummaryDto>,
    catalogs: &HashMap<String, CatalogSnapshotDto>,
    expanded: &HashSet<String>,
    filter: &str,
) -> Vec<Row> {
    let mut builder = Builder {
        expanded,
        filter: filter.trim().to_lowercase(),
        rows: Vec::new(),
    };

    for environment in [
        EnvironmentDto::Prod,
        EnvironmentDto::Staging,
        EnvironmentDto::Dev,
    ] {
        let members: Vec<_> = servers
            .iter()
            .filter(|server| server.environment == environment)
            .collect();
        if members.is_empty() {
            continue;
        }
        let label = environment_label(environment);
        let production = environment == EnvironmentDto::Prod;
        let group_start = builder.rows.len();
        let id = group_key(environment);
        if builder.push(id, 0, RowKind::Group, label, "", true, false) {
            for server in members {
                let start = builder.rows.len();
                let detail = targets
                    .get(&server.id)
                    .map(|summary| match &summary.target {
                        ConnectionTargetDto::Sqlite { path } => path.clone(),
                        ConnectionTargetDto::Server { host, port, .. } => format!("{host}:{port}"),
                    })
                    .unwrap_or_default();
                let kind = RowKind::Connection(server.id.clone());
                let id = connection_key(&server.id);
                let open = builder.push(id, 1, kind, &server.name, detail, true, production);
                if let Some(row) = builder.rows.last_mut() {
                    let summary = targets.get(&server.id);
                    row.look = Some((
                        server.engine,
                        summary.and_then(|summary| summary.icon.clone()),
                        summary.and_then(|summary| summary.color.clone()),
                    ));
                }
                if open {
                    let note = key(&["note", &server.id]);
                    match catalogs.get(&server.id) {
                        Some(snapshot) => builder.databases(server, snapshot),
                        None if !builder.filter.is_empty() => {}
                        None => {
                            let text = match (server.status, &server.last_error) {
                                (ServerStatusDto::Online, _) => "Leyendo catálogo…".to_owned(),
                                (_, Some(error)) => error.clone(),
                                _ => "Sin conexión".to_owned(),
                            };
                            builder.push(note, 2, RowKind::Note, text, "", false, production);
                        }
                    }
                }
                builder.prune(start, &server.name);
            }
        }
        builder.prune(group_start, label);
    }

    builder.rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::fixtures::shop;
    use arka_db_contract::catalog::{CatalogSnapshotDto, CatalogStateDto};
    use arka_db_contract::map::{ServerNodeDto, ServerStatusDto};
    use std::collections::{HashMap, HashSet};

    fn servers() -> Vec<ServerNodeDto> {
        vec![ServerNodeDto {
            id: "c1".to_owned(),
            name: "tienda".to_owned(),
            engine: EngineKindDto::Mysql,
            environment: EnvironmentDto::Prod,
            status: ServerStatusDto::Online,
            read_only: true,
            latency_ms: None,
            databases: vec![],
            last_error: None,
        }]
    }

    fn catalogs() -> HashMap<String, CatalogSnapshotDto> {
        HashMap::from([(
            "c1".to_owned(),
            CatalogSnapshotDto {
                connection: "c1".to_owned(),
                engine: EngineKindDto::Mysql,
                server_version: "8".to_owned(),
                databases: vec![shop()],
                refreshed_at_unix_ms: 0,
                state: CatalogStateDto::Fresh,
            },
        )])
    }

    fn orders() -> TableRef {
        TableRef {
            db: DbRef {
                connection: "c1".to_owned(),
                database: "shop".to_owned(),
            },
            schema: "main".to_owned(),
            table: "orders".to_owned(),
        }
    }

    fn labels(expanded: &HashSet<String>, filter: &str) -> Vec<String> {
        rows(&servers(), &HashMap::new(), &catalogs(), expanded, filter)
            .into_iter()
            .map(|row| row.label)
            .collect()
    }

    #[test]
    fn f_04_4_selecting_a_table_reveals_and_expands_it() {
        let expanded: HashSet<String> = reveal_keys(&orders(), EnvironmentDto::Prod)
            .into_iter()
            .collect();
        let labels = labels(&expanded, "");

        for expected in [
            "Prod",
            "tienda",
            "Bases de datos",
            "shop",
            "Tablas",
            "orders",
            "customer_id",
        ] {
            assert!(
                labels.iter().any(|label| label == expected),
                "falta {expected}"
            );
        }
    }

    #[test]
    fn f_03_2_collapsed_tree_only_shows_groups() {
        assert_eq!(labels(&HashSet::new(), ""), ["Prod"]);
    }

    #[test]
    fn f_03_2_filter_shows_matches_with_their_ancestors() {
        let labels = labels(&HashSet::new(), "audit");

        assert_eq!(
            labels,
            [
                "Prod",
                "tienda",
                "Bases de datos",
                "shop",
                "Tablas",
                "audit_log"
            ]
        );
    }

    #[test]
    fn f_03_2_sizes_are_short() {
        assert_eq!(format_size(16 * 1024), "16K");
        assert_eq!(format_size(1_782_579), "1,7M");
        assert_eq!(format_size(900), "900B");
    }
}
