// SPDX-License-Identifier: GPL-3.0-or-later

//! Mapa de inicio (F-03): bases de datos agrupadas por servidor, **sin aristas ni nodo central**.

use arka_db_contract::connection::EngineKindDto;
use arka_db_contract::map::{DatabaseNodeDto, ServerNodeDto, ServerStatusDto};
use leptos::prelude::*;

use crate::features::map::Workspace;
use crate::features::tree::model::{environment_label, DbRef};

fn engine(kind: EngineKindDto) -> (&'static str, &'static str) {
    match kind {
        EngineKindDto::Postgres => ("postgres", "PostgreSQL"),
        EngineKindDto::Mysql => ("mysql", "MySQL"),
        EngineKindDto::Mariadb => ("mariadb", "MariaDB"),
        EngineKindDto::Sqlite => ("sqlite", "SQLite"),
        EngineKindDto::Redis => ("redis", "Redis"),
        EngineKindDto::Sqlserver => ("sqlserver", "SQL Server"),
        EngineKindDto::Mongodb => ("mongodb", "MongoDB"),
        EngineKindDto::Influxdb => ("influxdb", "InfluxDB"),
    }
}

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

fn database_node(
    workspace: Workspace,
    connection: String,
    database: DatabaseNodeDto,
    order: usize,
) -> impl IntoView {
    let db = DbRef {
        connection,
        database: database.name.clone(),
    };
    let summary = format!("{} tablas · {} vistas", database.tables, database.views);
    let label = format!("{}, {summary}. Abrir grafo", database.name);
    view! {
        <button
            type="button"
            class="db-node"
            style=format!("--order:{order}")
            aria-label=label
            on:click=move |event| {
                workspace.origin.set(click_origin(&event));
                workspace.enter(db.clone());
            }
        >
            <span class="db-node__orb" aria-hidden="true">
                <span class="db-node__ring"></span>
                <span class="db-node__count">{database.tables}</span>
            </span>
            <span class="db-node__name">{database.name}</span>
            <span class="db-node__meta">{summary}</span>
        </button>
    }
}

fn cluster(workspace: Workspace, server: ServerNodeDto, first: usize) -> impl IntoView {
    let (class, engine_name) = engine(server.engine);
    let online = server.status == ServerStatusDto::Online;
    let status = match server.status {
        ServerStatusDto::Online => "En línea",
        ServerStatusDto::Error => "Error",
        ServerStatusDto::Offline => "Sin conexión",
    };
    let id = server.id.clone();
    let label = format!("{}, {engine_name}, {status}", server.name);
    view! {
        <section
            class="cluster"
            class:cluster--down=!online
            style=format!("--identity:var(--engine-{class}, var(--accent))")
            aria-label=label
        >
            <header class="cluster__header">
                <span class="cluster__dot" aria-hidden="true"></span>
                <strong>{server.name}</strong>
                <span class="cluster__meta">
                    {format!("{engine_name} · {} · {status}", environment_label(server.environment))}
                </span>
                {server.read_only.then(|| view! { <span class="cluster__lock">"Solo lectura"</span> })}
            </header>
            {server.last_error.map(|message| view! { <p class="cluster__error">{message}</p> })}
            <div class="cluster__nodes">
                {server
                    .databases
                    .into_iter()
                    .enumerate()
                    .map(|(index, database)| {
                        database_node(workspace, id.clone(), database, first + index)
                    })
                    .collect_view()}
            </div>
        </section>
    }
}

#[component]
pub fn Constellation() -> impl IntoView {
    let workspace = expect_context::<Workspace>();

    view! {
        <div class="constellation">
            {move || {
                let mut order = 0;
                workspace
                    .map
                    .get()
                    .map(|map| {
                        map.servers
                            .into_iter()
                            .map(|server| {
                                let first = order;
                                order += server.databases.len();
                                cluster(workspace, server, first)
                            })
                            .collect_view()
                    })
            }}
        </div>
    }
}
