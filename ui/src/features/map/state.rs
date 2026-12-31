// SPDX-License-Identifier: GPL-3.0-or-later

//! Estado compartido entre la columna, el mapa y el grafo: nunca se desincronizan.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use arka_db_contract::catalog::CatalogSnapshotDto;
use arka_db_contract::connection::{ConnectionSummaryDto, EngineKindDto, EnvironmentDto};
use arka_db_contract::map::{ServerMapDto, ServerNodeDto, ServerStatusDto};
use arka_db_contract::schema::SchemaGraphDto;
use leptos::prelude::*;

use crate::features::tree::model::{self, DbRef, TableRef};
use crate::i18n::t;
use crate::ipc;

/// Ubicación del panel de consulta dentro del espacio de trabajo (F-06).
///
/// El panel no se remonta al cambiar de sitio: solo cambia el contenedor y su clase.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum QueryPlacement {
    /// Columna a la derecha del mapa (disposición histórica).
    #[default]
    Right,
    /// Franja horizontal encima del mapa y del grafo.
    Top,
    /// Maximizada: ocupa todo el centro (el stage) y deja visible la columna izquierda.
    Center,
}

impl QueryPlacement {
    /// Ubicaciones acopladas que ofrece el conmutador; `Center` va en su propio botón.
    pub const ALL: [Self; 2] = [Self::Right, Self::Top];

    /// Clave i18n del botón que acopla el panel en esta ubicación.
    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Right => "query.placement.right",
            Self::Top => "query.placement.top",
            Self::Center => "query.placement.center",
        }
    }

    /// Clave estable para recordar la ubicación entre sesiones.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Right => "right",
            Self::Top => "top",
            Self::Center => "center",
        }
    }

    /// Ubicación guardada; lo desconocido vuelve a la de por defecto.
    pub fn from_key(key: &str) -> Self {
        match key {
            "top" => Self::Top,
            "center" => Self::Center,
            _ => Self::Right,
        }
    }

    pub const fn is_center(self) -> bool {
        matches!(self, Self::Center)
    }

    /// Maximizar/restaurar (Ctrl/⌘+Mayús+M): desde un acople va al centro recordando el
    /// acople; desde el centro vuelve al acople recordado. Devuelve `(nueva, recordada)`.
    pub const fn maximize_toggle(self, docked: Self) -> (Self, Self) {
        match self {
            Self::Center => (
                match docked {
                    Self::Center => Self::Right,
                    other => other,
                },
                docked,
            ),
            other => (Self::Center, other),
        }
    }

    pub const fn is_top(self) -> bool {
        matches!(self, Self::Top)
    }

    /// La otra ubicación disponible; base de los atajos y de los tests.
    pub const fn toggle(self) -> Self {
        match self {
            Self::Right => Self::Top,
            Self::Top | Self::Center => Self::Right,
        }
    }
}

/// Clave i18n del botón que oculta o muestra la columna izquierda.
pub const fn sidebar_label_key(open: bool) -> &'static str {
    if open {
        "topbar.sidebar_hide"
    } else {
        "topbar.sidebar_show"
    }
}

/// Diálogo abierto sobre la pantalla principal.
#[derive(Debug, Clone, PartialEq)]
pub enum Dialog {
    New,
    /// Cambiar color e icono de una conexión (editor rápido del mapa).
    Appearance(String),
    /// Editar todos los datos de una conexión (formulario completo).
    Edit(String),
    /// Copias de seguridad y restauración de una conexión (F-18).
    Backup(String),
    /// Confirmar el borrado de una conexión guardada (F-01.3).
    Delete(String),
}

/// SQL pendiente de llegar al editor y para dónde es. Lo que no se sabe (`None`) no filtra: el
/// historial guarda la conexión, pero no la base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingSql {
    pub connection: Option<String>,
    pub database: Option<String>,
    pub sql: String,
}

impl PendingSql {
    fn is_for(&self, db: &DbRef) -> bool {
        self.connection
            .as_ref()
            .is_none_or(|it| *it == db.connection)
            && self.database.as_ref().is_none_or(|it| *it == db.database)
    }
}

/// Navegación que perdería ediciones de datos sin aplicar; espera a que la persona decida.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Leaving {
    Enter(DbRef),
    Select(TableRef),
    Deselect,
    Map,
    CloseData,
}

/// Grupos que aparecen por primera vez: solo esos se despliegan solos. Uno ya conocido y plegado
/// sigue plegado al refrescar.
fn unseen_groups(known: &HashSet<String>, current: HashSet<String>) -> HashSet<String> {
    current
        .into_iter()
        .filter(|group| !known.contains(group))
        .collect()
}

#[derive(Debug, Clone, Copy)]
pub struct Workspace {
    pub dialog: RwSignal<Option<Dialog>>,
    pub map: RwSignal<Option<ServerMapDto>>,
    pub targets: RwSignal<HashMap<String, ConnectionSummaryDto>>,
    pub catalogs: RwSignal<HashMap<String, CatalogSnapshotDto>>,
    /// Grafo ER ya calculado por el núcleo para cada base abierta.
    pub graphs: RwSignal<HashMap<DbRef, Arc<SchemaGraphDto>>>,
    /// Último error al leer el grafo, por base; el grafo cacheado no se descarta.
    pub graph_errors: RwSignal<HashMap<DbRef, String>>,
    /// Conexiones cuya introspección se está refrescando ahora mismo.
    pub refreshing: RwSignal<HashSet<String>>,
    pub expanded: RwSignal<HashSet<String>>,
    pub error: RwSignal<Option<String>>,
    /// Base abierta en el grafo; `None` es el mapa de inicio.
    pub open: RwSignal<Option<DbRef>>,
    /// Columna izquierda visible. Al ocultarla no se desmonta el árbol: conserva scroll,
    /// expansión y selección.
    pub sidebar_open: RwSignal<bool>,
    /// Diálogo de salud y consultas del motor (F-15.1/F-15.2).
    pub health_open: RwSignal<bool>,
    /// Historial, consultas guardadas y auditoría (F-11.1/F-11.2/F-11.3).
    pub history_open: RwSignal<bool>,
    /// Panel del asesor de optimización (F-21).
    pub optimize_open: RwSignal<bool>,
    /// SQL que «Abrir en el editor» deja pendiente; lo consume el panel de su base.
    pub editor_sql: RwSignal<Option<PendingSql>>,
    /// SQL visible ahora en el editor; el panel lo escribe en cada edición y lo vacía al
    /// desmontarse. Lo lee «Guardar consulta actual» (#70).
    pub current_sql: RwSignal<String>,
    /// Ubicación del panel de consulta (derecha o arriba); no remonta el panel.
    pub query_placement: RwSignal<QueryPlacement>,
    /// El panel de consulta está visible dentro de la base abierta (F-06).
    pub query_visible: RwSignal<bool>,
    /// Último acople lateral o superior, al que vuelve «Restaurar» desde el centro.
    pub query_docked: RwSignal<QueryPlacement>,
    /// Ancho del panel de consulta acoplado a la derecha, en píxeles.
    pub query_width: RwSignal<f64>,
    /// Alto del editor SQL sobre los resultados, en píxeles.
    pub editor_height: RwSignal<f64>,
    /// Ancho de la columna izquierda (servidores, tablas), en píxeles.
    pub sidebar_width: RwSignal<f64>,
    /// Alto del panel de consulta acoplado arriba, en píxeles.
    pub query_height: RwSignal<f64>,
    /// Ancho del asistente acoplado a la derecha, en píxeles (F-14).
    pub assistant_width: RwSignal<f64>,
    /// Alto del asistente acoplado abajo, en píxeles (F-14).
    pub assistant_height: RwSignal<f64>,
    /// El grafo ER ocupa toda la ventana (F-04).
    pub schema_expanded: RwSignal<bool>,
    /// Alto del panel de Salud acoplado abajo (F-15).
    pub health_height: RwSignal<f64>,
    /// Petición pendiente de ejecución desde la paleta (#51).
    ///
    /// Solo se usa con [`Workspace::request_run`] y [`Workspace::take_run_request`]: se consume
    /// una vez y se descarta al cambiar de base o volver al mapa, para que un remontaje del
    /// panel nunca ejecute nada que la persona no pidió en ese momento.
    pub run_requested: RwSignal<bool>,
    /// Conexiones desbloqueadas para escritura en esta sesión (F-01.3). Las comparten el editor
    /// SQL y el explorador de datos: el backend mantiene el desbloqueo real por sesión.
    pub unlocked: RwSignal<HashSet<String>>,
    pub selected: RwSignal<Option<TableRef>>,
    /// Punto (en % del lienzo) hacia el que se hace el zoom.
    pub origin: RwSignal<(f64, f64)>,
    /// `true` cuando la primera carga de conexiones y mapa ha terminado (o no aplica).
    pub loaded: RwSignal<bool>,
    /// Vista «Datos» de la tabla seleccionada (F-08).
    pub data_open: RwSignal<bool>,
    /// La vista de datos tiene ediciones sin aplicar; la escribe ella misma.
    pub data_dirty: RwSignal<bool>,
    /// Navegación detenida hasta confirmar que se descartan esas ediciones.
    pub leaving: RwSignal<Option<Leaving>>,
    loading: StoredValue<HashSet<String>>,
    graph_loading: RwSignal<HashSet<DbRef>>,
    /// Última petición de `refresh`: una respuesta más vieja no pisa a la nueva.
    refresh_seq: StoredValue<u64>,
    /// Grupos ya vistos en la columna.
    known_groups: StoredValue<HashSet<String>>,
    /// Versión de la caché de cada conexión; sube al editarla y descarta lecturas anteriores.
    cache_epochs: StoredValue<HashMap<String, u64>>,
}

impl Workspace {
    pub fn new() -> Self {
        Self {
            dialog: RwSignal::new(None),
            map: RwSignal::new(None),
            targets: RwSignal::new(HashMap::new()),
            catalogs: RwSignal::new(HashMap::new()),
            graphs: RwSignal::new(HashMap::new()),
            graph_errors: RwSignal::new(HashMap::new()),
            refreshing: RwSignal::new(HashSet::new()),
            expanded: RwSignal::new(HashSet::new()),
            error: RwSignal::new(None),
            open: RwSignal::new(None),
            sidebar_open: RwSignal::new(true),
            health_open: RwSignal::new(false),
            history_open: RwSignal::new(false),
            optimize_open: RwSignal::new(false),
            editor_sql: RwSignal::new(None),
            current_sql: RwSignal::new(String::new()),
            query_placement: RwSignal::new(QueryPlacement::default()),
            query_visible: RwSignal::new(true),
            query_docked: RwSignal::new(QueryPlacement::Right),
            query_width: RwSignal::new(620.0),
            editor_height: RwSignal::new(220.0),
            sidebar_width: RwSignal::new(320.0),
            query_height: RwSignal::new(320.0),
            assistant_width: RwSignal::new(380.0),
            assistant_height: RwSignal::new(240.0),
            schema_expanded: RwSignal::new(false),
            health_height: RwSignal::new(560.0),
            run_requested: RwSignal::new(false),
            unlocked: RwSignal::new(HashSet::new()),
            selected: RwSignal::new(None),
            origin: RwSignal::new((50.0, 50.0)),
            loaded: RwSignal::new(false),
            loading: StoredValue::new(HashSet::new()),
            graph_loading: RwSignal::new(HashSet::new()),
            data_open: RwSignal::new(false),
            data_dirty: RwSignal::new(false),
            leaving: RwSignal::new(None),
            refresh_seq: StoredValue::new(0),
            known_groups: StoredValue::new(HashSet::new()),
            cache_epochs: StoredValue::new(HashMap::new()),
        }
    }

    /// `true` si se puede navegar ya. Con ediciones sin aplicar guarda el destino y devuelve
    /// `false`: el diálogo de descarte decide.
    fn guard(self, leaving: Leaving) -> bool {
        if self.data_dirty.get_untracked() {
            self.leaving.set(Some(leaving));
            return false;
        }
        true
    }

    /// Se queda en la tabla con sus ediciones.
    pub fn keep_editing(self) {
        self.leaving.set(None);
    }

    /// Descarta las ediciones y completa la navegación detenida.
    pub fn discard_and_leave(self) {
        let leaving = self.leaving.get_untracked();
        self.leaving.set(None);
        self.data_dirty.set(false);
        match leaving {
            Some(Leaving::Enter(db)) => self.enter(db),
            Some(Leaving::Select(table)) => self.select(table),
            Some(Leaving::Deselect) => self.deselect(),
            Some(Leaving::Map) => self.leave(),
            Some(Leaving::CloseData) => self.close_data(),
            None => {}
        }
    }

    /// Vuelve de «Datos» a «Esquema».
    pub fn close_data(self) {
        if self.guard(Leaving::CloseData) {
            self.data_open.set(false);
        }
    }

    pub fn deselect(self) {
        if self.guard(Leaving::Deselect) {
            self.selected.set(None);
        }
    }

    fn cache_epoch(self, connection: &str) -> u64 {
        self.cache_epochs
            .with_value(|epochs| epochs.get(connection).copied().unwrap_or_default())
    }

    /// Olvida catálogo y grafos de una conexión: tras editarla pueden ser de otro servidor. Si es
    /// la abierta, los vuelve a pedir.
    pub fn forget_connection(self, connection: &str) {
        self.cache_epochs.update_value(|epochs| {
            *epochs.entry(connection.to_owned()).or_default() += 1;
        });
        self.catalogs.update(|catalogs| {
            catalogs.remove(connection);
        });
        self.graphs
            .update(|graphs| graphs.retain(|db, _| db.connection != connection));
        self.graph_errors
            .update(|errors| errors.retain(|db, _| db.connection != connection));
        self.loading.update_value(|loading| {
            loading.remove(connection);
        });
        self.graph_loading
            .update(|loading| loading.retain(|db| db.connection != connection));
        let open = self
            .open
            .get_untracked()
            .filter(|db| db.connection == connection);
        if let Some(db) = open {
            self.load_catalog(db.connection.clone());
            if self.engine_of(&db.connection) != Some(EngineKindDto::Redis) {
                self.load_graph(db);
            }
        }
    }

    /// Reintenta lo que pudo fallar: el mapa y, con una base abierta, su catálogo y su grafo.
    pub fn retry(self) {
        self.error.set(None);
        self.refresh();
        if let Some(db) = self.open.get_untracked() {
            self.refresh_catalog(db.connection);
        }
    }

    /// Alterna la columna izquierda. El `<aside>` y el árbol siguen montados: solo cambia
    /// su visibilidad, así que scroll, expansión y selección se conservan.
    pub fn toggle_sidebar(self) {
        self.sidebar_open.update(|open| *open = !*open);
    }

    /// Inserta de inmediato una conexión recién creada mientras llega el mapa real (F-03).
    pub fn add_pending_connection(
        self,
        id: String,
        name: String,
        engine: EngineKindDto,
        environment: EnvironmentDto,
    ) {
        let summary = self
            .targets
            .with_untracked(|targets| targets.get(&id).cloned());
        let group = model::grouping(summary.as_ref(), environment).key;
        self.expanded.update(|expanded| {
            expanded.insert(group);
        });

        let node = ServerNodeDto {
            id: id.clone(),
            name,
            engine,
            environment,
            status: ServerStatusDto::Offline,
            read_only: environment == EnvironmentDto::Prod,
            latency_ms: None,
            databases: Vec::new(),
            last_error: Some(t("map.reading_catalog").to_owned()),
        };
        self.map.update(|map| {
            let map = map.get_or_insert_with(|| ServerMapDto {
                servers: Vec::new(),
                generated_at_unix_ms: js_sys::Date::now() as i64,
            });
            match map.servers.iter().position(|server| server.id == id) {
                Some(index) => map.servers[index] = node,
                None => map.servers.push(node),
            }
        });
    }

    pub fn refresh(self) {
        if !ipc::is_tauri() {
            self.loaded.set(true);
            return;
        }
        let sequence = self.refresh_seq.get_value().wrapping_add(1);
        self.refresh_seq.set_value(sequence);
        let current = move || self.refresh_seq.try_get_value() == Some(sequence);
        wasm_bindgen_futures::spawn_local(async move {
            let list = ipc::list_connections().await;
            if !current() {
                return;
            }
            if let Ok(list) = list {
                self.targets.set(
                    list.into_iter()
                        .map(|item| (item.id.clone(), item))
                        .collect(),
                );
            }
            let map = ipc::server_map().await;
            if !current() {
                return;
            }
            match map {
                Ok(map) => {
                    self.error.set(None);
                    let targets = self.targets.get_untracked();
                    let groups: HashSet<String> = map
                        .servers
                        .iter()
                        .map(|server| {
                            model::grouping(targets.get(&server.id), server.environment).key
                        })
                        .collect();
                    let unseen = self
                        .known_groups
                        .with_value(|known| unseen_groups(known, groups));
                    if !unseen.is_empty() {
                        self.known_groups
                            .update_value(|known| known.extend(unseen.iter().cloned()));
                        self.expanded.update(|expanded| expanded.extend(unseen));
                    }
                    self.map.set(Some(map));
                }
                Err(error) => self.error.set(Some(error.message().to_owned())),
            }
            self.loaded.set(true);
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
        let epoch = self.cache_epoch(&connection);
        wasm_bindgen_futures::spawn_local(async move {
            let result = ipc::catalog(connection.clone()).await;
            if self.cache_epoch(&connection) != epoch {
                return;
            }
            match result {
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

    /// Carga el grafo de una base si aún no está en caché. Varias llamadas seguidas comparten
    /// la misma petición: el núcleo calcula el layout y la UI solo lo pinta.
    pub fn load_graph(self, db: DbRef) {
        let cached = self
            .graphs
            .with_untracked(|graphs| graphs.contains_key(&db));
        if cached || self.graph_loading.with_untracked(|set| set.contains(&db)) {
            return;
        }
        self.fetch_graph(db, false);
    }

    /// Fuerza una lectura nueva del grafo (reintento o DDL) sin duplicar peticiones en vuelo.
    pub fn refresh_graph(self, db: DbRef) {
        if self.graph_loading.with_untracked(|set| set.contains(&db)) {
            return;
        }
        self.fetch_graph(db, true);
    }

    fn fetch_graph(self, db: DbRef, refresh: bool) {
        if !refresh
            && self
                .graphs
                .with_untracked(|graphs| graphs.contains_key(&db))
        {
            return;
        }
        self.graph_loading.update(|set| {
            set.insert(db.clone());
        });
        let previous_error = self
            .graph_errors
            .with_untracked(|errors| errors.get(&db).cloned());
        self.graph_errors.update(|errors| {
            errors.remove(&db);
        });
        let requested = db.clone();
        let epoch = self.cache_epoch(&requested.connection);
        wasm_bindgen_futures::spawn_local(async move {
            let result =
                ipc::schema_graph(requested.connection.clone(), requested.database.clone()).await;
            if self.cache_epoch(&requested.connection) != epoch {
                return;
            }
            match result {
                Ok(graph) => {
                    // Un refresco sin cambios conserva el grafo: la lámina no se rehace.
                    let unchanged = self.graphs.with_untracked(|graphs| {
                        graphs.get(&requested).is_some_and(|known| **known == graph)
                    });
                    if !unchanged {
                        self.graphs.update(|graphs| {
                            graphs.insert(requested.clone(), Arc::new(graph));
                        });
                    }
                    // Un reintento correcto retira el error que había dejado el fallo anterior.
                    if let Some(previous) = previous_error {
                        self.error.update(|error| {
                            if error.as_ref() == Some(&previous) {
                                *error = None;
                            }
                        });
                    }
                }
                Err(error) => {
                    let message = error.message().to_owned();
                    self.graph_errors.update(|errors| {
                        errors.insert(requested.clone(), message.clone());
                    });
                    self.error.set(Some(message));
                }
            }
            self.graph_loading.update(|set| {
                set.remove(&requested);
            });
        });
    }

    /// `true` mientras se calcula el grafo de esta base. Reactivo para pintar el indicador.
    pub fn is_graph_loading(&self, db: &DbRef) -> bool {
        self.graph_loading.with(|set| set.contains(db))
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
                    // El catálogo cambió: los grafos cacheados de la conexión ya no valen.
                    let cached: Vec<DbRef> = self.graphs.with_untracked(|graphs| {
                        graphs
                            .keys()
                            .filter(|db| db.connection == connection)
                            .cloned()
                            .collect()
                    });
                    for db in cached {
                        self.refresh_graph(db);
                    }
                    if let Some(db) = self
                        .open
                        .get_untracked()
                        .filter(|db| db.connection == connection)
                    {
                        self.load_graph(db);
                    }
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

    /// Motor de una conexión: el resumen de conexiones manda; el mapa es el respaldo.
    ///
    /// Redis no tiene grafo ER: `enter` lo usa para no pedir `schema.graph`.
    pub fn engine_of(self, connection: &str) -> Option<EngineKindDto> {
        self.targets
            .with(|targets| targets.get(connection).map(|summary| summary.engine))
            .or_else(|| {
                self.map.with(|map| {
                    map.as_ref()?
                        .servers
                        .iter()
                        .find(|server| server.id == connection)
                        .map(|server| server.engine)
                })
            })
    }

    /// `true` si la base abierta admite consultas (#77: InfluxDB es solo catálogo).
    pub fn queries_supported(self) -> bool {
        let engine = self
            .open
            .with(|open| open.as_ref().map(|db| db.connection.clone()))
            .and_then(|connection| self.engine_of(&connection));
        supports_queries(engine)
    }

    /// `true` si la conexión se desbloqueó para escribir. Reactivo.
    pub fn is_unlocked(self, connection: &str) -> bool {
        self.unlocked.with(|unlocked| unlocked.contains(connection))
    }

    pub fn is_unlocked_untracked(self, connection: &str) -> bool {
        self.unlocked
            .with_untracked(|unlocked| unlocked.contains(connection))
    }

    /// Lleva SQL al editor de su base: lo deja pendiente, muestra la consulta y, si se sabe la base
    /// y no es la abierta, entra en ella. El panel lo añade a lo ya escrito; nunca lo ejecuta.
    ///
    /// Devuelve `false` si aún no hay un editor que lo reciba y queda a la espera.
    pub fn open_in_editor(
        self,
        connection: Option<String>,
        database: Option<String>,
        sql: String,
    ) -> bool {
        if sql.trim().is_empty() {
            return false;
        }
        // Una conexión ya borrada no puede retener el SQL: vale para la base que se abra.
        let connection = connection.filter(|connection| {
            self.targets
                .with_untracked(|targets| targets.contains_key(connection))
        });
        let database = database.filter(|_| connection.is_some());
        let pending = PendingSql {
            connection: connection.clone(),
            database: database.clone(),
            sql,
        };
        let here = self
            .open
            .with_untracked(|open| open.as_ref().is_some_and(|db| pending.is_for(db)));
        self.editor_sql.set(Some(pending));
        if !here {
            let (Some(connection), Some(database)) = (connection, database) else {
                return false;
            };
            self.enter(DbRef {
                connection,
                database,
            });
        }
        self.query_visible.set(true);
        true
    }

    /// Retira el SQL pendiente si es para `db`.
    pub fn take_editor_sql(self, db: &DbRef) -> Option<String> {
        let mine = self
            .editor_sql
            .with(|pending| pending.as_ref().is_some_and(|pending| pending.is_for(db)));
        if !mine {
            return None;
        }
        let sql = self.editor_sql.get_untracked().map(|pending| pending.sql);
        self.editor_sql.set(None);
        sql
    }

    /// «Ejecutar consulta» desde la paleta: solo tiene sentido con una base abierta que admita
    /// consultas.
    pub fn request_run(self) {
        if self.open.with_untracked(Option::is_some) && self.queries_supported() {
            self.run_requested.set(true);
        }
    }

    /// Consume la petición pendiente; devuelve `true` una sola vez por petición.
    pub fn take_run_request(self) -> bool {
        let pending = self.run_requested.get_untracked();
        if pending {
            self.run_requested.set(false);
        }
        pending
    }

    pub fn enter(self, db: DbRef) {
        let other = self.open.with_untracked(|open| open.as_ref() != Some(&db));
        if other && !self.guard(Leaving::Enter(db.clone())) {
            return;
        }
        self.load_catalog(db.connection.clone());
        let engine = self.engine_of(&db.connection);
        // Redis abre su propia vista; pedirle un grafo ER solo generaría un error.
        if engine != Some(EngineKindDto::Redis) {
            self.load_graph(db.clone());
        }
        self.open_database(db);
        // InfluxDB es catálogo Beta (#77): se ve su esquema, pero no se abre la consulta.
        if !supports_queries(engine) {
            self.query_visible.set(false);
        }
    }

    /// Transición de estado de [`Workspace::enter`], sin E/S: si la base es otra, la abre y
    /// muestra la consulta. Con la misma base (p. ej. al seleccionar una de sus tablas) no
    /// toca nada: una consulta oculta sigue oculta.
    fn open_database(self, db: DbRef) {
        if self.open.get_untracked().as_ref() != Some(&db) {
            // Entrar en otra base vuelve a mostrar la consulta aunque se hubiera ocultado.
            self.query_visible.set(true);
            // Una petición de ejecución era para la base anterior, nunca para esta.
            self.run_requested.set(false);
            self.selected.set(None);
            self.open.set(Some(db));
        }
    }

    /// `true` si hay un diálogo u overlay del espacio de trabajo abierto (conexión, Salud,
    /// Historial o asesor). Mientras lo haya, `Esc` es suyo y no abandona la base (#65).
    pub fn overlay_open_untracked(self) -> bool {
        self.dialog.with_untracked(Option::is_some)
            || self.health_open.get_untracked()
            || self.history_open.get_untracked()
            || self.optimize_open.get_untracked()
    }

    pub fn leave(self) {
        if !self.guard(Leaving::Map) {
            return;
        }
        self.data_open.set(false);
        self.run_requested.set(false);
        self.selected.set(None);
        self.open.set(None);
        self.schema_expanded.set(false);
    }

    /// Abre el formulario completo de edición para una conexión guardada.
    pub fn edit(self, connection: String) {
        self.dialog.set(Some(Dialog::Edit(connection)));
    }

    /// Abre el diálogo de copias y restauración para una conexión guardada.
    pub fn open_backup(self, connection: String) {
        self.dialog.set(Some(Dialog::Backup(connection)));
    }

    /// Pide confirmación para borrar una conexión con el diálogo propio de la app.
    pub fn ask_delete(self, connection: String) {
        self.dialog.set(Some(Dialog::Delete(connection)));
    }

    /// Borra la conexión ya confirmada: sale de su base si estaba abierta y cierra el diálogo.
    pub fn delete_connection(self, connection: String) {
        let open = self
            .open
            .with_untracked(|open| open.as_ref().is_some_and(|db| db.connection == connection));
        if open {
            // La conexión desaparece: sus ediciones ya no tienen dónde aplicarse.
            self.data_dirty.set(false);
            self.leave();
        }
        self.dialog.set(None);
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(error) = ipc::delete_connection(connection).await {
                self.error.set(Some(error.message().to_owned()));
            }
            self.refresh();
        });
    }

    /// Abre el historial global: no exige una base abierta y comparte el filtro por conexión.
    pub fn open_history(self) {
        self.health_open.set(false);
        self.optimize_open.set(false);
        self.history_open.set(true);
    }

    /// Selecciona una tabla en el grafo y la expande en la columna.
    pub fn select(self, table: TableRef) {
        let other = self
            .selected
            .with_untracked(|selected| selected.as_ref() != Some(&table));
        if other && !self.guard(Leaving::Select(table.clone())) {
            return;
        }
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

/// Motores que admiten el panel de consulta. InfluxDB está en Beta solo como catálogo (#77) y
/// Redis no ejecuta SQL: tiene su propia consola de comandos.
/// mientras el resumen de conexiones carga (`None`) no se bloquea nada.
pub fn supports_queries(engine: Option<EngineKindDto>) -> bool {
    !matches!(engine, Some(EngineKindDto::Influxdb | EngineKindDto::Redis))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_03_3_sidebar_starts_open_and_toggles_both_ways() {
        let workspace = Workspace::new();
        assert!(workspace.sidebar_open.get_untracked());

        workspace.toggle_sidebar();
        assert!(!workspace.sidebar_open.get_untracked());

        workspace.toggle_sidebar();
        assert!(workspace.sidebar_open.get_untracked());
    }

    #[test]
    fn f_03_3_sidebar_button_label_matches_the_next_action() {
        assert_eq!(sidebar_label_key(true), "topbar.sidebar_hide");
        assert_eq!(sidebar_label_key(false), "topbar.sidebar_show");
        assert_ne!(sidebar_label_key(true), sidebar_label_key(false));
    }

    #[test]
    fn f_06_1_query_placement_defaults_to_right() {
        assert_eq!(QueryPlacement::default(), QueryPlacement::Right);
        assert!(!QueryPlacement::Right.is_top());
        assert!(QueryPlacement::Top.is_top());
    }

    #[test]
    fn f_06_1_query_placement_toggles_between_both_sides() {
        assert_eq!(QueryPlacement::Right.toggle(), QueryPlacement::Top);
        assert_eq!(QueryPlacement::Top.toggle(), QueryPlacement::Right);
    }

    #[test]
    fn f_06_1_maximize_goes_to_the_center_and_restores_the_dock() {
        assert_eq!(
            QueryPlacement::Right.maximize_toggle(QueryPlacement::Right),
            (QueryPlacement::Center, QueryPlacement::Right)
        );
        assert_eq!(
            QueryPlacement::Top.maximize_toggle(QueryPlacement::Right),
            (QueryPlacement::Center, QueryPlacement::Top)
        );
        assert_eq!(
            QueryPlacement::Center.maximize_toggle(QueryPlacement::Top),
            (QueryPlacement::Top, QueryPlacement::Top)
        );
        // Un recuerdo inválido nunca deja el panel atrapado en el centro.
        assert_eq!(
            QueryPlacement::Center
                .maximize_toggle(QueryPlacement::Center)
                .0,
            QueryPlacement::Right
        );
        assert_eq!(QueryPlacement::Center.toggle(), QueryPlacement::Right);
    }

    #[test]
    fn f_06_1_query_placement_round_trips_its_storage_key() {
        for placement in [
            QueryPlacement::Right,
            QueryPlacement::Top,
            QueryPlacement::Center,
        ] {
            assert_eq!(QueryPlacement::from_key(placement.key()), placement);
        }
        assert_eq!(QueryPlacement::from_key("basura"), QueryPlacement::Right);
        assert!(QueryPlacement::Center.is_center());
        assert!(!QueryPlacement::Right.is_center());
    }

    #[test]
    fn f_03_3_layout_sizes_start_at_their_defaults() {
        let workspace = Workspace::new();
        assert_eq!(workspace.sidebar_width.get_untracked(), 320.0);
        assert_eq!(workspace.editor_height.get_untracked(), 220.0);
        assert_eq!(
            workspace.query_docked.get_untracked(),
            QueryPlacement::Right
        );
    }

    #[test]
    fn f_06_1_query_placement_labels_match_their_side() {
        assert_eq!(QueryPlacement::Right.label_key(), "query.placement.right");
        assert_eq!(QueryPlacement::Top.label_key(), "query.placement.top");
        assert_eq!(QueryPlacement::Center.label_key(), "query.placement.center");
        assert_eq!(
            QueryPlacement::ALL,
            [QueryPlacement::Right, QueryPlacement::Top]
        );
    }

    fn db(name: &str) -> DbRef {
        DbRef {
            connection: "c1".to_owned(),
            database: name.to_owned(),
        }
    }

    fn table(name: &str) -> TableRef {
        TableRef {
            db: db("shop"),
            schema: "public".to_owned(),
            table: name.to_owned(),
        }
    }

    /// F-08: ninguna navegación tira ediciones sin aplicar sin preguntar antes.
    #[test]
    fn f_08_4_unapplied_edits_stop_every_navigation_until_confirmed() {
        let workspace = Workspace::new();
        workspace.open.set(Some(db("shop")));
        workspace.selected.set(Some(table("orders")));
        workspace.data_open.set(true);
        workspace.data_dirty.set(true);

        workspace.leave();
        assert_eq!(workspace.leaving.get_untracked(), Some(Leaving::Map));
        workspace.enter(db("billing"));
        workspace.select(table("customers"));
        workspace.close_data();
        assert_eq!(workspace.leaving.get_untracked(), Some(Leaving::CloseData));
        assert_eq!(workspace.open.get_untracked(), Some(db("shop")));
        assert_eq!(workspace.selected.get_untracked(), Some(table("orders")));
        assert!(workspace.data_open.get_untracked());

        workspace.keep_editing();
        assert_eq!(workspace.leaving.get_untracked(), None);
        assert!(workspace.data_dirty.get_untracked());

        workspace.leave();
        workspace.discard_and_leave();
        assert_eq!(workspace.open.get_untracked(), None);
        assert!(!workspace.data_open.get_untracked());
        assert!(!workspace.data_dirty.get_untracked());
    }

    #[test]
    fn f_03_2_refreshing_only_expands_groups_never_seen_before() {
        let set = |items: &[&str]| -> HashSet<String> {
            items.iter().map(|item| (*item).to_owned()).collect()
        };
        assert_eq!(
            unseen_groups(&set(&["dev"]), set(&["dev", "prod"])),
            set(&["prod"])
        );
        assert!(unseen_groups(&set(&["dev"]), set(&["dev"])).is_empty());
    }

    #[test]
    fn f_02_4_editing_a_connection_drops_only_its_caches() {
        let workspace = Workspace::new();
        let other = DbRef {
            connection: "c2".to_owned(),
            database: "x".to_owned(),
        };
        workspace.graph_errors.update(|errors| {
            errors.insert(db("shop"), "x".to_owned());
            errors.insert(other.clone(), "y".to_owned());
        });
        let before = workspace.cache_epoch("c1");
        workspace.forget_connection("c1");
        assert_ne!(workspace.cache_epoch("c1"), before);
        assert_eq!(workspace.cache_epoch("c2"), 0);
        workspace
            .graph_errors
            .with_untracked(|errors| assert_eq!(errors.keys().collect::<Vec<_>>(), [&other]));
    }

    #[test]
    fn f_06_4_pending_sql_only_reaches_its_own_database() {
        let workspace = Workspace::new();
        workspace.editor_sql.set(Some(PendingSql {
            connection: Some("c1".to_owned()),
            database: Some("shop".to_owned()),
            sql: "SELECT 1".to_owned(),
        }));
        assert_eq!(workspace.take_editor_sql(&db("billing")), None);
        assert_eq!(
            workspace.take_editor_sql(&db("shop")).as_deref(),
            Some("SELECT 1")
        );
        assert_eq!(workspace.take_editor_sql(&db("shop")), None);
    }

    #[test]
    fn f_06_4_opening_in_the_editor_shows_the_query_panel() {
        let workspace = Workspace::new();
        workspace.open.set(Some(db("shop")));
        workspace.query_visible.set(false);
        workspace.open_in_editor(None, None, "SELECT 1".to_owned());
        assert!(workspace.query_visible.get_untracked());
        assert!(workspace.take_editor_sql(&db("shop")).is_some());

        workspace.open_in_editor(None, None, "  ".to_owned());
        assert!(workspace.take_editor_sql(&db("shop")).is_none());

        // Sin base abierta queda a la espera y lo dice.
        workspace.open.set(None);
        assert!(!workspace.open_in_editor(None, None, "SELECT 1".to_owned()));
    }

    #[test]
    fn f_01_3_unlocking_one_connection_keeps_the_others_unlocked() {
        let workspace = Workspace::new();
        for connection in ["a", "b"] {
            workspace.unlocked.update(|unlocked| {
                unlocked.insert(connection.to_owned());
            });
        }
        assert!(workspace.is_unlocked_untracked("a"));
        assert!(workspace.is_unlocked_untracked("b"));
        assert!(!workspace.is_unlocked_untracked("c"));
    }

    /// #51: la petición de la paleta se consume una sola vez.
    #[test]
    fn f_17_run_request_is_consumed_once() {
        let workspace = Workspace::new();
        workspace.open.set(Some(db("shop")));

        workspace.request_run();
        assert!(workspace.take_run_request());
        assert!(
            !workspace.take_run_request(),
            "un remontaje no vuelve a ejecutar"
        );
    }

    #[test]
    fn f_17_run_request_without_an_open_database_is_ignored() {
        let workspace = Workspace::new();
        workspace.request_run();
        workspace.open.set(Some(db("shop")));
        assert!(!workspace.take_run_request());
    }

    /// #77: InfluxDB es catálogo Beta: la UI no ofrece consultas sobre sus buckets. El resto
    /// de motores (y un motor aún desconocido mientras carga el resumen) sí las ofrecen.
    #[test]
    fn f_19_3_issue_77_influxdb_offers_no_queries() {
        assert!(!supports_queries(Some(EngineKindDto::Influxdb)));
        assert!(!supports_queries(Some(EngineKindDto::Redis)));
        assert!(supports_queries(Some(EngineKindDto::Postgres)));
        assert!(supports_queries(Some(EngineKindDto::Sqlite)));
        assert!(supports_queries(None));
    }

    /// #51: tras pedir ejecutar, abrir otra base o volver al mapa no auto-ejecuta nada.
    #[test]
    fn f_17_changing_database_or_leaving_drops_a_pending_run_request() {
        let workspace = Workspace::new();
        workspace.open.set(Some(db("shop")));

        workspace.request_run();
        workspace.open_database(db("billing"));
        assert!(!workspace.take_run_request());

        workspace.request_run();
        workspace.leave();
        workspace.open_database(db("shop"));
        assert!(!workspace.take_run_request());

        // Volver a seleccionar una tabla de la misma base no descarta la petición viva.
        workspace.request_run();
        workspace.open_database(db("shop"));
        assert!(workspace.take_run_request());
    }

    /// Ocultar la consulta sobrevive a seleccionar tablas de la misma base; solo entrar en una
    /// base distinta (o volver a entrar tras salir al mapa) la muestra de nuevo.
    #[test]
    fn f_06_1_hidden_query_stays_hidden_while_selecting_tables_of_the_same_base() {
        let workspace = Workspace::new();
        workspace.open_database(db("shop"));
        assert!(workspace.query_visible.get_untracked());

        workspace.query_visible.set(false);
        // `select` pasa por `open_database` con la misma base.
        workspace.open_database(db("shop"));
        assert!(
            !workspace.query_visible.get_untracked(),
            "seleccionar una tabla no reabre la consulta"
        );

        workspace.open_database(db("billing"));
        assert!(
            workspace.query_visible.get_untracked(),
            "entrar en otra base sí"
        );

        workspace.query_visible.set(false);
        workspace.leave();
        workspace.open_database(db("billing"));
        assert!(workspace.query_visible.get_untracked());
    }
}
