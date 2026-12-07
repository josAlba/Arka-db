// SPDX-License-Identifier: GPL-3.0-or-later

use leptos::prelude::*;

use super::constellation::Constellation;
use crate::features::map::Workspace;
use crate::features::schema::SchemaView;
use crate::features::tree::TreeView;
use crate::{brand, ipc};

/// Pantalla principal: árbol a la izquierda y, al centro, el mapa de bases (F-03) o,
/// tras el zoom, el grafo de tablas (F-04).
#[component]
pub fn MapScreen() -> impl IntoView {
    let workspace = Workspace::new();
    provide_context(workspace);
    Effect::new(move |_| workspace.refresh());

    let create_connection = move |_| {
        let Some(window) = web_sys::window() else {
            return;
        };
        let Ok(Some(name)) = window.prompt_with_message("Nombre de la conexión") else {
            return;
        };
        let Ok(Some(path)) = window.prompt_with_message("Ruta del archivo SQLite") else {
            return;
        };
        wasm_bindgen_futures::spawn_local(async move {
            match ipc::create_sqlite(name, path).await {
                Ok(_) => workspace.refresh(),
                Err(error) => workspace.error.set(Some(error.message().to_owned())),
            }
        });
    };

    let has_servers = Memo::new(move |_| {
        workspace
            .map
            .with(|map| map.as_ref().is_some_and(|map| !map.servers.is_empty()))
    });
    let is_open = Memo::new(move |_| workspace.open.with(Option::is_some));
    let origin = move || {
        let (x, y) = workspace.origin.get();
        format!("--origin:{x:.1}% {y:.1}%")
    };

    view! {
        <div class="app-body">
            <aside class="server-column" aria-label="Servidores">
                <div class="column-header">
                    <h2>"Servidores"</h2>
                    <span class="count-badge">
                        {move || workspace.map.with(|map| map.as_ref().map_or(0, |map| map.servers.len()))}
                    </span>
                </div>
                <TreeView />
                <div class="column-footer">
                    <button type="button" class="button button--ghost" on:click=create_connection>
                        "+ Nueva conexión SQLite"
                    </button>
                </div>
            </aside>

            <main class="stage arka-canvas" style=origin>
                <div
                    class="stage__layer stage__map"
                    class:stage__map--behind=move || is_open.get()
                    aria-label="Mapa de servidores y bases de datos"
                >
                    <Show
                        when=move || has_servers.get()
                        fallback=move || view! {
                            <div class="map-empty">
                                <img class="map-empty__logo" src=brand::logo_url() alt="Arka DB" width="148" height="148" />
                                <h1>"Tu mapa de datos"</h1>
                                <p class="map-empty__lead">"Crea una conexión para ver tus bases aquí."</p>
                                <button type="button" class="button button--primary" on:click=create_connection>
                                    "Crear mi primera conexión SQLite"
                                </button>
                            </div>
                        }
                    >
                        <Constellation />
                    </Show>
                </div>
                <Show when=move || is_open.get()>
                    <div class="stage__layer stage__schema">
                        <SchemaView />
                    </div>
                </Show>
                {move || workspace.error.get().map(|message| view! {
                    <p class="stage__error" role="alert">{message}</p>
                })}
            </main>
        </div>
    }
}
