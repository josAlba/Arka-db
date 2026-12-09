// SPDX-License-Identifier: GPL-3.0-or-later

//! Mapa de inicio (F-03): bases de datos agrupadas por servidor, **sin aristas ni nodo central**.

use arka_db_contract::map::{DatabaseNodeDto, ServerNodeDto, ServerStatusDto};
use leptos::prelude::*;

use crate::features::icons::{engine, identity, ConnectionIcon};
use crate::features::logos::{self, Logo};
use crate::features::map::{Dialog, Workspace};
use crate::features::tree::model::{display_environment_label, environment_label, DbRef};

/// Posición del clic en % del lienzo, para que el zoom entre justo por esa base.
fn click_origin(event: &web_sys::MouseEvent) -> (f64, f64) {
    use wasm_bindgen::JsCast;

    let canvas = event
        .current_target()
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
        .and_then(|element| element.closest(".stage").ok().flatten());
    match canvas.map(|canvas| canvas.get_bounding_client_rect()) {
        // Con teclado no hay coordenadas: se entra por el centro.
        Some(rect) if rect.width() > 0.0 && event.client_x() != 0 => (
            (f64::from(event.client_x()) - rect.left()) / rect.width() * 100.0,
            (f64::from(event.client_y()) - rect.top()) / rect.height() * 100.0,
        ),
        _ => (50.0, 50.0),
    }
}

/// Con muchas conexiones las tarjetas se compactan para que sigan viéndose de un vistazo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Density {
    Roomy,
    Compact,
}

impl Density {
    fn for_servers(count: usize) -> Self {
        if count > 4 {
            Self::Compact
        } else {
            Self::Roomy
        }
    }

    /// Bases visibles por tarjeta antes de plegar el resto.
    fn visible_databases(self) -> usize {
        match self {
            Self::Roomy => 3,
            Self::Compact => 2,
        }
    }
}

fn enter(workspace: Workspace, connection: &str, database: &str, event: &web_sys::MouseEvent) {
    workspace.origin.set(click_origin(event));
    workspace.enter(DbRef {
        connection: connection.to_owned(),
        database: database.to_owned(),
    });
}

fn more_label(hidden: usize) -> String {
    let noun = if hidden == 1 { "base" } else { "bases" };
    format!("+{hidden} {noun}")
}

fn database_chip(
    workspace: Workspace,
    connection: String,
    database: DatabaseNodeDto,
    order: usize,
) -> impl IntoView {
    let objects = database.tables + database.views;
    let label = format!(
        "{}, {} tablas y {} vistas. Abrir grafo",
        database.name, database.tables, database.views
    );
    let name = database.name.clone();
    view! {
        <button
            type="button"
            class="db-chip"
            style=format!("--order:{order}")
            aria-label=label
            on:click=move |event| enter(workspace, &connection, &name, &event)
        >
            <span class="db-chip__icon" aria-hidden="true"></span>
            <span class="db-chip__name">{database.name}</span>
            <span class="db-chip__count">{format!("({objects})")}</span>
        </button>
    }
}

/// Cilindro de datos propio, teñido con el color de identidad.
///
/// El degradado de volumen vive dentro de este SVG: el mapa no dibuja ningún trazo
/// que una tarjetas (F-03.1/ADR-0004). Solo se conservan los anillos de contención
/// del propio cilindro. El logo del motor se superpone con HTML, no con un trazo.
fn cylinder(order: usize) -> impl IntoView {
    let shade_id = format!("cyl-shade-{order}");
    let shade_fill = format!("url(#{shade_id})");
    let disc = |top: u32| {
        let side = format!("M10 {top} v26 a50 17 0 0 0 100 0 v-26 a50 17 0 0 1 -100 0 z");
        let fill = shade_fill.clone();
        view! {
            <path class="cyl__side" d=side.clone()></path>
            <path d=side fill=fill></path>
            <ellipse class="cyl__top" cx="60" cy=top rx="50" ry="17"></ellipse>
            <circle class="cyl__led" cx="96" cy=top + 25 r="2.5"></circle>
        }
    };
    view! {
        <svg class="cyl" viewBox="-10 0 140 170" aria-hidden="true">
            <defs>
                <linearGradient id=shade_id x1="0" x2="1" y1="0" y2="0">
                    <stop offset="0" stop-color="#000" stop-opacity="0.45"></stop>
                    <stop offset="0.35" stop-color="#fff" stop-opacity="0.18"></stop>
                    <stop offset="1" stop-color="#000" stop-opacity="0.55"></stop>
                </linearGradient>
            </defs>
            <ellipse class="cyl__ring" cx="60" cy="136" rx="66" ry="24"></ellipse>
            <ellipse class="cyl__ring cyl__ring--wave" cx="60" cy="136" rx="66" ry="24"></ellipse>
            <g class="cyl__body">
                {disc(98)}
                {disc(66)}
                {disc(34)}
            </g>
        </svg>
    }
}

/// Barras de señal según la latencia medida al leer el catálogo.
fn signal_level(latency_ms: u32) -> usize {
    match latency_ms {
        0..=50 => 5,
        51..=150 => 4,
        151..=400 => 3,
        401..=1000 => 2,
        _ => 1,
    }
}

fn cluster(
    workspace: Workspace,
    server: ServerNodeDto,
    first: usize,
    density: Density,
) -> impl IntoView {
    let (_, engine_name, _) = engine(server.engine);
    let logo = logos::engine_logo(server.engine);
    let (color, icon, environment_label, read_only) = workspace.targets.with_untracked(|targets| {
        targets
            .get(&server.id)
            .map(|summary| {
                (
                    summary.color.clone(),
                    summary.icon.clone(),
                    display_environment_label(
                        summary.environment,
                        summary.environment_label.as_deref(),
                    ),
                    summary.read_only,
                )
            })
            .unwrap_or_else(|| {
                (
                    None,
                    None,
                    environment_label(server.environment).to_owned(),
                    server.read_only,
                )
            })
    });
    let accent = identity(server.engine, color.as_deref());
    let logo_color = accent.clone();
    let online = server.status == ServerStatusDto::Online;
    let status = match server.status {
        ServerStatusDto::Online => "En línea",
        ServerStatusDto::Error => "Error",
        ServerStatusDto::Offline => "Sin conexión",
    };
    let label = format!("{}, {engine_name}, {status}", server.name);
    let edited = server.id.clone();
    let connection = server.id.clone();
    let primary = server
        .databases
        .first()
        .map(|database| database.name.clone())
        .or_else(|| {
            // Si el snapshot del mapa falló pero el catálogo ya está cargado, la tarjeta
            // sigue pudiendo abrir su primera base.
            workspace.catalogs.with_untracked(|catalogs| {
                catalogs.get(&connection).and_then(|snapshot| {
                    snapshot
                        .databases
                        .first()
                        .map(|database| database.name.clone())
                })
            })
        });
    let has_primary = primary.is_some();
    let open_label = format!("Abrir {label}");
    let title_primary = primary.clone();
    let title_connection = connection.clone();
    let core_primary = primary;
    let level = server.latency_ms.filter(|_| online).map_or(0, signal_level);
    let latency = server
        .latency_ms
        .filter(|_| online)
        .map(|value| format!("{value} ms"));
    let visible = density.visible_databases();
    let hidden = server.databases.len().saturating_sub(visible);
    let all = RwSignal::new(false);
    let databases = StoredValue::new(server.databases);
    let id = server.id;

    view! {
        <section
            class="cluster"
            class:cluster--down=!online
            style=format!("--identity:{accent};--order:{first}")
            aria-label=label
        >
            <header class="cluster__header">
                <span class="cluster__dot" aria-hidden="true"></span>
                <button
                    type="button"
                    class="cluster__title cluster__title--button"
                    disabled=!has_primary
                    aria-label=open_label
                    on:click=move |event| {
                        if let Some(database) = &title_primary {
                            enter(workspace, &title_connection, database, &event);
                        }
                    }
                >
                    <strong>
                        {match icon {
                            Some(custom) => view! {
                                <ConnectionIcon
                                    engine_kind=server.engine
                                    icon=Some(custom)
                                    color=color
                                    size=16
                                />
                            }
                            .into_any(),
                            None => match logo {
                                Some(svg) => view! {
                                    <Logo svg=Some(svg) size=20 color=logo_color />
                                }
                                .into_any(),
                                None => view! {
                                    <ConnectionIcon engine_kind=server.engine color=color size=16 />
                                }
                                .into_any(),
                            },
                        }}
                        {server.name}
                    </strong>
                    <span class="cluster__meta">
                        {format!("{engine_name} · {environment_label} · {status}")}
                    </span>
                    {read_only.then(|| view! { <span class="cluster__lock">"🔒 Solo lectura"</span> })}
                </button>
                <div class="cluster__signal" title="Latencia">
                    <span class="cluster__bars" aria-hidden="true">
                        {(1..=5)
                            .map(|bar| view! {
                                <i class:is-on=bar <= level style=format!("--bar:{bar}")></i>
                            })
                            .collect_view()}
                    </span>
                    <span>{latency}</span>
                </div>
                <button
                    type="button"
                    class="cluster__edit"
                    title="Cambiar color e icono"
                    aria-label="Cambiar color e icono"
                    on:click=move |_| workspace.dialog.set(Some(Dialog::Appearance(edited.clone())))
                >
                    "✎"
                </button>
            </header>
            {server.last_error.map(|message| view! { <p class="cluster__error">{message}</p> })}
            {(!online && !has_primary).then(|| view! {
                <button
                    type="button"
                    class="cluster__retry"
                    on:click=move |_| workspace.refresh()
                >
                    "Reintentar"
                </button>
            })}
            <div class="cluster__body">
                <div class="cluster__chips">
                    {move || {
                        let shown = if all.get() { usize::MAX } else { visible };
                        databases
                            .get_value()
                            .into_iter()
                            .take(shown)
                            .enumerate()
                            .map(|(index, database)| {
                                database_chip(workspace, id.clone(), database, first + index)
                            })
                            .collect_view()
                    }}
                    {(hidden > 0).then(|| view! {
                        <button type="button" class="db-more" on:click=move |_| all.update(|v| *v = !*v)>
                            {move || if all.get() { "Ver menos".to_owned() } else { more_label(hidden) }}
                        </button>
                    })}
                </div>
                <button
                    type="button"
                    class="cluster__core"
                    tabindex="-1"
                    aria-hidden="true"
                    on:click=move |event| {
                        if let Some(database) = &core_primary {
                            enter(workspace, &connection, database, &event);
                        }
                    }
                >
                    {cylinder(first)}
                    {logo.map(|svg| view! {
                        <Logo
                            svg=Some(svg)
                            size=48
                            class="engine-logo cyl__logo"
                            color="var(--brand-50)".to_owned()
                        />
                    })}
                </button>
            </div>
        </section>
    }
}

#[component]
pub fn Constellation() -> impl IntoView {
    let workspace = expect_context::<Workspace>();

    let density = Memo::new(move |_| {
        let count = workspace
            .map
            .with(|map| map.as_ref().map_or(0, |map| map.servers.len()));
        Density::for_servers(count)
    });

    view! {
        <div class="constellation" class:constellation--compact=move || density.get() == Density::Compact>
            {move || {
                let mut order = 0;
                let density = density.get();
                workspace
                    .map
                    .get()
                    .map(|map| {
                        map.servers
                            .into_iter()
                            .map(|server| {
                                let first = order;
                                order += server.databases.len().max(1);
                                cluster(workspace, server, first, density)
                            })
                            .collect_view()
                    })
            }}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_03_1_hidden_databases_are_counted_in_singular_and_plural() {
        assert_eq!(more_label(1), "+1 base");
        assert_eq!(more_label(4), "+4 bases");
    }

    #[test]
    fn f_03_1_many_connections_switch_to_compact_cards() {
        assert_eq!(Density::for_servers(4), Density::Roomy);
        assert_eq!(Density::for_servers(5), Density::Compact);
        assert_eq!(Density::Roomy.visible_databases(), 3);
        assert_eq!(Density::Compact.visible_databases(), 2);
    }

    /// Regresión F-03.1/ADR-0004: el mapa de inicio no puede dibujar aristas, órbitas ni
    /// ningún otro trazo que conecte tarjetas. Los anillos de cada cilindro se quedan.
    #[test]
    fn f_03_1_home_map_does_not_render_edges_or_orbits() {
        let source = include_str!("constellation.rs");
        let forbidden = [
            format!("<{} ", "line"),
            format!("<{}>", "line"),
            format!("<{} ", "polyline"),
            format!("<{}>", "polyline"),
            format!("class=\"{}\"", "orbit"),
            format!("class=\"{}\"", "orbit__track"),
            format!("class=\"{}\"", "orbit__spark"),
        ];
        for markup in forbidden {
            assert!(
                !source.contains(&markup),
                "el mapa de inicio no puede contener {markup}"
            );
        }
    }
}
