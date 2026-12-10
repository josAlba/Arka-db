// SPDX-License-Identifier: GPL-3.0-or-later

use arka_db_contract::PingOutput;
use leptos::prelude::*;

use crate::detached::{self, DetachedFailure, DetachedRoute, DetachedScreen};
use crate::features::map::MapScreen;
use crate::features::query::QuerySessions;
use crate::i18n::{t, tf};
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
            Self::Checking => t("app.engine.checking"),
            Self::Ready(_) => t("app.engine.ready"),
            Self::Browser => t("app.engine.browser"),
            Self::Error(_) => t("app.engine.error"),
        }
    }

    fn text(&self) -> String {
        match self {
            Self::Checking => t("app.engine.connecting").to_owned(),
            Self::Ready(ping) => tf(
                "app.engine.ready_text",
                &[
                    ("app", &ping.app),
                    ("version", &ping.version),
                    ("contract", &ping.contract),
                ],
            ),
            Self::Browser => t("app.engine.browser_text").to_owned(),
            Self::Error(message) => tf("app.engine.error_text", &[("message", message)]),
        }
    }
}

/// Raíz: la ventana independiente de consulta (F-06) o la pantalla completa.
#[component]
pub fn App() -> impl IntoView {
    match detached::current_route() {
        DetachedRoute::Query(query) => view! { <DetachedScreen query=query /> }.into_any(),
        DetachedRoute::Invalid(message) => {
            view! { <DetachedFailure message=t(message).to_owned() /> }.into_any()
        }
        DetachedRoute::None => view! { <MainApp /> }.into_any(),
    }
}

#[component]
fn MainApp() -> impl IntoView {
    // Las sesiones de consulta cuelgan de la raíz: sobreviven a volver al mapa (#55).
    provide_context(QuerySessions::new());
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
            <MapScreen />

            <footer class="app-footer">
                <span class="app-footer__build">{move || tf("app.build", &[("version", env!("CARGO_PKG_VERSION"))])}</span>
                <span class=move || format!("engine-pill engine-pill--{}", engine.get().class())>
                    <span class="engine-pill__dot" aria-hidden="true"></span>
                    {move || engine.get().label()}
                </span>
                <span class="app-footer__engine" role="status" aria-live="polite">
                    {move || engine.get().text()}
                </span>
            </footer>
        </div>
    }
}
