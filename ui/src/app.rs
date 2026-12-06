// SPDX-License-Identifier: GPL-3.0-or-later

use arka_db_contract::PingOutput;
use leptos::prelude::*;

use crate::brand;
use crate::features::map::MapScreen;
use crate::ipc;

#[derive(Debug, Clone, PartialEq)]
enum EngineState {
    Checking,
    Ready(PingOutput),
    Browser,
    Error(String),
}

impl EngineState {
    fn class(&self) -> &'static str {
        match self {
            Self::Checking => "checking",
            Self::Ready(_) => "ready",
            Self::Browser => "browser",
            Self::Error(_) => "error",
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Checking => "Comprobando",
            Self::Ready(_) => "Motor conectado",
            Self::Browser => "Navegador",
            Self::Error(_) => "Sin motor",
        }
    }

    fn text(&self) -> String {
        match self {
            Self::Checking => "Conectando con el motor…".to_owned(),
            Self::Ready(ping) => {
                format!("{} {} · contrato {}", ping.app, ping.version, ping.contract)
            }
            Self::Browser => "Vista de navegador · sin motor Tauri".to_owned(),
            Self::Error(message) => format!("Motor sin respuesta · {message}"),
        }
    }
}

#[component]
pub fn App() -> impl IntoView {
    let engine = RwSignal::new(EngineState::Checking);

    Effect::new(move |_| {
        wasm_bindgen_futures::spawn_local(async move {
            if !ipc::is_tauri() {
                engine.set(EngineState::Browser);
                return;
            }

            match ipc::ping().await {
                Ok(ping) => engine.set(EngineState::Ready(ping)),
                Err(error) => engine.set(EngineState::Error(error.message().to_owned())),
            }
        });
    });

    view! {
        <div class="app-shell">
            <header class="app-header">
                <img
                    class="app-header__mark"
                    src=brand::logo_mark_url()
                    alt=""
                    width="32"
                    height="32"
                />
                <div class="app-header__brand">
                    <span class="app-header__name">"Arka DB"</span>
                    <span class="app-header__tagline">
                        "El gestor de bases de datos que se ve"
                    </span>
                </div>
                <div class="app-header__spacer"></div>
                <span class=move || format!("engine-pill engine-pill--{}", engine.get().class())>
                    <span class="engine-pill__dot" aria-hidden="true"></span>
                    {move || engine.get().label()}
                </span>
            </header>

            <MapScreen />

            <footer class="app-footer">
                <span class="app-footer__build">"0.1.0 · Fundaciones"</span>
                <span class="app-footer__engine" role="status" aria-live="polite">
                    {move || engine.get().text()}
                </span>
            </footer>
        </div>
    }
}
