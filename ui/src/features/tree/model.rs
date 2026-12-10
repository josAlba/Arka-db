// SPDX-License-Identifier: GPL-3.0-or-later

//! Árbol de la columna izquierda: entorno → conexión → bases → tablas → columnas.

use std::collections::{HashMap, HashSet};

use arka_db_contract::catalog::{CatalogSnapshotDto, TableDto, TableKindDto};
use arka_db_contract::connection::{
    ConnectionSummaryDto, ConnectionTargetDto, EngineKindDto, EnvironmentDto,
};
use arka_db_contract::map::{ServerNodeDto, ServerStatusDto};

use crate::features::map::plate::server_code;
use crate::i18n::t;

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
    /// Porcentaje 0..=100 frente a la tabla mayor de su carpeta (F-03.2).
    pub size_percent: Option<u8>,
    pub expandable: bool,
    pub expanded: bool,
    pub production: bool,
    /// Política efectiva de solo lectura de una fila de conexión.
    pub read_only: bool,
    /// Motor, icono y color de una fila de conexión.
    pub look: Option<(EngineKindDto, Option<String>, Option<String>)>,
    /// Favorito de una fila de conexión.
    pub favorite: bool,
    /// Código estable `S-xx` de una fila de conexión; el mismo que su placa en el mapa.
    pub code: Option<String>,
    /// Estado de una fila de conexión (nunca solo por color: la vista añade forma y texto).
    pub status: Option<RowStatus>,
}

/// Estado de un servidor tal y como lo pinta la columna.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RowStatus {
    Online,
    Error,
    Offline,
}

impl From<ServerStatusDto> for RowStatus {
    fn from(status: ServerStatusDto) -> Self {
        match status {
            ServerStatusDto::Online => Self::Online,
            ServerStatusDto::Error => Self::Error,
            ServerStatusDto::Offline => Self::Offline,
        }
    }
}

impl RowStatus {
    /// Texto del estado; acompaña siempre a la marca visual.
    pub fn label(self) -> &'static str {
        match self {
            Self::Online => t("map.status.online"),
            Self::Error => t("map.status.error"),
            Self::Offline => t("map.status.offline"),
        }
    }

    /// Clase CSS que da forma (no solo color) a la marca de estado.
    pub fn class(self) -> &'static str {
        match self {
            Self::Online => "online",
            Self::Error => "error",
            Self::Offline => "offline",
        }
    }
}

fn key(parts: &[&str]) -> String {
    parts.join(&SEP.to_string())
}

/// Etiqueta por defecto de cada entorno, en mayúsculas como insignia.
pub fn environment_label(environment: EnvironmentDto) -> &'static str {
    match environment {
        EnvironmentDto::Prod => "PRODUCTION",
        EnvironmentDto::Staging => "STAGING",
        EnvironmentDto::Test => "TEST",
        EnvironmentDto::Dev => "DEVELOPMENT",
    }
}

/// Etiqueta visible: la personalizada si existe y no está vacía; si no, la del entorno.
pub fn display_environment_label(environment: EnvironmentDto, custom: Option<&str>) -> String {
    custom
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| environment_label(environment).to_owned())
}

/// Etiqueta visible de un resumen de conexión, con su etiqueta personalizada.
pub fn summary_environment_label(summary: &ConnectionSummaryDto) -> String {
    display_environment_label(summary.environment, summary.environment_label.as_deref())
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
        None => {
            let label = summary
                .map(summary_environment_label)
                .unwrap_or_else(|| environment_label(environment).to_owned());
            Group {
                key: key(&["env", &label]),
                label,
            }
        }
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
        let text = format!("{value:.1}{unit}");
        crate::i18n::decimal_separator(&text)
    }
}

/// Porcentaje 0..=100 que ocupa una tabla frente a la mayor de su carpeta. Las tablas con
/// tamaño conocido pero diminuto conservan al menos un 1 % para que la barra sea visible.
pub fn size_percent(size: Option<u64>, largest: u64) -> Option<u8> {
    let size = size?;
    if largest == 0 {
        return None;
    }
    let ratio = (size as f64 / largest as f64).clamp(0.0, 1.0);
    let percent = (ratio * 100.0).round() as u8;
    Some(if size == 0 { 0 } else { percent.max(1) })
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
            size_percent: None,
            expandable,
            expanded,
            production,
            read_only: false,
            look: None,
            favorite: false,
            code: None,
            status: None,
        });
        expanded
    }

    /// Descarta un contenedor filtrado que no ha aportado ninguna coincidencia.
    fn prune(&mut self, start: usize, label: &str) {
        if !self.filter.is_empty() && self.rows.len() == start + 1 && !self.matches(label) {
            self.rows.truncate(start);
        }
    }

    fn table(
        &mut self,
        reference: TableRef,
        table: &TableDto,
        label: String,
        production: bool,
        largest: u64,
    ) {
        if !self.filter.is_empty() && !self.matches(&table.name) {
            return;
        }
        let kind = match table.kind {
            TableKindDto::Table => RowKind::Table(reference.clone()),
            TableKindDto::View => RowKind::View(reference.clone()),
        };
        let open = self.push(table_key(&reference), 5, kind, label, "", true, production);
        if let Some(size) = table.size_bytes {
            if let Some(row) = self.rows.last_mut() {
                row.size = Some(format_size(size));
                row.size_percent = size_percent(Some(size), largest);
            }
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
            t("tree.databases"),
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
                    ("tables", t("tree.tables"), TableKindDto::Table),
                    ("views", t("tree.views"), TableKindDto::View),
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
                    let largest = tables
                        .iter()
                        .filter_map(|(_, table)| table.size_bytes)
                        .max()
                        .unwrap_or(0);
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
                            self.table(reference, table, label, production, largest);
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
    const ENVIRONMENTS: [EnvironmentDto; 4] = [
        EnvironmentDto::Prod,
        EnvironmentDto::Staging,
        EnvironmentDto::Test,
        EnvironmentDto::Dev,
    ];

    let mut custom: std::collections::BTreeMap<String, (String, Vec<&ServerNodeDto>)> =
        std::collections::BTreeMap::new();
    // Clave = grupo visible (entorno + etiqueta), para que una etiqueta personalizada agrupe aparte.
    let mut environments: std::collections::BTreeMap<String, (Group, Vec<&ServerNodeDto>)> =
        std::collections::BTreeMap::new();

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
                let group = grouping(summary, server.environment);
                environments
                    .entry(group.key.clone())
                    .or_insert_with(|| (group, Vec::new()))
                    .1
                    .push(server);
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

    // Los grupos de entorno conservan el orden canónico y, dentro de él, el label mostrado.
    let mut environment_blocks: Vec<GroupBlock<'_>> = environments
        .into_values()
        .map(|(group, mut members)| {
            sort(&mut members);
            GroupBlock { group, members }
        })
        .collect();
    environment_blocks.sort_by_key(|block| {
        let environment = block
            .members
            .first()
            .map(|server| server.environment)
            .unwrap_or(EnvironmentDto::Dev);
        let index = ENVIRONMENTS
            .iter()
            .position(|candidate| *candidate == environment)
            .unwrap_or(usize::MAX);
        (index, block.group.label.to_lowercase())
    });
    blocks.extend(environment_blocks);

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

    // El código sigue el orden del mapa, no el de la columna: así coincide con la placa.
    let codes: HashMap<&str, String> = servers
        .iter()
        .enumerate()
        .map(|(index, server)| (server.id.as_str(), server_code(index)))
        .collect();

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
                    row.code = codes.get(server.id.as_str()).cloned();
                    row.status = Some(server.status.into());
                    row.read_only = summary
                        .map(|summary| summary.read_only)
                        .unwrap_or(server.read_only);
                }
                if open {
                    let note = key(&["note", &server.id]);
                    match catalogs.get(&server.id) {
                        Some(snapshot) => builder.databases(server, snapshot),
                        None if !builder.filter.is_empty() => {}
                        None => {
                            let text = match (server.status, &server.last_error) {
                                (ServerStatusDto::Online, _) => {
                                    crate::features::map::sky::reading_catalog().to_owned()
                                }
                                (_, Some(error)) => crate::features::map::sky::display_error(error),
                                _ => t("map.status.offline").to_owned(),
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
            "PRODUCTION",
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
        assert_eq!(labels(&HashSet::new(), ""), ["PRODUCTION"]);
    }

    #[test]
    fn f_03_2_filter_shows_matches_with_their_ancestors() {
        let labels = labels(&HashSet::new(), "audit");

        assert_eq!(
            labels,
            [
                "PRODUCTION",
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

    #[test]
    fn f_03_2_size_bar_is_relative_to_the_largest_table() {
        assert_eq!(size_percent(Some(1_000), 1_000), Some(100));
        assert_eq!(size_percent(Some(500), 1_000), Some(50));
        assert_eq!(size_percent(Some(1), 1_000), Some(1));
        assert_eq!(size_percent(Some(0), 1_000), Some(0));
        assert_eq!(size_percent(None, 1_000), None);
        assert_eq!(size_percent(Some(10), 0), None);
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
            environment_label: None,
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
        assert_eq!(labels, ["Equipo", "DEVELOPMENT"]);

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
        assert_eq!(labels, ["Equipo", "tienda", "DEVELOPMENT", "blog"]);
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

    #[test]
    fn f_01_3_environment_labels_have_defaults_and_accept_a_custom_badge() {
        assert_eq!(environment_label(EnvironmentDto::Dev), "DEVELOPMENT");
        assert_eq!(environment_label(EnvironmentDto::Test), "TEST");
        assert_eq!(environment_label(EnvironmentDto::Staging), "STAGING");
        assert_eq!(environment_label(EnvironmentDto::Prod), "PRODUCTION");

        assert_eq!(
            display_environment_label(EnvironmentDto::Dev, None),
            "DEVELOPMENT"
        );
        assert_eq!(
            display_environment_label(EnvironmentDto::Staging, Some("  QA  ")),
            "QA"
        );
        assert_eq!(
            display_environment_label(EnvironmentDto::Prod, Some("   ")),
            "PRODUCTION"
        );
    }

    #[test]
    fn f_01_3_custom_environment_labels_group_separately_from_the_default() {
        let mut labeled = connection("c1", "pre", EnvironmentDto::Dev, None, false);
        labeled.1.environment_label = Some("Preproducción".to_owned());
        let connections = vec![
            labeled,
            connection("c2", "blog", EnvironmentDto::Dev, None, false),
        ];

        let collapsed = tree(connections.clone(), &HashSet::new());
        let labels: Vec<_> = collapsed.iter().map(|row| row.label.as_str()).collect();
        assert_eq!(labels, ["DEVELOPMENT", "Preproducción"]);
        assert_eq!(collapsed[1].key, key(&["env", "Preproducción"]));

        let expanded: HashSet<String> = collapsed.iter().map(|row| row.key.clone()).collect();
        let labels: Vec<_> = tree(connections, &expanded)
            .into_iter()
            .map(|row| row.label)
            .collect();
        assert_eq!(labels, ["DEVELOPMENT", "blog", "Preproducción", "pre"]);
    }

    #[test]
    fn f_01_3_test_environment_is_grouped_and_shows_its_row_lock() {
        let (mut server, mut summary) = connection("c1", "qa", EnvironmentDto::Test, None, false);
        summary.read_only = true;
        server.read_only = true;
        let connections = vec![(server, summary)];

        let collapsed = tree(connections.clone(), &HashSet::new());
        assert_eq!(collapsed[0].label, "TEST");
        assert_eq!(collapsed[0].key, group_key(EnvironmentDto::Test));

        let expanded: HashSet<String> = [collapsed[0].key.clone()].into_iter().collect();
        let rows = tree(connections, &expanded);
        let row = rows
            .iter()
            .find(|row| matches!(row.kind, RowKind::Connection(_)))
            .expect("fila de conexión");
        assert!(row.read_only);
        assert!(!row.production);
    }

    /// F-03.2: la fila de conexión lleva el mismo código `S-xx` que su placa (orden del
    /// mapa, no de la columna) y su estado, que la vista pinta con forma y texto.
    #[test]
    fn f_03_2_connection_rows_carry_the_map_code_and_status() {
        let (mut down, down_summary) = connection("c1", "zeta", EnvironmentDto::Dev, None, false);
        down.status = ServerStatusDto::Offline;
        let connections = vec![
            (down, down_summary),
            connection("c2", "alfa", EnvironmentDto::Dev, None, false),
        ];
        let expanded: HashSet<String> = [group_key(EnvironmentDto::Dev)].into_iter().collect();
        let rows: Vec<_> = tree(connections, &expanded)
            .into_iter()
            .filter(|row| matches!(row.kind, RowKind::Connection(_)))
            .collect();

        // La columna ordena por nombre (alfa, zeta) pero el código es el del mapa.
        assert_eq!(rows[0].label, "alfa");
        assert_eq!(rows[0].code.as_deref(), Some("S-02"));
        assert_eq!(rows[0].status, Some(RowStatus::Online));
        assert_eq!(rows[1].code.as_deref(), Some("S-01"));
        assert_eq!(rows[1].status, Some(RowStatus::Offline));
        assert_eq!(RowStatus::Offline.label(), "Sin conexión");
    }
}
