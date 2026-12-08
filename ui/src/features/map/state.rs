// SPDX-License-Identifier: GPL-3.0-or-later

//! Estado compartido entre la columna, el mapa y el grafo: nunca se desincronizan.

use std::collections::{HashMap, HashSet};

use arka_db_contract::catalog::CatalogSnapshotDto;
use arka_db_contract::connection::{ConnectionSummaryDto, EnvironmentDto};
use arka_db_contract::map::ServerMapDto;
use leptos::prelude::*;

use crate::features::tree::model::{self, DbRef, TableRef};
use crate::ipc;

/// Diálogo abierto sobre la pantalla principal.
#[derive(Debug, Clone, PartialEq)]
pub enum Dialog {
    New,
    /// Cambiar color e icono de una conexión (editor rápido del mapa).
    Appearance(String),
    /// Editar todos los datos de una conexión (formulario completo).
    Edit(String),
}

#[derive(Debug, Clone, Copy)]
pub struct Workspace {
    pub dialog: RwSignal<Option<Dialog>>,
    pub map: RwSignal<Option<ServerMapDto>>,
    pub targets: RwSignal<HashMap<String, ConnectionSummaryDto>>,
    pub catalogs: RwSignal<HashMap<String, CatalogSnapshotDto>>,
    /// Conexiones cuya introspección se está refrescando ahora mismo.
    pub refreshing: RwSignal<HashSet<String>>,
    pub expanded: RwSignal<HashSet<String>>,
    pub error: RwSignal<Option<String>>,
    /// Base abierta en el grafo; `None` es el mapa de inicio.
    pub open: RwSignal<Option<DbRef>>,
    pub selected: RwSignal<Option<TableRef>>,
    /// Punto (en % del lienzo) hacia el que se hace el zoom.
    pub origin: RwSignal<(f64, f64)>,
    loading: StoredValue<HashSet<String>>,
}

impl Workspace {
    pub fn new() -> Self {
        Self {
            dialog: RwSignal::new(None),
            map: RwSignal::new(None),
            targets: RwSignal::new(HashMap::new()),
            catalogs: RwSignal::new(HashMap::new()),
            refreshing: RwSignal::new(HashSet::new()),
            expanded: RwSignal::new(HashSet::new()),
            error: RwSignal::new(None),
            open: RwSignal::new(None),
            selected: RwSignal::new(None),
            origin: RwSignal::new((50.0, 50.0)),
            loading: StoredValue::new(HashSet::new()),
        }
    }

    pub fn refresh(self) {
        if !ipc::is_tauri() {
            return;
        }
        wasm_bindgen_futures::spawn_local(async move {
            if let Ok(list) = ipc::list_connections().await {
                self.targets.set(
                    list.into_iter()
                        .map(|item| (item.id.clone(), item))
                        .collect(),
                );
            }
            match ipc::server_map().await {
                Ok(map) => {
                    self.error.set(None);
                    let targets = self.targets.get_untracked();
                    self.expanded.update(|expanded| {
                        expanded.extend(map.servers.iter().map(|server| {
                            model::grouping(targets.get(&server.id), server.environment).key
                        }));
                    });
                    self.map.set(Some(map));
                }
                Err(error) => self.error.set(Some(error.message().to_owned())),
            }
        });
    }

    pub fn load_catalog(self, connection: String) {
        let cached = self
            .catalogs
            .with_untracked(|catalogs| catalogs.contains_key(&connection));
        if cached || self.loading.with_value(|set| set.contains(&connection)) {
            return;
        }
        self.loading.update_value(|set| {
            set.insert(connection.clone());
        });
        wasm_bindgen_futures::spawn_local(async move {
            match ipc::catalog(connection.clone()).await {
                Ok(snapshot) => self.catalogs.update(|catalogs| {
                    catalogs.insert(connection.clone(), snapshot);
                }),
                Err(error) => self.error.set(Some(error.message().to_owned())),
            }
            self.loading.update_value(|set| {
                set.remove(&connection);
            });
        });
    }

    /// `true` mientras hay una introspección en curso para esta conexión.
    pub fn is_refreshing(&self, connection: &str) -> bool {
        self.refreshing.with(|set| set.contains(connection))
    }

    /// Refresca el catálogo saltándose la caché; ignora clics repetidos mientras ya está en curso.
    pub fn refresh_catalog(self, connection: String) {
        let refreshing = self
            .refreshing
            .with_untracked(|set| set.contains(&connection));
        if refreshing || !ipc::is_tauri() {
            return;
        }
        self.refreshing.update(|set| {
            set.insert(connection.clone());
        });
        wasm_bindgen_futures::spawn_local(async move {
            match ipc::refresh_catalog(connection.clone()).await {
                Ok(snapshot) => {
                    self.catalogs.update(|catalogs| {
                        catalogs.insert(connection.clone(), snapshot);
                    });
                    self.error.set(None);
                }
                Err(error) => self.error.set(Some(error.message().to_owned())),
            }
            self.loading.update_value(|set| {
                set.remove(&connection);
            });
            self.refreshing.update(|set| {
                set.remove(&connection);
            });
        });
    }

    fn environment(self, connection: &str) -> EnvironmentDto {
        self.map
            .with_untracked(|map| {
                map.as_ref()?
                    .servers
                    .iter()
                    .find(|server| server.id == connection)
                    .map(|server| server.environment)
            })
            .unwrap_or(EnvironmentDto::Dev)
    }

    pub fn enter(self, db: DbRef) {
        self.load_catalog(db.connection.clone());
        if self.open.get_untracked().as_ref() != Some(&db) {
            self.selected.set(None);
            self.open.set(Some(db));
        }
    }

    pub fn leave(self) {
        self.selected.set(None);
        self.open.set(None);
    }

    /// Abre el formulario completo de edición para una conexión guardada.
    pub fn edit(self, connection: String) {
        self.dialog.set(Some(Dialog::Edit(connection)));
    }

    /// Selecciona una tabla en el grafo y la expande en la columna.
    pub fn select(self, table: TableRef) {
        let environment = self.environment(&table.db.connection);
        let group = self.targets.with_untracked(|targets| {
            model::grouping(targets.get(&table.db.connection), environment).key
        });
        self.enter(table.db.clone());
        self.expanded
            .update(|expanded| expanded.extend(model::reveal_keys(&table, &group)));
        self.selected.set(Some(table));
    }
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new()
    }
}
