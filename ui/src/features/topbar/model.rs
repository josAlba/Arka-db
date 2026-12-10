// SPDX-License-Identifier: GPL-3.0-or-later

//! Búsqueda global y avisos de la barra superior, calculados sobre lo ya cargado.

use std::collections::{HashMap, HashSet};

use arka_db_contract::catalog::CatalogSnapshotDto;
use arka_db_contract::map::{ServerNodeDto, ServerStatusDto};

use crate::features::tree::model::{DbRef, TableRef};
use crate::i18n::t;

const MAX_HITS: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Connection(String),
    Database(DbRef),
    Table(TableRef),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub target: Target,
    pub label: String,
    /// Dónde está: «Tienda · app».
    pub detail: String,
}

/// Conexiones, bases y tablas cuyo nombre contiene el texto; primero las que empiezan por él.
pub fn search(
    servers: &[ServerNodeDto],
    catalogs: &HashMap<String, CatalogSnapshotDto>,
    query: &str,
) -> Vec<Hit> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let matches = |name: &str| name.to_lowercase().contains(&needle);
    let mut hits = Vec::new();

    for server in servers {
        if matches(&server.name) {
            hits.push(Hit {
                target: Target::Connection(server.id.clone()),
                label: server.name.clone(),
                detail: t("topbar.hit.connection").to_owned(),
            });
        }
        let db = |database: &str| DbRef {
            connection: server.id.clone(),
            database: database.to_owned(),
        };
        for database in &server.databases {
            if matches(&database.name) {
                hits.push(Hit {
                    target: Target::Database(db(&database.name)),
                    label: database.name.clone(),
                    detail: server.name.clone(),
                });
            }
        }
        let Some(catalog) = catalogs.get(&server.id) else {
            continue;
        };
        for database in &catalog.databases {
            for schema in &database.schemas {
                for table in schema.tables.iter().filter(|table| matches(&table.name)) {
                    hits.push(Hit {
                        target: Target::Table(TableRef {
                            db: db(&database.name),
                            schema: schema.name.clone(),
                            table: table.name.clone(),
                        }),
                        label: table.name.clone(),
                        detail: format!("{} · {}", server.name, database.name),
                    });
                }
            }
        }
    }

    // Orden estable: primero lo que empieza por el texto.
    hits.sort_by_key(|hit| !hit.label.to_lowercase().starts_with(&needle));
    hits.truncate(MAX_HITS);
    hits
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub connection: String,
    pub title: String,
    pub detail: String,
}

/// Un aviso por conexión que no responde.
pub fn notices(servers: &[ServerNodeDto]) -> Vec<Notice> {
    servers
        .iter()
        .filter(|server| server.status != ServerStatusDto::Online)
        .map(|server| Notice {
            connection: server.id.clone(),
            title: server.name.clone(),
            detail: server
                .last_error
                .as_deref()
                .map(crate::features::map::sky::display_error)
                .unwrap_or_else(|| t("topbar.no_response").to_owned()),
        })
        .collect()
}

/// Clave estable de un aviso para recordar que ya se leyó. Incluye el detalle para que un
/// error distinto en la misma conexión vuelva a aparecer como nuevo.
pub fn notice_key(notice: &Notice) -> String {
    format!("{}\u{1f}{}", notice.connection, notice.detail)
}

/// Avisos que aún no se han leído, conservando el orden del mapa.
pub fn unread(notices: &[Notice], read: &HashSet<String>) -> Vec<Notice> {
    notices
        .iter()
        .filter(|notice| !read.contains(&notice_key(notice)))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use arka_db_contract::catalog::CatalogStateDto;
    use arka_db_contract::connection::{EngineKindDto, EnvironmentDto};
    use arka_db_contract::map::{DatabaseNodeDto, DatabaseStatusDto};

    use super::*;
    use crate::features::fixtures::shop;

    fn server(id: &str, name: &str, status: ServerStatusDto) -> ServerNodeDto {
        ServerNodeDto {
            id: id.to_owned(),
            name: name.to_owned(),
            engine: EngineKindDto::Sqlite,
            environment: EnvironmentDto::Dev,
            status,
            read_only: false,
            latency_ms: None,
            databases: vec![DatabaseNodeDto {
                name: "shop".to_owned(),
                tables: 6,
                views: 0,
                status: DatabaseStatusDto::Online,
            }],
            last_error: (status != ServerStatusDto::Online).then(|| "No responde".to_owned()),
        }
    }

    fn catalogs() -> HashMap<String, CatalogSnapshotDto> {
        HashMap::from([(
            "c1".to_owned(),
            CatalogSnapshotDto {
                connection: "c1".to_owned(),
                engine: EngineKindDto::Sqlite,
                server_version: "3".to_owned(),
                databases: vec![shop()],
                refreshed_at_unix_ms: 0,
                state: CatalogStateDto::Fresh,
            },
        )])
    }

    #[test]
    fn f_11_search_finds_connections_databases_and_tables() {
        let servers = [server("c1", "Tienda", ServerStatusDto::Online)];

        let hits = search(&servers, &catalogs(), " ORDER ");
        let labels: Vec<&str> = hits.iter().map(|hit| hit.label.as_str()).collect();
        assert_eq!(labels, ["orders", "order_products"]);
        assert_eq!(hits[0].detail, "Tienda · shop");

        let hits = search(&servers, &catalogs(), "tien");
        assert_eq!(hits[0].target, Target::Connection("c1".to_owned()));
        let hits = search(&servers, &catalogs(), "shop");
        assert!(matches!(hits[0].target, Target::Database(_)));
        assert!(search(&servers, &catalogs(), "  ").is_empty());
    }

    #[test]
    fn f_11_search_puts_prefix_matches_first_and_stays_short() {
        let servers: Vec<ServerNodeDto> = (0..20)
            .map(|i| {
                server(
                    &format!("s{i}"),
                    &format!("mi api {i}"),
                    ServerStatusDto::Online,
                )
            })
            .chain([server("z", "api", ServerStatusDto::Online)])
            .collect();

        let hits = search(&servers, &HashMap::new(), "api");

        assert_eq!(hits.len(), MAX_HITS);
        assert_eq!(hits[0].label, "api");
    }

    #[test]
    fn f_03_4_notices_list_the_connections_that_fail() {
        let servers = [
            server("c1", "Tienda", ServerStatusDto::Online),
            server("c2", "Rota", ServerStatusDto::Error),
        ];

        let notices = notices(&servers);

        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].connection, "c2");
        assert_eq!(notices[0].title, "Rota");
        assert_eq!(notices[0].detail, "No responde");
    }

    #[test]
    fn f_03_4_notices_can_be_marked_as_read() {
        let servers = [
            server("c1", "Tienda", ServerStatusDto::Online),
            server("c2", "Rota", ServerStatusDto::Error),
        ];
        let all = notices(&servers);
        let key = notice_key(&all[0]);

        assert_eq!(unread(&all, &HashSet::new()).len(), 1);
        assert!(unread(&all, &HashSet::from([key])).is_empty());

        let mut read = HashSet::from([notice_key(&all[0])]);
        let mut changed = all[0].clone();
        changed.detail = "Otro fallo".to_owned();
        assert_eq!(unread(&[changed], &read).len(), 1);
        read.clear();
        assert_eq!(unread(&all, &read).len(), 1);
    }
}
