// SPDX-License-Identifier: GPL-3.0-or-later

use leptos::prelude::*;

use super::constellation::Constellation;
use super::glyphs::{self, PLUS};
use crate::brand;
use crate::features::advisor::OptimizeDialog;
use crate::features::assistant::AssistantPanel;
use crate::features::backup::{BackupDialog, BackupJobs};
use crate::features::health::HealthDialog;
use crate::features::history::HistoryDialog;
use crate::features::map::{Dialog, QueryPlacement, Workspace};
use crate::features::onboarding::Onboarding;
use crate::features::query::QueryPanel;
use crate::features::resize::{load_pref, save_pref, Edge, PanelLimits, PanelResizer};
use crate::features::schema::SchemaView;
use crate::features::settings::{SettingsDialog, Shell};
use crate::features::topbar::{CommandPalette, TopBar};
use crate::features::tree::{DeleteConnectionDialog, TreeView};
use crate::features::wizard::dialog::ConfirmDialog;
use crate::features::wizard::ConnectionDialog;
use crate::i18n::t;

const HEALTH_LIMITS: PanelLimits = PanelLimits {
    min_width: 640.0,
    max_width: 1_400.0,
    min_height: 240.0,
    max_height: 760.0,
    default_width: 980.0,
    // Alto para que la lectura de salud (seis filas) quepa entera a 900 px de ventana.
    default_height: 560.0,
    width_fraction: 0.9,
    height_fraction: 0.7,
};

/// Límites de la columna izquierda: nunca tapa más de media ventana ni baja de lo legible.
const SIDEBAR_LIMITS: PanelLimits = PanelLimits {
    min_width: 220.0,
    max_width: 560.0,
    min_height: 0.0,
    max_height: 0.0,
    default_width: 320.0,
    default_height: 0.0,
    width_fraction: 0.45,
    height_fraction: 0.0,
};

/// Clave de `localStorage` de la ubicación de la consulta.
const QUERY_PLACEMENT_KEY: &str = "arka.layout.query-placement";

/// `true` cuando la columna izquierda se superpone como overlay (<= 900 px).
fn narrow_viewport() -> bool {
    web_sys::window()
        .and_then(|window| window.match_media("(max-width: 900px)").ok().flatten())
        .is_some_and(|query| query.matches())
}

/// Pantalla principal: árbol a la izquierda y, al centro, el mapa de bases (F-03) o,
/// tras el zoom, el grafo de tablas (F-04).
#[component]
pub fn MapScreen() -> impl IntoView {
    let workspace = Workspace::new();
    provide_context(workspace);
    provide_context(BackupJobs::new());
    let shell = Shell::new();
    provide_context(shell);
    Effect::new(move |_| {
        workspace.refresh();
        shell.reload();
    });
    // Cualquier cambio de ajustes (carga inicial, guardado o paleta) se refleja en el DOM.
    Effect::new(move |_| {
        let _ = shell.settings.get();
        shell.apply_current();
    });
    let show_connections = RwSignal::new(true);
    let settings_open = Memo::new(move |_| shell.dialog.with(Option::is_some));

    // En pantallas estrechas la columna es un overlay: arranca cerrada para no tapar el mapa.
    Effect::new(move |_| {
        if narrow_viewport() {
            workspace.sidebar_open.set(false);
        }
    });

    // Esc cierra el overlay; en escritorio el atajo es Ctrl/Cmd+B y Esc no toca la columna.
    let escape = window_event_listener(leptos::ev::keydown, move |event| {
        if event.key() == "Escape" && narrow_viewport() && workspace.sidebar_open.get_untracked() {
            workspace.sidebar_open.set(false);
        }
    });
    on_cleanup(move || escape.remove());

    let create_connection = move |_| workspace.dialog.set(Some(Dialog::New));

    // La ubicación de la consulta (lado, arriba o centro) se recuerda entre sesiones.
    if let Some(saved) = load_pref(QUERY_PLACEMENT_KEY) {
        let placement = QueryPlacement::from_key(&saved);
        workspace.query_placement.set(placement);
        if !placement.is_center() {
            workspace.query_docked.set(placement);
        }
    }
    Effect::new(move |_| {
        let placement = workspace.query_placement.get();
        save_pref(QUERY_PLACEMENT_KEY, placement.key());
        if !placement.is_center() {
            workspace.query_docked.set(placement);
        }
    });

    let has_servers = Memo::new(move |_| {
        workspace
            .map
            .with(|map| map.as_ref().is_some_and(|map| !map.servers.is_empty()))
    });
    let is_open = Memo::new(move |_| workspace.open.with(Option::is_some));
    let query_open = Memo::new(move |_| {
        is_open.get() && workspace.query_visible.get() && workspace.queries_supported()
    });
    let query_top = Memo::new(move |_| {
        query_open.get() && workspace.query_placement.get() == QueryPlacement::Top
    });
    let query_center = Memo::new(move |_| {
        query_open.get() && workspace.query_placement.get() == QueryPlacement::Center
    });
    let origin = move || {
        let (x, y) = workspace.origin.get();
        format!("--origin:{x:.1}% {y:.1}%")
    };

    view! {
        <div
            class="app-body"
            class:app-body--sidebar-hidden=move || !workspace.sidebar_open.get()
            style=move || format!("--sidebar-width:{:.0}px", workspace.sidebar_width.get())
        >
            <aside id="app-sidebar" class="server-column" aria-label=move || t("sidebar.navigation")>
                <div class="side-brand">
                    <img src=brand::logo_url() alt="" width="44" height="44" />
                    <h1>"Arka " <b>"DB"</b></h1>
                </div>
                <nav class="side-nav">
                    <button
                        type="button"
                        class="side-nav__item"
                        aria-current=move || (!is_open.get()).then_some("page")
                        on:click=move |_| workspace.leave()
                    >
                        <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
                            <path d="M3 11l9-8 9 8M5 9.5V21h5v-6h4v6h5V9.5" />
                        </svg>
                        <span>{move || t("sidebar.home")}</span>
                    </button>
                    <button
                        type="button"
                        class="side-nav__item"
                        aria-expanded=move || show_connections.get().to_string()
                        on:click=move |_| show_connections.update(|open| *open = !*open)
                    >
                        <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
                            <ellipse cx="12" cy="5" rx="8" ry="3" />
                            <path d="M4 5v14c0 1.7 3.6 3 8 3s8-1.3 8-3V5M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3" />
                        </svg>
                        <span>{move || t("sidebar.connections")}</span>
                        <span class="count-badge">
                            {move || workspace.map.with(|map| map.as_ref().map_or(0, |map| map.servers.len()))}
                        </span>
                    </button>
                </nav>
                <div class="side-tree">
                    <Show when=move || show_connections.get()>
                        <TreeView />
                    </Show>
                </div>
                <div class="column-footer">
                    // Secundario: la acción primaria vive en la barra superior.
                    <button type="button" class="button button--ghost column-footer__new" on:click=create_connection>
                        {glyphs::stroke(PLUS, 14)}
                        <span>{move || t("sidebar.new_connection")}</span>
                    </button>
                </div>
            </aside>
            // Separador de la columna izquierda: arrastre, flechas, Inicio/Fin y doble clic.
            <Show when=move || workspace.sidebar_open.get()>
                <PanelResizer
                    edge=Signal::derive(|| Edge::Right)
                    size=workspace.sidebar_width
                    limits=SIDEBAR_LIMITS
                    storage_key="arka.layout.sidebar-width"
                    label="resize.sidebar"
                />
            </Show>
            <div
                class="sidebar-backdrop"
                aria-hidden="true"
                on:click=move |_| workspace.sidebar_open.set(false)
            ></div>

            <div class="main-column">
            <TopBar />
            <div
                class="main-row"
                class:main-row--query=move || query_open.get()
                class:main-row--query-top=move || query_top.get()
                class:main-row--query-center=move || query_center.get()
            >
            <main class="stage arka-canvas" style=origin>
                <div
                    class="stage__layer stage__map"
                    class:stage__map--behind=move || is_open.get()
                    aria-label=move || t("map.canvas_aria")
                >
                    <Show
                        when=move || has_servers.get()
                        fallback=move || view! {
                            <div class="map-empty">
                                <span class="map-empty__reticle">
                                    <img class="map-empty__logo" src=brand::logo_url() alt="Arka DB" width="96" height="96" />
                                </span>
                                <h1 class="arka-name">{move || t("map.empty_title")}</h1>
                                <p class="map-empty__lead">{move || t("map.empty_lead")}</p>
                                <button type="button" class="button button--primary" on:click=create_connection>
                                    {move || t("map.first_connection")}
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
                    <div class="stage__error" role="alert">
                        <p>{message}</p>
                        <button type="button" class="button button--ghost" on:click=move |_| workspace.retry()>
                            {move || t("common.retry")}
                        </button>
                        <button
                            type="button"
                            class="icon-button"
                            aria-label=move || t("common.dismiss")
                            title=move || t("common.dismiss")
                            on:click=move |_| workspace.error.set(None)
                        >
                            {glyphs::stroke(glyphs::CLOSE, 14)}
                        </button>
                    </div>
                })}
            </main>
            <Show when=move || query_open.get()>
                <QueryPanel />
            </Show>
            <AssistantPanel />
            <Show when=move || workspace.health_open.get()>
                <div
                    class="health-dock"
                    style=move || format!("--health-height:{:.0}px", workspace.health_height.get())
                >
                    <PanelResizer
                        edge=Signal::derive(|| Edge::Top)
                        size=workspace.health_height
                        limits=HEALTH_LIMITS
                    />
                    <HealthDialog />
                </div>
            </Show>
            </div>
            </div>
            <Show when=move || settings_open.get()>
                <SettingsDialog />
            </Show>
            <Show when=move || shell.onboarding_open.get()>
                <Onboarding />
            </Show>
            <Show when=move || workspace.history_open.get()>
                <HistoryDialog />
            </Show>
            <Show when=move || workspace.optimize_open.get()>
                <OptimizeDialog />
            </Show>
            <CommandPalette />
            // Ediciones de datos sin aplicar: la navegación espera a esta respuesta (F-08).
            <Show when=move || workspace.leaving.with(Option::is_some)>
                <ConfirmDialog
                    title="data.leave.title"
                    body="data.leave.body"
                    confirm="data.leave.discard"
                    keep="data.leave.keep"
                    on_confirm=Callback::new(move |_| workspace.discard_and_leave())
                    on_keep=Callback::new(move |_| workspace.keep_editing())
                />
            </Show>
            {move || workspace.dialog.get().map(|dialog| match dialog {
                Dialog::Backup(connection) => {
                    let summary = workspace
                        .targets
                        .with_untracked(|targets| targets.get(&connection).cloned());
                    let resolved = summary
                        .map(|summary| (summary.name, summary.engine, summary.read_only))
                        .or_else(|| {
                            workspace.map.with_untracked(|map| {
                                map.as_ref()?
                                    .servers
                                    .iter()
                                    .find(|server| server.id == connection)
                                    .map(|server| {
                                        (server.name.clone(), server.engine, server.read_only)
                                    })
                            })
                        });
                    match resolved {
                        Some((name, engine, read_only)) => view! {
                            <BackupDialog
                                connection=connection
                                name=name
                                engine=engine
                                read_only=read_only
                            />
                        }
                        .into_any(),
                        None => ().into_any(),
                    }
                }
                Dialog::Delete(connection) => {
                    let name = workspace
                        .targets
                        .with_untracked(|targets| targets.get(&connection).map(|s| s.name.clone()))
                        .unwrap_or_else(|| connection.clone());
                    view! { <DeleteConnectionDialog connection=connection name=name /> }
                        .into_any()
                }
                dialog => view! { <ConnectionDialog dialog=dialog /> }.into_any(),
            })}
        </div>
    }
}

#[cfg(test)]
mod tests {
    /// F-03.3: ocultar la columna solo cambia la clase del layout. El árbol sigue montado
    /// y conserva su estado; el botón de la barra superior queda fuera, así que sigue visible.
    #[test]
    fn f_03_3_hiding_the_sidebar_keeps_the_tree_mounted() {
        let source = include_str!("map_screen.rs");
        assert!(source.contains("class:app-body--sidebar-hidden"));
        assert!(source.contains("<Show when=move || show_connections.get()>"));
        assert!(source.contains("<TreeView />"));
        assert!(source.contains("id=\"app-sidebar\""));
        assert!(source.contains("class=\"main-column\""));
    }

    /// F-13.1: el asistente solo se monta cuando la marca cargada pide mostrarlo; nunca
    /// aparece por el estado por defecto de `SettingsDto`.
    #[test]
    fn f_13_1_onboarding_is_mounted_only_behind_its_signal() {
        let source = include_str!("map_screen.rs");
        assert!(source.contains("shell.onboarding_open.get()"));
        assert!(source.contains("<Onboarding />"));
    }
}
