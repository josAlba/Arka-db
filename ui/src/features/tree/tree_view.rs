// SPDX-License-Identifier: GPL-3.0-or-later

//! Columna izquierda: navegador en árbol de conexiones, bases y tablas.

use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::features::icons::ConnectionIcon;
use crate::features::map::{Dialog, Workspace};
use crate::features::tree::model::{self, Row, RowKind};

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

fn row_view(workspace: Workspace, row: Row) -> impl IntoView {
    let selected_table = match &row.kind {
        RowKind::Table(table) | RowKind::View(table) => Some(table.clone()),
        _ => None,
    };
    let selected_db = match &row.kind {
        RowKind::Database(db) => Some(db.clone()),
        _ => None,
    };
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
    let edit = match &row.kind {
        RowKind::Connection(id) => Some(id.clone()),
        _ => None,
    };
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
                aria-label="Expandir o contraer"
                on:click=move |_| toggle(workspace, &chevron_key, &chevron_kind)
            >
                "›"
            </button>
            <button type="button" class="tree-row__main" on:click=activate title=title>
                {match row.look {
                    Some((kind, custom, color)) => view! {
                        <ConnectionIcon engine_kind=kind icon=custom color=color size=15 />
                    }
                    .into_any(),
                    None => view! {
                        <span class=format!("tree-icon tree-icon--{}", icon(&row.kind)) aria-hidden="true"></span>
                    }
                    .into_any(),
                }}
                <span class="tree-row__label">{row.label}</span>
                <span class="tree-row__detail">{row.detail}</span>
                {row.size.map(|size| view! { <span class="tree-row__size">{size}</span> })}
            </button>
            {edit.map(|id| view! {
                <button
                    type="button"
                    class="tree-row__edit"
                    title="Cambiar color e icono"
                    aria-label="Cambiar color e icono"
                    on:click=move |_| workspace.dialog.set(Some(Dialog::Appearance(id.clone())))
                >
                    "✎"
                </button>
            })}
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
            <label class="arka-sr-only" for="tree-filter">"Filtrar conexiones y tablas"</label>
            <input
                id="tree-filter"
                class="field"
                type="search"
                prop:value=move || filter.get()
                on:input=move |event| filter.set(event_target_value(&event))
                placeholder="Filtrar conexiones y tablas"
                autocomplete="off"
            />
        </div>
        <div class="column-scroll tree" role="tree" aria-label="Conexiones" node_ref=scroller>
            {move || {
                rows.with(Vec::is_empty).then(|| view! {
                    <div class="column-empty">
                        <p class="column-empty__title">"Nada que mostrar"</p>
                        <p class="column-empty__text">"Crea una conexión para verla aquí."</p>
                    </div>
                })
            }}
            <For each=move || rows.get() key=|row| row.clone() children=move |row| row_view(workspace, row) />
        </div>
    }
}
