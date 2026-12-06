// SPDX-License-Identifier: GPL-3.0-or-later

use leptos::prelude::*;

use crate::brand;

/// Pantalla de inicio (F-03): columna izquierda con servidores, mapa central sin aristas
/// e inspector. En las fundaciones muestra el estado vacío: todavía no hay conexiones.
#[component]
pub fn MapScreen() -> impl IntoView {
    let search = RwSignal::new(String::new());

    view! {
        <div class="app-body">
            <aside class="server-column" aria-label="Servidores">
                <div class="column-header">
                    <h2>"Servidores"</h2>
                    <span class="count-badge" aria-label="0 servidores">"0"</span>
                </div>

                <div class="column-search">
                    <label class="arka-sr-only" for="server-search">"Buscar servidores"</label>
                    <input
                        id="server-search"
                        class="field"
                        type="search"
                        prop:value=move || search.get()
                        on:input=move |event| search.set(event_target_value(&event))
                        placeholder="Buscar por nombre, host o motor"
                        autocomplete="off"
                    />
                </div>

                <div class="column-scroll">
                    <div class="column-empty">
                        <p class="column-empty__title">"Aún no hay servidores"</p>
                        <p class="column-empty__text">
                            "Crea una conexión y aparecerá aquí, agrupada por entorno."
                        </p>
                    </div>
                </div>

                <div class="column-footer">
                    <button
                        type="button"
                        class="button button--ghost"
                        disabled
                        title="Disponible en la siguiente entrega"
                    >
                        "+ Nueva conexión"
                    </button>
                </div>
            </aside>

            <main class="map-canvas arka-canvas" aria-label="Mapa de servidores y bases de datos">
                <div class="map-empty">
                    <img
                        class="map-empty__logo"
                        src=brand::logo_url()
                        alt="Arka DB"
                        width="148"
                        height="148"
                    />
                    <p class="eyebrow">"Mapa de inicio"</p>
                    <h1>"Tu mapa de datos"</h1>
                    <p class="map-empty__lead">
                        "Servidores y bases en un lienzo, "
                        <strong>"sin líneas"</strong>
                        ": el estado se lee por color, insignia y posición."
                    </p>
                    <button
                        type="button"
                        class="button button--primary"
                        disabled
                        aria-describedby="map-empty-hint"
                        title="Disponible en la siguiente entrega"
                    >
                        "Crear mi primera conexión"
                    </button>
                    <p class="map-empty__hint" id="map-empty-hint">
                        "Fundaciones 0.1.0 · SQLite será el primer motor conectado."
                    </p>
                </div>
            </main>

            <aside class="inspector" aria-label="Inspector del servidor">
                <h2 class="inspector__title">"Inspector"</h2>
                <p class="inspector__empty">
                    "Selecciona un servidor para ver salud, versiones, conexiones y consultas."
                </p>
                <dl class="inspector__facts">
                    <div><dt>"Selección"</dt><dd>"Ninguna"</dd></div>
                    <div><dt>"Modo"</dt><dd>"—"</dd></div>
                    <div><dt>"Último error"</dt><dd>"—"</dd></div>
                </dl>
            </aside>
        </div>
    }
}
