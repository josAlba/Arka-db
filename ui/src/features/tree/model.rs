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
    /// Favorito de una fila de conexión.
    pub favorite: bool,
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

/// Grupo visible en la columna izquierda: el definido por la persona o, si no hay, el entorno.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub key: String,
    pub label: String,
}

/// Grupo de una conexión. Un `group` vacío o solo con espacios cuenta como ausente.
pub fn grouping(summary: Option<&ConnectionSummaryDto>, environment: EnvironmentDto) -> Group {
    let custom = summary
        .and_then(|summary| summary.group.as_deref())
        .map(str::trim)
        .filter(|group| !group.is_empty());
    match custom {
        Some(group) => Group {
            key: key(&["group", group]),
            label: group.to_owned(),
        },
        None => Group {
            key: group_key(environment),
            label: environment_label(environment).to_owned(),
        },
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
pub fn reveal_keys(table: &TableRef, group: &str) -> Vec<String> {
    let DbRef {
        connection,
        database,
    } = &table.db;
    vec![
        group.to_owned(),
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
            favorite: false,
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

/// Servidores de un grupo, ya ordenados: favoritos primero y luego por nombre.
struct GroupBlock<'a> {
    group: Group,
    members: Vec<&'a ServerNodeDto>,
}

fn blocks<'a>(
    servers: &'a [ServerNodeDto],
    targets: &HashMap<String, ConnectionSummaryDto>,
) -> Vec<GroupBlock<'a>> {
    const ENVIRONMENTS: [EnvironmentDto; 3] = [
        EnvironmentDto::Prod,
        EnvironmentDto::Staging,
        EnvironmentDto::Dev,
    ];

    let mut custom: std::collections::BTreeMap<String, (String, Vec<&ServerNodeDto>)> =
        std::collections::BTreeMap::new();
    let mut environments: [Vec<&ServerNodeDto>; 3] = [Vec::new(), Vec::new(), Vec::new()];

    for server in servers {
        let summary = targets.get(&server.id);
        let custom_group = summary
            .and_then(|summary| summary.group.as_deref())
            .map(str::trim)
            .filter(|group| !group.is_empty());
        match custom_group {
            Some(group) => {
                custom
                    .entry(group.to_lowercase())
                    .or_insert_with(|| (group.to_owned(), Vec::new()))
                    .1
                    .push(server);
            }
            None => {
                if let Some(index) = ENVIRONMENTS
                    .iter()
                    .position(|environment| *environment == server.environment)
                {
                    environments[index].push(server);
                }
            }
        }
    }

    let sort = |members: &mut Vec<&ServerNodeDto>| {
        members.sort_by_key(|server| {
            let summary = targets.get(&server.id);
            let favorite = summary.is_some_and(|summary| summary.favorite);
            // Favoritos primero; después, nombre sin distinguir mayúsculas.
            (!favorite, server.name.to_lowercase(), server.name.clone())
        });
    };

    let mut blocks: Vec<GroupBlock<'_>> = custom
        .into_iter()
        .map(|(_, (label, mut members))| {
            sort(&mut members);
            let group = Group {
                key: key(&["group", &label]),
                label,
            };
            GroupBlock { group, members }
        })
        .collect();

    for (index, mut members) in environments.into_iter().enumerate() {
        if members.is_empty() {
            continue;
        }
        sort(&mut members);
        blocks.push(GroupBlock {
            group: grouping(None, ENVIRONMENTS[index]),
            members,
        });
    }

    blocks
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

    for block in blocks(servers, targets) {
        let group_start = builder.rows.len();
        let label = block.group.label.clone();
        if builder.push(
            block.group.key.clone(),
            0,
            RowKind::Group,
            label.clone(),
            "",
            true,
            false,
        ) {
            for server in block.members {
                let summary = targets.get(&server.id);
                let production = server.environment == EnvironmentDto::Prod;
                let start = builder.rows.len();
                let detail = summary
                    .map(|summary| match &summary.target {
                        ConnectionTargetDto::Sqlite { path } => path.clone(),
                        ConnectionTargetDto::Server { host, port, .. } => format!("{host}:{port}"),
                    })
                    .unwrap_or_default();
                let kind = RowKind::Connection(server.id.clone());
                let id = connection_key(&server.id);
                let open = builder.push(id, 1, kind, &server.name, detail, true, production);
                if let Some(row) = builder.rows.last_mut() {
                    row.look = Some((
                        server.engine,
                        summary.and_then(|summary| summary.icon.clone()),
                        summary.and_then(|summary| summary.color.clone()),
                    ));
                    row.favorite = summary.is_some_and(|summary| summary.favorite);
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
        builder.prune(group_start, &label);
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
        let group = group_key(EnvironmentDto::Prod);
        let expanded: HashSet<String> = reveal_keys(&orders(), &group).into_iter().collect();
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

    fn connection(
        id: &str,
        name: &str,
        environment: EnvironmentDto,
        group: Option<&str>,
        favorite: bool,
    ) -> (ServerNodeDto, ConnectionSummaryDto) {
        let server = ServerNodeDto {
            id: id.to_owned(),
            name: name.to_owned(),
            engine: EngineKindDto::Postgres,
            environment,
            status: ServerStatusDto::Online,
            read_only: false,
            latency_ms: None,
            databases: vec![],
            last_error: None,
        };
        let summary = ConnectionSummaryDto {
            id: id.to_owned(),
            name: name.to_owned(),
            engine: EngineKindDto::Postgres,
            environment,
            read_only: false,
            target: ConnectionTargetDto::Server {
                host: "db.local".to_owned(),
                port: 5432,
                database: None,
            },
            color: None,
            icon: None,
            group: group.map(str::to_owned),
            favorite,
        };
        (server, summary)
    }

    fn tree(
        connections: Vec<(ServerNodeDto, ConnectionSummaryDto)>,
        expanded: &HashSet<String>,
    ) -> Vec<Row> {
        let (servers, targets): (Vec<_>, HashMap<_, _>) = connections
            .into_iter()
            .map(|(server, summary)| (server, (summary.id.clone(), summary)))
            .unzip();
        rows(&servers, &targets, &HashMap::new(), expanded, "")
    }

    #[test]
    fn f_01_1_groups_by_custom_group_and_falls_back_to_environment() {
        let connections = vec![
            connection("c1", "tienda", EnvironmentDto::Prod, Some("Equipo"), false),
            connection("c2", "blog", EnvironmentDto::Dev, None, false),
        ];
        let collapsed = tree(connections.clone(), &HashSet::new());
        let labels: Vec<_> = collapsed.iter().map(|row| row.label.as_str()).collect();
        assert_eq!(labels, ["Equipo", "Dev"]);

        // El grupo personalizado usa su propia clave, no la del entorno.
        assert_eq!(collapsed[0].key, key(&["group", "Equipo"]));
        assert_eq!(collapsed[1].key, group_key(EnvironmentDto::Dev));
        assert_eq!(collapsed[0].kind, RowKind::Group);

        let expanded: HashSet<String> = [collapsed[0].key.clone(), collapsed[1].key.clone()]
            .into_iter()
            .collect();
        let labels: Vec<_> = tree(connections, &expanded)
            .into_iter()
            .map(|row| row.label)
            .collect();
        assert_eq!(labels, ["Equipo", "tienda", "Dev", "blog"]);
    }

    #[test]
    fn f_01_1_favorites_come_first_within_a_group() {
        let connections = vec![
            connection("c1", "zeta", EnvironmentDto::Dev, None, true),
            connection("c2", "alfa", EnvironmentDto::Dev, None, false),
            connection("c3", "beta", EnvironmentDto::Dev, None, true),
        ];
        let expanded: HashSet<String> = [group_key(EnvironmentDto::Dev)].into_iter().collect();
        let labels: Vec<_> = tree(connections, &expanded)
            .into_iter()
            .filter(|row| matches!(row.kind, RowKind::Connection(_)))
            .map(|row| row.label)
            .collect();

        // Favoritos (beta, zeta) antes que el resto, y dentro de cada bloque por nombre.
        assert_eq!(labels, ["beta", "zeta", "alfa"]);
    }
}
