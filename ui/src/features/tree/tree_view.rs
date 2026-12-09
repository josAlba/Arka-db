// SPDX-License-Identifier: GPL-3.0-or-later

//! Columna izquierda: navegador en árbol de conexiones, bases y tablas.

use arka_db_contract::connection::EngineKindDto;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::features::backup::supports_backup;
use crate::features::icons::{identity, ConnectionIcon};
use crate::features::logos::{self, Logo};
use crate::features::map::{Dialog, Workspace};
use crate::features::tree::model::{self, Row, RowKind};
use crate::i18n::{t, tf};
use crate::ipc;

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
) -> impl IntoView {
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
        let (id, name) = (id.clone(), name.clone());
        move |_| {
            let confirmed = web_sys::window().is_some_and(|window| {
                window
                    .confirm_with_message(&tf("sidebar.delete_confirm", &[("name", &name)]))
                    .unwrap_or(false)
            });
            if !confirmed {
                return;
            }

            let open = workspace
                .open
                .with_untracked(|open| open.as_ref().is_some_and(|db| db.connection == id));
            if open {
                workspace.leave();
            }
            let edited = workspace.dialog.with_untracked(|dialog| match dialog {
                Some(Dialog::Edit(open))
                | Some(Dialog::Appearance(open))
                | Some(Dialog::Backup(open)) => open == &id,
                _ => false,
            });
            if edited {
                workspace.dialog.set(None);
            }

            let id = id.clone();
            wasm_bindgen_futures::spawn_local(async move {
                if let Err(error) = ipc::delete_connection(id).await {
                    workspace.error.set(Some(error.message().to_owned()));
                }
                workspace.refresh();
            });
        }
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
                on:click=toggle
            >
                {if favorite { "★" } else { "☆" }}
            </button>
            <button
                type="button"
                class="tree-row__action"
                aria-label=move || t("sidebar.edit")
                title=move || t("sidebar.edit")
                on:click=edit
            >
                "✎"
            </button>
            <button
                type="button"
                class="tree-row__action"
                aria-label=move || t("sidebar.duplicate")
                title=move || t("sidebar.duplicate")
                on:click=duplicate
            >
                "⧉"
            </button>
            {engine.filter(|kind| supports_backup(*kind)).map(|_| view! {
                <button
                    type="button"
                    class="tree-row__action"
                    aria-label=move || t("sidebar.backup")
                    title=move || t("sidebar.backup")
                    on:click=copies
                >
                    <svg viewBox="0 0 24 24" width="14" height="14" aria-hidden="true">
                        <path
                            d="M4 7h16v12H4zM3 4h18v3H3zM9 11h6"
                            fill="none"
                            stroke="currentColor"
                            stroke-width="2"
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
                on:click=delete
            >
                "✕"
            </button>
        </div>
    }
}

fn row_view(workspace: Workspace, row: Row) -> impl IntoView {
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
    let (key, kind) = (row.key.clone(), row.kind.clone());
    let (chevron_key, chevron_kind) = (row.key.clone(), row.kind.clone());
    let expandable = row.expandable;

    let activate = move |_| match &kind {
        RowKind::Table(table) | RowKind::View(table) => workspace.select(table.clone()),
        RowKind::Database(db) => {
            workspace.origin.set((50.0, 50.0));
            workspace.enter(db.clone());
            if !workspace.expanded.with_untracked(|set| set.contains(&key)) {
                toggle(workspace, &key, &kind);
            }
        }
        _ if expandable => toggle(workspace, &key, &kind),
        _ => {}
    };

    let title = row.label.clone();
    let connection = match &row.kind {
        RowKind::Connection(id) => Some(id.clone()),
        _ => None,
    };
    let connection_name = row.label.clone();
    let favorite = row.favorite;
    let size_percent = row.size_percent;
    let engine = row.look.as_ref().map(|(kind, _, _)| *kind);
    view! {
        <div
            class="tree-row"
            class:tree-row--production=row.production
            class:tree-row--selected=selected_class
            role="treeitem"
            attr:aria-level=row.depth + 1
            aria-selected=move || is_selected().to_string()
            aria-expanded=row.expandable.then(|| row.expanded.to_string())
            style=format!("--depth:{}", row.depth)
        >
            <button
                type="button"
                class="tree-row__chevron"
                class:tree-row__chevron--open=row.expanded
                class:tree-row__chevron--none=!row.expandable
                tabindex="-1"
                aria-label=move || t("sidebar.expand")
                on:click=move |_| toggle(workspace, &chevron_key, &chevron_kind)
            >
                "›"
            </button>
            <button type="button" class="tree-row__main" on:click=activate title=title>
                {match row.look {
                    Some((kind, custom, color)) => {
                        // El logo oficial solo sustituye al monograma; el icono elegido manda.
                        match custom.is_none().then(|| logos::engine_logo(kind)).flatten() {
                            Some(svg) => view! {
                                <Logo
                                    svg=Some(svg)
                                    size=16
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
                {move || {
                    loading_db
                        .as_ref()
                        .is_some_and(|db| workspace.is_graph_loading(db))
                        .then(|| view! {
                            <span class="tree-row__spinner" role="status" aria-label="Cargando esquema"></span>
                        })
                }}
                {row.read_only.then(|| view! {
                    <span class="tree-row__lock" title=move || t("sidebar.read_only")>
                        "🔒 " {move || t("sidebar.read_only")}
                    </span>
                })}
                <span class="tree-row__detail">{row.detail}</span>
                {row.size.map(|size| {
                    let fill = size_percent
                        .map(|percent| format!("--size-fill:{percent}%"))
                        .unwrap_or_default();
                    let title = size_percent
                        .map(|percent| format!("{size} · {percent} % del mayor de la carpeta"))
                        .unwrap_or_else(|| size.clone());
                    view! {
                        <span class="tree-row__size" style=fill title=title>{size}</span>
                    }
                })}
            </button>
            {connection.map(|id| connection_actions(workspace, id, connection_name, favorite, engine))}
        </div>
    }
}

#[component]
pub fn TreeView() -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let filter = RwSignal::new(String::new());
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

    // La tabla seleccionada en el grafo se lleva a la vista en la columna.
    Effect::new(move |_| {
        if workspace.selected.get().is_none() {
            return;
        }
        request_animation_frame(move || {
            let Some(element) = scroller
                .get_untracked()
                .and_then(|root| root.query_selector(".tree-row--selected").ok().flatten())
            else {
                return;
            };
            let options = web_sys::ScrollIntoViewOptions::new();
            options.set_block(web_sys::ScrollLogicalPosition::Nearest);
            if let Ok(element) = element.dyn_into::<web_sys::Element>() {
                element.scroll_into_view_with_scroll_into_view_options(&options);
            }
        });
    });

    view! {
        <div class="column-search">
            <label class="arka-sr-only" for="tree-filter">{move || t("sidebar.filter_label")}</label>
            <input
                id="tree-filter"
                class="field"
                type="search"
                prop:value=move || filter.get()
                on:input=move |event| filter.set(event_target_value(&event))
                placeholder=move || t("sidebar.filter_placeholder")
                autocomplete="off"
            />
        </div>
        <div class="column-scroll tree" role="tree" aria-label=move || t("sidebar.connections") node_ref=scroller>
            {move || {
                rows.with(Vec::is_empty).then(|| view! {
                    <div class="column-empty">
                        <p class="column-empty__title">{t("sidebar.empty_title")}</p>
                        <p class="column-empty__text">{t("sidebar.empty_text")}</p>
                    </div>
                })
            }}
            <For each=move || rows.get() key=|row| row.clone() children=move |row| row_view(workspace, row) />
        </div>
    }
}
