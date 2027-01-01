// SPDX-License-Identifier: GPL-3.0-or-later

//! Columna izquierda: navegador en árbol de conexiones, bases y tablas.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use arka_db_contract::connection::EngineKindDto;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::features::backup::supports_backup;
use crate::features::icons::{identity, ConnectionIcon};
use crate::features::logos::{self, Logo};
use crate::features::map::glyphs::{self, CHEVRON, CLOSE, COPY, LOCK, PENCIL, STAR};
use crate::features::map::sky_link::{set_sky_focus, sky_focus, SkyFocus};
use crate::features::map::Workspace;
use crate::features::settings::prefs::{Density, Preferences};
use crate::features::settings::Shell;
use crate::features::tree::keyboard::{self, Nav, NavRow};
use crate::features::tree::model::{self, Row, RowKind};
use crate::features::virtual_rows;
use crate::i18n::{t, tf};
use crate::ipc;

/// Relleno vertical de la columna (`.column-scroll.tree`, arriba y abajo).
const SCROLL_PADDING: f64 = 8.0;

/// Pausa al escribir antes de filtrar el árbol.
const FILTER_DELAY: Duration = Duration::from_millis(120);

fn icon(kind: &RowKind) -> &'static str {
    match kind {
        RowKind::Group => "group",
        RowKind::Connection(_) => "connection",
        RowKind::Folder => "folder",
        RowKind::Database(_) => "database",
        RowKind::Table(_) => "table",
        RowKind::View(_) => "view",
        RowKind::Column => "column",
        RowKind::Note => "note",
    }
}

fn toggle(workspace: Workspace, key: &str, kind: &RowKind) {
    workspace.expanded.update(|expanded| {
        if !expanded.remove(key) {
            expanded.insert(key.to_owned());
        }
    });
    if let RowKind::Connection(id) = kind {
        // Al abrir una conexión se despliega directamente la carpeta de bases.
        workspace.expanded.update(|expanded| {
            expanded.insert(format!("dbs\u{1f}{id}"));
        });
        workspace.load_catalog(id.clone());
    }
}

/// Acciones de una fila de conexión: favorito, editar, duplicar, copias y borrar.
fn connection_actions(
    workspace: Workspace,
    id: String,
    name: String,
    favorite: bool,
    engine: Option<EngineKindDto>,
    tabbable: Signal<bool>,
) -> impl IntoView {
    // Roving tabindex (issue #76): las acciones solo entran en la tabulación de la fila activa.
    let tab = move || if tabbable.get() { "0" } else { "-1" };
    let toggle = {
        let id = id.clone();
        move |_| {
            let id = id.clone();
            wasm_bindgen_futures::spawn_local(async move {
                if let Err(error) = ipc::set_favorite(id, !favorite).await {
                    workspace.error.set(Some(error.message().to_owned()));
                }
                workspace.refresh();
            });
        }
    };

    let edit = {
        let id = id.clone();
        move |_| workspace.edit(id.clone())
    };

    let copies = {
        let id = id.clone();
        move |_| workspace.open_backup(id.clone())
    };

    let duplicate = {
        let (id, name) = (id.clone(), name.clone());
        move |_| {
            let (id, name) = (id.clone(), name.clone());
            wasm_bindgen_futures::spawn_local(async move {
                let copy_name = tf("sidebar.duplicate_name", &[("name", &name)]);
                match ipc::duplicate_connection(id, copy_name).await {
                    Ok(_) => workspace.refresh(),
                    Err(error) => workspace.error.set(Some(error.message().to_owned())),
                }
            });
        }
    };

    let delete = {
        let id = id.clone();
        move |_| workspace.ask_delete(id.clone())
    };

    let favorite_aria = move || {
        if favorite {
            t("sidebar.favorite_remove")
        } else {
            t("sidebar.favorite_add")
        }
    };
    let favorite_title = move || {
        if favorite {
            t("sidebar.favorite_remove")
        } else {
            t("sidebar.favorite_add")
        }
    };

    view! {
        <div class="tree-row__actions" class:is-active=favorite>
            <button
                type="button"
                class="tree-row__action tree-row__star"
                class:tree-row__action--on=favorite
                aria-pressed=favorite.to_string()
                aria-label=favorite_aria
                title=favorite_title
                tabindex=tab
                on:click=toggle
            >
                {if favorite {
                    glyphs::filled(STAR, 13).into_any()
                } else {
                    glyphs::stroke(STAR, 13).into_any()
                }}
            </button>
            <button
                type="button"
                class="tree-row__action"
                aria-label=move || t("sidebar.edit")
                title=move || t("sidebar.edit")
                tabindex=tab
                on:click=edit
            >
                {glyphs::stroke(PENCIL, 13)}
            </button>
            <button
                type="button"
                class="tree-row__action"
                aria-label=move || t("sidebar.duplicate")
                title=move || t("sidebar.duplicate")
                tabindex=tab
                on:click=duplicate
            >
                {glyphs::stroke(COPY, 13)}
            </button>
            {engine.filter(|kind| supports_backup(*kind)).map(|_| view! {
                <button
                    type="button"
                    class="tree-row__action"
                    aria-label=move || t("sidebar.backup")
                    title=move || t("sidebar.backup")
                    tabindex=tab
                    on:click=copies
                >
                    <svg viewBox="0 0 24 24" width="13" height="13" aria-hidden="true">
                        <path
                            d="M4 7h16v12H4zM3 4h18v3H3zM9 11h6"
                            fill="none"
                            stroke="currentColor"
                            stroke-width="1.75"
                            stroke-linecap="round"
                            stroke-linejoin="round"
                        ></path>
                    </svg>
                </button>
            })}
            <button
                type="button"
                class="tree-row__action tree-row__action--danger"
                aria-label=move || t("sidebar.delete")
                title=move || t("sidebar.delete")
                tabindex=tab
                on:click=delete
            >
                {glyphs::stroke(CLOSE, 13)}
            </button>
        </div>
    }
}

/// Abre, selecciona o alterna una fila: lo mismo con clic que con Enter/Espacio.
fn activate(workspace: Workspace, key: &str, kind: &RowKind, expandable: bool) {
    match kind {
        RowKind::Table(table) | RowKind::View(table) => workspace.select(table.clone()),
        RowKind::Database(db) => {
            workspace.origin.set((50.0, 50.0));
            workspace.enter(db.clone());
            if !workspace.expanded.with_untracked(|set| set.contains(key)) {
                toggle(workspace, key, kind);
            }
        }
        _ if expandable => toggle(workspace, key, kind),
        _ => {}
    }
}

/// Servidor o base del cielo que representa una fila (las demás no tienen astro).
fn sky_target(kind: &RowKind) -> Option<SkyFocus> {
    match kind {
        RowKind::Connection(id) => Some(SkyFocus {
            connection: id.clone(),
            database: None,
        }),
        RowKind::Database(db) => Some(SkyFocus {
            connection: db.connection.clone(),
            database: Some(db.database.clone()),
        }),
        _ => None,
    }
}

/// La fila de conexión se marca con cualquier foco de su servidor; la de base, con el suyo.
fn sky_matches(row: Option<&SkyFocus>, focus: Option<&SkyFocus>) -> bool {
    match (row, focus) {
        (Some(row), Some(focus)) => {
            row.connection == focus.connection
                && (row.database.is_none() || row.database == focus.database)
        }
        _ => false,
    }
}

/// Identidad de una fila para `<For>`: todo menos `expanded`. Expandir o contraer no recrea
/// la fila, así que el foco no se pierde (issue #76); `expanded` se lee de forma reactiva.
fn identity_key(row: &Row) -> Row {
    let mut identity = row.clone();
    identity.expanded = false;
    identity
}

/// Nombre accesible de la fila: sin los nombres de sus botones de acción.
fn row_aria_label(row: &Row) -> String {
    let mut parts = vec![row.label.clone()];
    parts.extend(row.code.clone());
    if let Some(status) = row.status {
        parts.push(status.label().to_owned());
    }
    if row.read_only {
        parts.push(t("tree.read_only").to_owned());
    }
    if !row.detail.is_empty() {
        parts.push(row.detail.clone());
    }
    parts.extend(row.size.clone());
    parts.join(", ")
}

/// Alto de una fila: única fuente para el estilo y para la lista virtualizada.
fn row_height(kind: &RowKind, compact: bool) -> f64 {
    match kind {
        _ if compact => 20.0,
        RowKind::Connection(_) => 28.0,
        _ => 24.0,
    }
}

/// Lugar de una fila en la lista completa, aunque no todas estén montadas.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Place {
    index: usize,
    top: f64,
    height: f64,
    /// Posición entre sus hermanas y cuántas son (`aria-posinset`, `aria-setsize`).
    position: usize,
    siblings: usize,
}

/// Posición de cada fila entre sus hermanas (mismo padre), contando desde 1.
fn sibling_positions(depths: &[u8]) -> Vec<(usize, usize)> {
    let mut result = vec![(0, 0); depths.len()];
    // Un grupo de hermanas abierto por nivel de profundidad.
    let mut open: Vec<Vec<usize>> = Vec::new();
    let close = |group: Vec<usize>, result: &mut Vec<(usize, usize)>| {
        let size = group.len();
        for (position, index) in group.into_iter().enumerate() {
            result[index] = (position + 1, size);
        }
    };
    for (index, depth) in depths.iter().enumerate() {
        let depth = usize::from(*depth);
        while open.len() > depth + 1 {
            if let Some(group) = open.pop() {
                close(group, &mut result);
            }
        }
        open.resize_with(open.len().max(depth + 1), Vec::new);
        open[depth].push(index);
    }
    for group in open {
        close(group, &mut result);
    }
    result
}

/// Enfoca la fila `index`; quien llama ya la ha llevado a la vista, así que está montada.
fn focus_row(scroller: NodeRef<leptos::html::Div>, index: usize) {
    request_animation_frame(move || {
        let Some(item) = scroller.try_get_untracked().flatten().and_then(|root| {
            root.query_selector(&format!("[data-row='{index}']"))
                .ok()
                .flatten()
        }) else {
            return;
        };
        if let Ok(element) = item.dyn_into::<web_sys::HtmlElement>() {
            let _ = element.focus();
        }
    });
}

/// `true` si el foco del documento se ha perdido (está en `body` o en ningún sitio).
fn focus_is_lost() -> bool {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return false;
    };
    match document.active_element() {
        None => true,
        Some(active) => document.body().is_some_and(|body| {
            let body: &web_sys::Element = body.as_ref();
            &active == body
        }),
    }
}

#[derive(Clone, Copy)]
struct Roving {
    /// Fila tabulable (roving tabindex).
    tab_key: Memo<Option<String>>,
    /// Lugar de cada fila por clave.
    places: Memo<HashMap<String, Place>>,
    /// Filas abiertas ahora mismo.
    open: Memo<HashSet<String>>,
    /// Fila activa elegida por el usuario.
    active: RwSignal<Option<String>>,
    /// El foco estaba dentro del árbol: si su fila se recrea, el foco vuelve a ella.
    inside: StoredValue<bool>,
}

fn row_view(workspace: Workspace, roving: Roving, row: Row) -> impl IntoView {
    let selected_table = match &row.kind {
        RowKind::Table(table) | RowKind::View(table) => Some(table.clone()),
        _ => None,
    };
    let selected_db = match &row.kind {
        RowKind::Database(db) => Some(db.clone()),
        _ => None,
    };
    let loading_db = selected_table.as_ref().map(|table| table.db.clone());
    let is_selected = move || {
        selected_table
            .as_ref()
            .is_some_and(|table| workspace.selected.get().as_ref() == Some(table))
            || selected_db.as_ref().is_some_and(|db| {
                workspace.selected.get().is_none() && workspace.open.get().as_ref() == Some(db)
            })
    };
    let selected_class = is_selected.clone();
    let key = StoredValue::new(row.key.clone());
    let kind = StoredValue::new(row.kind.clone());
    let expandable = row.expandable;

    let expanded = move || {
        expandable
            && roving
                .open
                .with(|open| key.with_value(|key| open.contains(key)))
    };
    let tabbable = Signal::derive(move || {
        roving
            .tab_key
            .with(|tab| key.with_value(|key| tab.as_deref() == Some(key.as_str())))
    });

    let place = move || {
        roving
            .places
            .with(|places| key.with_value(|key| places.get(key).copied()))
    };

    let level = (row.depth + 1).to_string();
    let node = NodeRef::<leptos::html::Div>::new();
    // Si la fila activa se recrea (p. ej. cambia su tamaño o su favorito) y el foco se había
    // quedado en el árbol, vuelve a ella en lugar de caer en `body`.
    Effect::new(move |_| {
        let Some(element) = node.get() else {
            return;
        };
        // Leptos no conoce `aria-level`: en `view!` salía como atributo literal `attr:aria-level`.
        let _ = element.set_attribute("aria-level", &level);
        if tabbable.get_untracked() && roving.inside.get_value() && focus_is_lost() {
            let _ = element.focus();
        }
    });

    let title = row.label.clone();
    let connection = match &row.kind {
        RowKind::Connection(id) => Some(id.clone()),
        _ => None,
    };
    let connection_name = row.label.clone();
    let favorite = row.favorite;
    let size_percent = row.size_percent;
    let engine = row.look.as_ref().map(|(kind, _, _)| *kind);
    let aria_label = row_aria_label(&row);
    let kind_class = format!("tree-row tree-row--{}", icon(&row.kind));
    let status = row.status;
    let online = status.is_none_or(|status| status == model::RowStatus::Online);
    // Un servidor caído muestra su estado en texto en lugar de `host:puerto`.
    let detail = match status {
        Some(status) if !online => status.label().to_owned(),
        _ => row.detail.clone(),
    };
    view! {
        <div
            class=kind_class
            class:tree-row--selected=selected_class
            class:tree-row--down=!online
            class:tree-row--sky=move || {
                let mine = kind.with_value(sky_target);
                sky_focus().with(|focus| sky_matches(mine.as_ref(), focus.as_ref()))
            }
            role="treeitem"
            node_ref=node
            tabindex=move || if tabbable.get() { "0" } else { "-1" }
            aria-label=aria_label
            aria-selected=move || is_selected().to_string()
            aria-expanded=move || expandable.then(|| expanded().to_string())
            data-row=move || place().map(|place| place.index.to_string())
            aria-posinset=move || place().map(|place| place.position.to_string())
            aria-setsize=move || place().map(|place| place.siblings.to_string())
            style=move || {
                let (top, height) = place().map_or((0.0, 0.0), |place| (place.top, place.height));
                format!("--depth:{};top:{top}px;height:{height}px", row.depth)
            }
            on:focusin=move |_| {
                let current = key.get_value();
                if roving.active.with_untracked(|active| active.as_deref() != Some(current.as_str())) {
                    roving.active.set(Some(current));
                }
                // Espejo accesible del cielo: el servidor o la base enfocada aquí se enfoca allí.
                if let Some(focus) = kind.with_value(sky_target) {
                    set_sky_focus(Some(focus));
                }
            }
        >
            <span
                class="tree-row__chevron"
                class:tree-row__chevron--open=expanded
                class:tree-row__chevron--none=!expandable
                aria-hidden="true"
                on:click=move |_| {
                    key.with_value(|key| kind.with_value(|kind| toggle(workspace, key, kind)))
                }
            >
                {glyphs::stroke(CHEVRON, 12)}
            </span>
            <span
                class="tree-row__main"
                title=title
                on:click=move |_| {
                    key.with_value(|key| kind.with_value(|kind| activate(workspace, key, kind, expandable)))
                }
            >
                {match row.look {
                    Some((kind, custom, color)) => {
                        // El logo oficial solo sustituye al monograma; el icono elegido manda.
                        match custom.is_none().then(|| logos::engine_logo(kind)).flatten() {
                            Some(svg) => view! {
                                <Logo
                                    svg=Some(svg)
                                    size=15
                                    color=identity(kind, color.as_deref())
                                />
                            }
                            .into_any(),
                            None => view! {
                                <ConnectionIcon engine_kind=kind icon=custom color=color size=15 />
                            }
                            .into_any(),
                        }
                    }
                    None => view! {
                        <span class=format!("tree-icon tree-icon--{}", icon(&row.kind)) aria-hidden="true"></span>
                    }
                    .into_any(),
                }}
                <span class="tree-row__label">{row.label}</span>
                {status.map(|status| view! {
                    <span
                        class=format!("tree-row__status tree-row__status--{}", status.class())
                        title=status.label()
                        aria-hidden="true"
                    ></span>
                })}
                {move || {
                    loading_db
                        .as_ref()
                        .is_some_and(|db| workspace.is_graph_loading(db))
                        .then(|| view! {
                            <span class="tree-row__spinner" role="status" aria-label=move || t("tree.loading_schema")></span>
                        })
                }}
                {row.read_only.then(|| view! {
                    <span class="tree-row__lock" title=move || t("sidebar.read_only") aria-hidden="true">
                        {glyphs::stroke(LOCK, 12)}
                    </span>
                })}
                <span class="tree-row__detail" aria-hidden="true">{detail}</span>
                {row.code.map(|code| view! {
                    <span class="tree-row__code arka-mono" aria-hidden="true">{code}</span>
                })}
                {row.size.map(|size| {
                    let fill = size_percent
                        .map(|percent| format!("--size-fill:{percent}%"))
                        .unwrap_or_default();
                    let title = size_percent
                        .map(|percent| {
                            tf(
                                "tree.size_title",
                                &[("size", &size), ("percent", &percent.to_string())],
                            )
                        })
                        .unwrap_or_else(|| size.clone());
                    view! {
                        <span class="tree-row__size arka-mono" style=fill title=title aria-hidden="true">{size}</span>
                    }
                })}
            </span>
            {connection.map(|id| connection_actions(workspace, id, connection_name, favorite, engine, tabbable))}
        </div>
    }
}

#[component]
pub fn TreeView() -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let shell = expect_context::<Shell>();
    let typed = RwSignal::new(String::new());
    // El filtro recorre todas las tablas: espera a que se deje de escribir.
    let filter = RwSignal::new(String::new());
    let filter_timer = StoredValue::new(None::<TimeoutHandle>);
    let cancel_filter = move || {
        if let Some(timer) = filter_timer.try_get_value().flatten() {
            timer.clear();
        }
    };
    let type_filter = move |text: String| {
        typed.set(text);
        cancel_filter();
        let timer = set_timeout_with_handle(
            move || {
                if let Some(text) = typed.try_get_untracked() {
                    filter.set(text);
                }
            },
            FILTER_DELAY,
        );
        filter_timer.set_value(timer.ok());
    };
    on_cleanup(cancel_filter);
    let scroller = NodeRef::<leptos::html::Div>::new();

    let rows = Memo::new(move |_| {
        workspace.map.with(|map| {
            let servers = map
                .as_ref()
                .map(|map| map.servers.as_slice())
                .unwrap_or(&[]);
            workspace.targets.with(|targets| {
                workspace.catalogs.with(|catalogs| {
                    workspace.expanded.with(|expanded| {
                        filter.with(|filter| {
                            model::rows(servers, targets, catalogs, expanded, filter)
                        })
                    })
                })
            })
        })
    });

    let active = RwSignal::new(None::<String>);
    let tab_key = Memo::new(move |_| {
        rows.with(|rows| {
            let index = active.with(|active| {
                active
                    .as_ref()
                    .and_then(|key| rows.iter().position(|row| &row.key == key))
            });
            keyboard::tab_stop(rows.len(), index).map(|index| rows[index].key.clone())
        })
    });
    let open = Memo::new(move |_| {
        rows.with(|rows| {
            rows.iter()
                .filter(|row| row.expanded)
                .map(|row| row.key.clone())
                .collect()
        })
    });

    /* Filas montadas: las visibles y la tabulable ---------------------------- */

    let compact = Memo::new(move |_| {
        shell
            .settings
            .with(|settings| Preferences::from_settings(settings).density == Density::Compact)
    });
    let offsets = Memo::new(move |_| {
        let compact = compact.get();
        rows.with(|rows| {
            virtual_rows::offsets(rows.iter().map(|row| row_height(&row.kind, compact)))
        })
    });
    let places = Memo::new(move |_| {
        rows.with(|rows| {
            let depths: Vec<u8> = rows.iter().map(|row| row.depth).collect();
            let positions = sibling_positions(&depths);
            offsets.with(|offsets| {
                rows.iter()
                    .enumerate()
                    .map(|(index, row)| {
                        let (position, siblings) = positions[index];
                        let place = Place {
                            index,
                            top: offsets[index],
                            height: offsets[index + 1] - offsets[index],
                            position,
                            siblings,
                        };
                        (row.key.clone(), place)
                    })
                    .collect::<HashMap<_, _>>()
            })
        })
    });
    let viewport = RwSignal::new((0.0_f64, 900.0_f64));
    let measure = move || {
        if let Some(element) = scroller.try_get_untracked().flatten() {
            let next = (
                f64::from(element.scroll_top()),
                (f64::from(element.client_height()) - SCROLL_PADDING).max(24.0),
            );
            if viewport.get_untracked() != next {
                viewport.set(next);
            }
        }
    };
    let resized = window_event_listener(leptos::ev::resize, move |_| measure());
    on_cleanup(move || resized.remove());
    // Al filtrar o plegar, el navegador puede recortar el desplazamiento.
    Effect::new(move |_| {
        rows.track();
        request_animation_frame(measure);
    });
    let mounted = Memo::new(move |_| {
        let (top, height) = viewport.get();
        let keep = tab_key.with(|tab| {
            tab.as_ref()
                .and_then(|key| places.with(|places| places.get(key).map(|place| place.index)))
        });
        offsets.with(|offsets| {
            virtual_rows::mounted(virtual_rows::visible(offsets, top, height), keep)
        })
    });
    let reveal_row = move |index: usize| {
        measure();
        let (top, height) = viewport.get_untracked();
        let target =
            offsets.with_untracked(|offsets| virtual_rows::scroll_to(offsets, index, top, height));
        if let (Some(target), Some(element)) = (target, scroller.try_get_untracked().flatten()) {
            element.set_scroll_top(target.round() as i32);
            measure();
        }
    };

    let roving = Roving {
        tab_key,
        places,
        open,
        active,
        inside: StoredValue::new(false),
    };

    // Patrón ARIA tree (issue #76): flechas, Home/End, Enter/Espacio, expandir y contraer.
    let on_keydown = move |event: web_sys::KeyboardEvent| {
        if event.alt_key() || event.ctrl_key() || event.meta_key() {
            return;
        }
        // Solo las teclas pulsadas sobre una fila; las de sus botones siguen su curso.
        let on_row = event
            .target()
            .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
            .and_then(|element| element.get_attribute("role"))
            .is_some_and(|role| role == "treeitem");
        if !on_row {
            return;
        }
        let (nav_rows, current) = rows.with_untracked(|rows| {
            let nav: Vec<NavRow> = rows
                .iter()
                .map(|row| NavRow {
                    depth: row.depth,
                    expandable: row.expandable,
                    expanded: row.expanded,
                })
                .collect();
            let current = tab_key
                .with_untracked(|tab| {
                    tab.as_ref()
                        .and_then(|key| rows.iter().position(|row| &row.key == key))
                })
                .unwrap_or(0);
            (nav, current)
        });
        let target_row = |index: usize| rows.with_untracked(|rows| rows.get(index).cloned());
        match keyboard::navigate(&nav_rows, current, &event.key()) {
            Nav::Ignore => return,
            Nav::Focus(index) => {
                if let Some(row) = target_row(index) {
                    active.set(Some(row.key));
                    reveal_row(index);
                    focus_row(scroller, index);
                }
            }
            Nav::Expand(index) | Nav::Collapse(index) => {
                if let Some(row) = target_row(index) {
                    toggle(workspace, &row.key, &row.kind);
                }
            }
            Nav::Activate(index) => {
                if let Some(row) = target_row(index) {
                    activate(workspace, &row.key, &row.kind, row.expandable);
                }
            }
        }
        event.prevent_default();
    };

    // ↓ desde el filtro entra en el árbol por la fila tabulable.
    let filter_keydown = move |event: web_sys::KeyboardEvent| {
        if event.key() != "ArrowDown" {
            return;
        }
        let index = rows.with_untracked(|rows| {
            tab_key.with_untracked(|tab| {
                tab.as_ref()
                    .and_then(|key| rows.iter().position(|row| &row.key == key))
            })
        });
        if let Some(index) = index {
            event.prevent_default();
            reveal_row(index);
            focus_row(scroller, index);
        }
    };

    // Lo que se enfoca en el cielo se lleva a la vista en la columna (sin robarle el foco).
    Effect::new(move |_| {
        if sky_focus().with(Option::is_none) {
            return;
        }
        request_animation_frame(move || {
            let Some(root) = scroller.try_get_untracked().flatten() else {
                return;
            };
            let focused_here = web_sys::window()
                .and_then(|window| window.document())
                .and_then(|document| document.active_element())
                .is_some_and(|active| root.contains(Some(&active)));
            if focused_here {
                return;
            }
            let index = sky_focus().with_untracked(|focus| {
                rows.with_untracked(|rows| {
                    rows.iter()
                        .position(|row| sky_matches(sky_target(&row.kind).as_ref(), focus.as_ref()))
                })
            });
            if let Some(index) = index {
                reveal_row(index);
            }
        });
    });

    // La tabla seleccionada en el grafo se lleva a la vista en la columna.
    Effect::new(move |_| {
        // También al quitar el filtro: la selección vuelve a tener su sitio en la lista entera.
        filter.track();
        let Some(selected) = workspace.selected.get() else {
            return;
        };
        request_animation_frame(move || {
            let index = rows.try_with_untracked(|rows| {
                rows.iter().position(|row| {
                    matches!(&row.kind, RowKind::Table(table) | RowKind::View(table) if *table == selected)
                })
            });
            if let Some(index) = index.flatten() {
                reveal_row(index);
            }
        });
    });

    // Conexiones que el filtro no puede ver porque su catálogo aún no se ha leído.
    let unloaded = Memo::new(move |_| {
        workspace.map.with(|map| {
            map.as_ref().map_or(0, |map| {
                workspace.catalogs.with(|catalogs| {
                    map.servers
                        .iter()
                        .filter(|server| !catalogs.contains_key(&server.id))
                        .count()
                })
            })
        })
    });

    view! {
        <div class="column-search">
            <label class="arka-sr-only" for="tree-filter">{move || t("sidebar.filter_label")}</label>
            <input
                id="tree-filter"
                class="field"
                type="search"
                prop:value=move || typed.get()
                on:input=move |event| type_filter(event_target_value(&event))
                aria-describedby="tree-filter-scope"
                on:keydown=filter_keydown
                placeholder=move || t("sidebar.filter_placeholder")
                autocomplete="off"
            />
            <p class="column-search__scope" id="tree-filter-scope" role="status">
                {move || {
                    let count = unloaded.get();
                    (count > 0 && typed.with(|text| !text.trim().is_empty()))
                        .then(|| tf("sidebar.filter_scope", &[("count", &count.to_string())]))
                }}
            </p>
        </div>
        <div
            class="column-scroll tree"
            role="tree"
            aria-label=move || t("sidebar.connections")
            node_ref=scroller
            on:keydown=on_keydown
            on:scroll=move |_| measure()
            on:focusin=move |_| roving.inside.set_value(true)
            on:focusout=move |event: web_sys::FocusEvent| {
                // Si el foco sale a otro elemento fuera del árbol, se olvida. Si se queda en
                // ningún sitio (la fila se ha recreado), se conserva para devolverlo.
                let leaving = event
                    .related_target()
                    .and_then(|target| target.dyn_into::<web_sys::Node>().ok())
                    .is_some_and(|next| {
                        scroller
                            .get_untracked()
                            .is_none_or(|root| !root.contains(Some(&next)))
                    });
                if leaving {
                    roving.inside.set_value(false);
                }
            }
        >
            {move || {
                rows.with(Vec::is_empty).then(|| view! {
                    <div class="column-empty">
                        <p class="column-empty__title">{move || t("sidebar.empty_title")}</p>
                        <p class="column-empty__text">{move || t("sidebar.empty_text")}</p>
                    </div>
                })
            }}
            <div
                class="tree-canvas"
                role="presentation"
                style=move || format!(
                    "height:{}px",
                    offsets.with(|offsets| offsets.last().copied().unwrap_or_default())
                )
            >
                <For
                    each=move || {
                        let mounted = mounted.get();
                        rows.with(|rows| {
                            mounted
                                .into_iter()
                                .filter_map(|index| rows.get(index).cloned())
                                .collect::<Vec<_>>()
                        })
                    }
                    key=identity_key
                    children=move |row| row_view(workspace, roving, row)
                />
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::tree::model::RowStatus;

    fn row(expanded: bool) -> Row {
        Row {
            key: "conn\u{1f}c1".to_owned(),
            depth: 1,
            kind: RowKind::Connection("c1".to_owned()),
            label: "tienda".to_owned(),
            detail: "db.local:5432".to_owned(),
            size: None,
            size_percent: None,
            expandable: true,
            expanded,
            production: true,
            read_only: true,
            look: None,
            favorite: false,
            code: Some("S-01".to_owned()),
            status: Some(RowStatus::Online),
        }
    }

    /// Issue #76: expandir o contraer no cambia la identidad de la fila en `<For>`, así que
    /// el nodo (y su foco) se conserva.
    #[test]
    fn issue_76_expanding_keeps_the_row_identity() {
        assert_eq!(identity_key(&row(false)), identity_key(&row(true)));
        let mut renamed = row(false);
        renamed.label = "blog".to_owned();
        assert_ne!(identity_key(&renamed), identity_key(&row(false)));
    }

    /// Con la lista virtualizada el DOM no tiene todas las filas: la posición se declara.
    #[test]
    fn f_03_2_rows_know_their_position_among_siblings() {
        // Dos grupos: el primero con dos conexiones (la primera con dos tablas); el segundo con una.
        assert_eq!(
            sibling_positions(&[0, 1, 2, 2, 1, 0, 1]),
            [(1, 2), (1, 2), (1, 2), (2, 2), (2, 2), (2, 2), (1, 1)]
        );
        assert!(sibling_positions(&[]).is_empty());
    }

    /// Issue #76: la fila es el elemento enfocable (roving tabindex) y su nombre accesible no
    /// arrastra los nombres de los botones de acción.
    #[test]
    fn issue_76_rows_are_the_focus_target_with_their_own_name() {
        assert_eq!(
            row_aria_label(&row(false)),
            "tienda, S-01, En línea, solo lectura, db.local:5432"
        );
    }

    /// Sin emoji ni glifos Unicode como iconos en la columna (craft floor).
    #[test]
    fn f_03_2_tree_icons_are_drawn_not_glyphs() {
        let source = include_str!("tree_view.rs");
        for glyph in [
            '\u{1f512}',
            '\u{2605}',
            '\u{2606}',
            '\u{270e}',
            '\u{29c9}',
            '\u{2715}',
            '\u{203a}',
        ] {
            assert!(!source.contains(glyph), "glifo {glyph:?} usado como icono");
        }
    }

    #[test]
    fn f_03_6_tree_rows_mirror_servers_and_bases_in_the_sky() {
        assert_eq!(
            sky_target(&RowKind::Connection("c1".to_owned())),
            Some(SkyFocus {
                connection: "c1".to_owned(),
                database: None
            })
        );
        assert_eq!(sky_target(&RowKind::Folder), None);
    }

    #[test]
    fn f_03_6_connection_rows_light_up_for_any_of_their_bases() {
        let server = SkyFocus {
            connection: "c1".to_owned(),
            database: None,
        };
        let base = SkyFocus {
            connection: "c1".to_owned(),
            database: Some("shop".to_owned()),
        };
        assert!(sky_matches(Some(&server), Some(&base)));
        assert!(sky_matches(Some(&base), Some(&base)));
        assert!(!sky_matches(Some(&base), Some(&server)));
        assert!(!sky_matches(None, Some(&base)));
    }

    /// F-01.3: la X de la fila abre el diálogo propio de la app. `window.confirm` no se muestra
    /// en el webview de Tauri (macOS devuelve `false`), así que el borrado no hacía nada.
    #[test]
    fn f_01_3_delete_asks_with_an_in_app_dialog_not_window_confirm() {
        let source = include_str!("tree_view.rs");
        let production = source.split("#[cfg(test)]").next().unwrap_or_default();
        assert!(!production.contains("confirm_with_message"));
        assert!(production.contains("workspace.ask_delete("));
        let screen = include_str!("../map/map_screen.rs");
        assert!(screen.contains("Dialog::Delete(connection)"));
        assert!(screen.contains("<DeleteConnectionDialog"));
    }
}
