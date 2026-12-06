// SPDX-License-Identifier: GPL-3.0-or-later

use arka_db_contract::map::{ServerMapDto, ServerNodeDto, ServerStatusDto};
use leptos::prelude::*;

use crate::{brand, ipc};

fn status_label(status: ServerStatusDto) -> &'static str {
    match status {
        ServerStatusDto::Online => "En línea",
        ServerStatusDto::Error => "Error",
        ServerStatusDto::Offline => "Fuera de línea",
    }
}

fn server_row(server: ServerNodeDto) -> impl IntoView {
    let name = server.name.clone();
    let status = status_label(server.status);
    view! {
        <button class="server-row" type="button" aria-label=format!("{}, {}", name, status)>
            <span class="server-row__status" aria-hidden="true"></span>
            <span class="server-row__name">{server.name}</span>
            <span class="server-row__engine">{format!("{:?}", server.engine)}</span>
            <span class="server-row__status-label">{status}</span>
        </button>
    }
}

/// Pantalla de inicio (F-03): columna izquierda con servidores, mapa central sin aristas
/// e inspector. La primera release ya consulta el mapa real mediante IPC.
#[component]
pub fn MapScreen() -> impl IntoView {
    let search = RwSignal::new(String::new());
    let map = RwSignal::new(None::<ServerMapDto>);
    let error = RwSignal::new(None::<String>);
    let reload = RwSignal::new(0_u32);

    Effect::new(move |_| {
        let _ = reload.get();
        if !ipc::is_tauri() {
            return;
        }
        wasm_bindgen_futures::spawn_local(async move {
            match ipc::server_map().await {
                Ok(value) => {
                    error.set(None);
                    map.set(Some(value));
                }
                Err(value) => error.set(Some(value.message().to_owned())),
            }
        });
    });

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
            if let Err(value) = ipc::create_sqlite(name, path).await {
                error.set(Some(value.message().to_owned()));
            } else {
                reload.update(|value| *value = value.saturating_add(1));
            }
        });
    };

    view! {
        <div class="app-body">
            <aside class="server-column" aria-label="Servidores">
                <div class="column-header">
                    <h2>"Servidores"</h2>
                    <span class="count-badge">
                        {move || map.get().map(|value| value.servers.len()).unwrap_or_default()}
                    </span>
                </div>
                <div class="column-search">
                    <label class="arka-sr-only" for="server-search">"Buscar servidores"</label>
                    <input
                        id="server-search"
                        class="field"
                        type="search"
                        prop:value=move || search.get()
                        on:input=move |event| search.set(event_target_value(&event))
                        placeholder="Buscar servidores"
                        autocomplete="off"
                    />
                </div>
                <div class="column-scroll">
                    {move || {
                        let term = search.get().to_lowercase();
                        map.get()
                            .map(|value| {
                                value.servers.into_iter()
                                    .filter(|server| term.is_empty() || server.name.to_lowercase().contains(&term))
                                    .map(server_row)
                                    .collect_view()
                                    .into_any()
                            })
                            .unwrap_or_else(|| view! {
                                <div class="column-empty">
                                    <p class="column-empty__title">"Aún no hay servidores"</p>
                                    <p class="column-empty__text">"Crea una conexión para verla aquí."</p>
                                </div>
                            }.into_any())
                    }}
                </div>
                <div class="column-footer">
                    <button type="button" class="button button--ghost" on:click=create_connection>
                        "+ Nueva conexión SQLite"
                    </button>
                </div>
            </aside>

            <main class="map-canvas arka-canvas" aria-label="Mapa de servidores y bases de datos">
                <div class="map-empty">
                    <img class="map-empty__logo" src=brand::logo_url() alt="Arka DB" width="148" height="148" />
                    <p class="eyebrow">"Mapa de inicio"</p>
                    <h1>"Tu mapa de datos"</h1>
                    <p class="map-empty__lead">
                        "Servidores y bases en un lienzo, " <strong>"sin líneas"</strong>
                    </p>
                    {move || error.get().map(|message| view! {
                        <p class="map-empty__hint" role="alert">{message}</p>
                    })}
                    <button type="button" class="button button--primary" on:click=create_connection>
                        "Crear mi primera conexión SQLite"
                    </button>
                </div>
            </main>

            <aside class="inspector" aria-label="Inspector del servidor">
                <h2 class="inspector__title">"Inspector"</h2>
                <p class="inspector__empty">"Selecciona un servidor para ver su estado."</p>
            </aside>
        </div>
    }
}
