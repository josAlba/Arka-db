// SPDX-License-Identifier: GPL-3.0-or-later

//! Pantalla de esquema de una base (F-04): cabecera con ruta conexión › base, acciones y la
//! placa estelar del ERD (`plate`).
//!
//! El núcleo entrega nodos, aristas, cardinalidad y coordenadas mediante `schema.graph`; esta
//! vista solo decide el estado (carga, error, vacío, listo) y los diálogos de F-08/F-09.

use arka_db_contract::connection::EngineKindDto;
use arka_db_contract::schema::{MigrationPlanDto, SchemaGraphDto};
use leptos::prelude::*;
use std::sync::Arc;

use crate::features::data::DataSheet;
use crate::features::map::Workspace;
use crate::features::redis::RedisView;
use crate::features::schema::ddl::DdlDialog;
use crate::features::schema::escape::{escape_action, EscapeAction, EscapeContext};
use crate::features::schema::migration_view::{DiffDialog, PlanDialog};
use crate::features::schema::plate::plate_view;
use crate::features::settings::Shell;
use crate::features::tree::model::DbRef;
use crate::features::tree::model::TableRef;
use crate::i18n::{t, tf};

/// Diálogo abierto sobre el ERD (F-09). Solo uno a la vez.
#[derive(Debug, Clone)]
enum SchemaDialog {
    Ddl(TableRef),
    Diff,
    Plan(MigrationPlanDto),
}

/// Estado de la vista según lo que haya en el workspace para la base abierta.
#[derive(Debug)]
enum GraphState<'a> {
    Loading,
    Error(&'a str),
    Empty,
    Ready(&'a Arc<SchemaGraphDto>),
}

fn graph_state<'a>(
    graph: Option<&'a Arc<SchemaGraphDto>>,
    error: Option<&'a str>,
) -> GraphState<'a> {
    match (graph, error) {
        // Un fallo al refrescar se muestra aunque quede una copia anterior en caché.
        (_, Some(message)) => GraphState::Error(message),
        (Some(graph), None) if graph.nodes.is_empty() => GraphState::Empty,
        (Some(graph), None) => GraphState::Ready(graph),
        (None, None) => GraphState::Loading,
    }
}

/// Texto de frescura del catálogo sin depender del reloj del sistema (F-02.4).
fn freshness_label(refreshed_at_unix_ms: i64, now_unix_ms: f64) -> String {
    let elapsed = now_unix_ms - refreshed_at_unix_ms as f64;
    if !elapsed.is_finite() || elapsed < 1_000.0 {
        return t("schema.fresh.now").to_owned();
    }

    let seconds = (elapsed / 1_000.0).floor() as u64;
    let (key, value) = if seconds < 60 {
        ("schema.fresh.seconds", seconds)
    } else if seconds < 3_600 {
        ("schema.fresh.minutes", seconds / 60)
    } else if seconds < 86_400 {
        ("schema.fresh.hours", seconds / 3_600)
    } else {
        ("schema.fresh.days", seconds / 86_400)
    };
    tf(key, &[("value", &value.to_string())])
}

#[component]
fn ErdView() -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let shell = expect_context::<Shell>();
    // Panel de datos de la tabla seleccionada (F-08). Vive en esta vista para limpiar el
    // borrador al cambiar de tabla y desaparecer al volver al mapa.
    let data_open = workspace.data_open;
    // DDL, diff y plan comparten un único diálogo modal (F-09).
    let schema_dialog = RwSignal::new(None::<SchemaDialog>);

    // Sin tabla seleccionada el panel se cierra; así no reaparece al seleccionar otra tabla.
    Effect::new(move |_| {
        if workspace.selected.get().is_none() {
            data_open.set(false);
        }
    });

    let escape = window_event_listener(leptos::ev::keydown, move |event| {
        if event.key() != "Escape" {
            return;
        }
        // Salud, Historial, asesor y el resto de overlays son dueños de `Esc` (#65): el ERD solo
        // abandona la base cuando no queda nada más que cerrar.
        let context = EscapeContext {
            handled: event.default_prevented(),
            schema_dialog: schema_dialog.with_untracked(Option::is_some),
            expanded: workspace.schema_expanded.get_untracked(),
            overlay_open: workspace.overlay_open_untracked()
                || shell.overlay_open_untracked()
                || data_open.get_untracked(),
            has_selection: workspace.selected.with_untracked(Option::is_some),
        };
        match escape_action(context) {
            EscapeAction::Ignore => return,
            EscapeAction::CloseSchemaDialog => schema_dialog.set(None),
            EscapeAction::Collapse => workspace.schema_expanded.set(false),
            EscapeAction::ClearSelection => workspace.deselect(),
            EscapeAction::Leave => workspace.leave(),
        }
        // Una pulsación hace una sola cosa: la vista de datos también escucha.
        event.prevent_default();
    });
    on_cleanup(move || escape.remove());

    // Entrar o cambiar de base dispara la lectura del grafo; el workspace deduplica. Redis
    // tiene su propia vista y nunca pide un grafo ER.
    Effect::new(move |_| {
        if let Some(db) = workspace.open.get() {
            if workspace.engine_of(&db.connection) != Some(EngineKindDto::Redis) {
                workspace.load_graph(db);
            }
        }
    });

    // Solo se reconstruye al cambiar de base o llegar el grafo.
    // El grafo se comparte: compararlo es comparar punteros, no todas sus tablas.
    type Content = Option<(DbRef, Option<Arc<SchemaGraphDto>>, Option<String>)>;
    fn same(a: &Content, b: &Content) -> bool {
        match (a, b) {
            (Some((db_a, graph_a, error_a)), Some((db_b, graph_b, error_b))) => {
                let same_graph = match (graph_a, graph_b) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                };
                same_graph && db_a == db_b && error_a == error_b
            }
            (None, None) => true,
            _ => false,
        }
    }
    let content = Memo::new_with_compare(
        move |_| -> Content {
            let db = workspace.open.get()?;
            let graph = workspace.graphs.with(|graphs| graphs.get(&db).cloned());
            let error = workspace
                .graph_errors
                .with(|errors| errors.get(&db).cloned());
            Some((db, graph, error))
        },
        |previous: Option<&Content>, next: Option<&Content>| match (previous, next) {
            (Some(previous), Some(next)) => !same(previous, next),
            _ => true,
        },
    );

    let status = move || {
        let Some(db) = workspace.open.get() else {
            return String::new();
        };
        if workspace.is_refreshing(&db.connection) {
            return t("common.refreshing").to_owned();
        }
        workspace.catalogs.with(|catalogs| {
            catalogs
                .get(&db.connection)
                .map_or_else(String::new, |snapshot| {
                    freshness_label(snapshot.refreshed_at_unix_ms, js_sys::Date::now())
                })
        })
    };

    // Ruta de la carta: conexión › base (nombre legible de la conexión si se conoce).
    let connection_name = move || {
        workspace.open.get().map(|db| {
            workspace
                .targets
                .with(|targets| {
                    targets
                        .get(&db.connection)
                        .map(|target| target.name.clone())
                })
                .unwrap_or(db.connection)
        })
    };

    view! {
        <div
            class="er-layout"
            class:er-layout--expanded=move || workspace.schema_expanded.get()
        >
        <header class="er-header">
            <div class="er-header__group">
                <button type="button" class="button button--ghost er-back" on:click=move |_| workspace.leave()>
                    <svg class="er-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
                        <path d="M10 3 5 8l5 5" />
                    </svg>
                    {move || t("schema.back_to_map")}
                </button>
                <nav class="er-crumbs" aria-label=move || t("schema.crumbs")>
                    <ol>
                        <li class="er-crumbs__connection">{connection_name}</li>
                        <li aria-current="page">
                            <span
                                class="er-crumbs__database arka-name"
                                title=move || workspace.open.get().map(|db| db.database).unwrap_or_default()
                            >
                                {move || workspace.open.get().map(|db| db.database)}
                            </span>
                        </li>
                    </ol>
                </nav>
                <div class="er-tabs" role="tablist" aria-label=move || t("schema.tabs")>
                    <button
                        type="button"
                        role="tab"
                        class="er-tab"
                        aria-selected=move || (!data_open.get()).to_string()
                        on:click=move |_| workspace.close_data()
                    >
                        {move || t("schema.tab.schema")}
                    </button>
                    <button
                        type="button"
                        role="tab"
                        class="er-tab"
                        aria-selected=move || data_open.get().to_string()
                        disabled=move || workspace.selected.get().is_none() || !workspace.queries_supported()
                        on:click=move |_| data_open.set(true)
                    >
                        {move || t("schema.tab.data")}
                    </button>
                </div>
            </div>
            <div class="er-header__group er-header__group--end">
            <Show when=move || workspace.selected.get().is_some() && workspace.queries_supported()>
                <button
                    type="button"
                    class="button"
                    aria-haspopup="dialog"
                    aria-expanded=move || {
                        matches!(schema_dialog.get(), Some(SchemaDialog::Ddl(_))).to_string()
                    }
                    aria-label=move || t("schema.ddl_aria")
                    on:click=move |_| {
                        if let Some(table) = workspace.selected.get_untracked() {
                            schema_dialog.set(Some(SchemaDialog::Ddl(table)));
                        }
                    }
                >
                    <svg class="er-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M5.5 4 1.5 8l4 4M10.5 4l4 4-4 4" /></svg>
                    <span class="er-action__label">"DDL"</span>
                </button>
            </Show>
            <button
                type="button"
                class="button"
                aria-label=move || t("schema.refresh_catalog")
                disabled=move || {
                    workspace
                        .open
                        .get()
                        .is_some_and(|db| workspace.is_refreshing(&db.connection))
                }
                on:click=move |_| {
                    if let Some(db) = workspace.open.get_untracked() {
                        workspace.refresh_catalog(db.connection);
                    }
                }
            >
                <svg class="er-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M13.5 8a5.5 5.5 0 1 1-1.6-3.9M13.5 1.5v3h-3" /></svg>
                <span class="er-action__label">{move || t("common.refresh")}</span>
            </button>
            <Show when=move || workspace.open.get().is_some() && workspace.queries_supported()>
                <button
                    type="button"
                    class="button"
                    aria-haspopup="dialog"
                    aria-expanded=move || {
                        matches!(schema_dialog.get(), Some(SchemaDialog::Diff)).to_string()
                    }
                    aria-label=move || t("schema.compare_aria")
                    on:click=move |_| schema_dialog.set(Some(SchemaDialog::Diff))
                >
                    <svg class="er-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M2 5h11M10 2l3 3-3 3M14 11H3M6 8l-3 3 3 3" /></svg>
                    <span class="er-action__label">{move || t("schema.compare")}</span>
                </button>
            </Show>
            <button
                type="button"
                class="button"
                aria-pressed=move || workspace.schema_expanded.get().to_string()
                aria-label=move || if workspace.schema_expanded.get() { t("schema.collapse") } else { t("schema.expand") }
                title=move || if workspace.schema_expanded.get() { t("schema.collapse_title") } else { t("schema.expand_title") }
                on:click=move |_| workspace.schema_expanded.update(|open| *open = !*open)
            >
                {move || if workspace.schema_expanded.get() {
                    view! { <svg class="er-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M6.5 1.5v5h-5M9.5 14.5v-5h5" /></svg> }.into_any()
                } else {
                    view! { <svg class="er-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M9.5 1.5h5v5M6.5 14.5h-5v-5" /></svg> }.into_any()
                }}
                <span class="er-action__label">
                    {move || if workspace.schema_expanded.get() { t("schema.collapse") } else { t("schema.expand") }}
                </span>
            </button>
            <span class="er-status" role="status">{status}</span>
            // Reabrir la consulta oculta: vive en la cabecera, junto a las acciones, para no
            // tapar nada del lienzo ni de la barra.
            <Show when=move || !workspace.query_visible.get() && workspace.queries_supported()>
                <button
                    type="button"
                    class="button er-query-reopen"
                    aria-label=move || t("query.show")
                    title=move || t("query.show")
                    on:click=move |_| workspace.query_visible.set(true)
                >
                    <svg class="er-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M2.5 2.5h11v11h-11zM9 2.5v11" /></svg>
                    <span class="er-action__label">{move || t("query.show")}</span>
                </button>
            </Show>
            </div>
        </header>
        <div class="er-main">
        <Show when=move || !(data_open.get() && workspace.selected.get().is_some())>
        {move || {
            content.get().map(|(db, graph, error)| {
                match graph_state(graph.as_ref(), error.as_deref()) {
                    GraphState::Loading => {
                        view! {
                            <p class="er-loader" role="status" aria-busy="true">
                                {move || t("schema.loading")}
                            </p>
                        }
                        .into_any()
                    }
                    GraphState::Empty => {
                        view! { <p class="er-message">{move || t("schema.empty")}</p> }.into_any()
                    }
                    GraphState::Error(message) => {
                        let retry = db.clone();
                        view! {
                            <div class="er-message er-message--error" role="alert">
                                <p>{message.to_owned()}</p>
                                <button
                                    type="button"
                                    class="button"
                                    on:click=move |_| workspace.refresh_graph(retry.clone())
                                >
                                    {move || t("common.retry")}
                                </button>
                            </div>
                        }
                        .into_any()
                    }
                    GraphState::Ready(graph) => plate_view(
                        workspace,
                        db,
                        Arc::clone(graph),
                        Callback::new(move |_| {
                            // #77: sin consultas (InfluxDB) no hay vista de datos.
                            if workspace.queries_supported() {
                                data_open.set(true);
                            }
                        }),
                    )
                    .into_any(),
                }
            })
        }}
        </Show>
        <Show when=move || data_open.get() && workspace.selected.get().is_some()>
            <div class="data-tab">
                <DataSheet on_close=Callback::new(move |_| workspace.close_data()) />
            </div>
        </Show>
        </div>
        {move || schema_dialog.get().map(|dialog| match dialog {
            SchemaDialog::Ddl(table) => view! {
                <DdlDialog
                    table=table
                    on_close=Callback::new(move |_| schema_dialog.set(None))
                />
            }
            .into_any(),
            SchemaDialog::Diff => view! {
                <DiffDialog
                    on_close=Callback::new(move |_| schema_dialog.set(None))
                    on_plan=Callback::new(move |plan| {
                        schema_dialog.set(Some(SchemaDialog::Plan(plan)));
                    })
                />
            }
            .into_any(),
            SchemaDialog::Plan(plan) => view! {
                <PlanDialog
                    plan=plan
                    on_close=Callback::new(move |_| schema_dialog.set(None))
                />
            }
            .into_any(),
        })}
        </div>
    }
}

/// Pantalla de esquema: el ERD para motores SQL y la vista Redis cuando el motor es Redis.
///
/// La decisión se toma con el resumen de conexiones (o el mapa como respaldo). Mientras el
/// motor no se conoce se mantiene el ERD, que es el comportamiento anterior.
#[component]
pub fn SchemaView() -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let is_redis = Memo::new(move |_| {
        workspace
            .open
            .get()
            .and_then(|db| workspace.engine_of(&db.connection))
            == Some(EngineKindDto::Redis)
    });

    view! {
        <Show
            when=move || is_redis.get()
            fallback=move || view! { <ErdView /> }
        >
            <RedisView />
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use arka_db_contract::schema::{GraphNodeDto, SchemaGraphDto};

    use std::sync::Arc;

    use super::{freshness_label, graph_state, GraphState};
    use crate::features::fixtures::table;

    fn graph(nodes: Vec<GraphNodeDto>) -> SchemaGraphDto {
        SchemaGraphDto {
            connection: "pg".to_owned(),
            database: "shop".to_owned(),
            nodes,
            edges: Vec::new(),
            width: 220.0,
            height: 64.0,
        }
    }

    fn node() -> GraphNodeDto {
        GraphNodeDto {
            schema: "main".to_owned(),
            table: table("customers", &["id"], &["id"], &[]),
            x: 0.0,
            y: 0.0,
            width: 220.0,
            height: 64.0,
        }
    }

    #[test]
    fn f_02_4_freshness_label_summarizes_elapsed_time() {
        let now = 1_700_000_000_000.0;

        assert_eq!(freshness_label(1_700_000_000_000, now), "Actualizado ahora");
        assert_eq!(
            freshness_label(1_700_000_000_000 - 30_000, now),
            "Actualizado hace 30 s"
        );
        assert_eq!(
            freshness_label(1_700_000_000_000 - 5 * 60_000, now),
            "Actualizado hace 5 min"
        );
        assert_eq!(
            freshness_label(1_700_000_000_000 - 2 * 3_600_000, now),
            "Actualizado hace 2 h"
        );
        assert_eq!(
            freshness_label(1_700_000_000_000 - 3 * 86_400_000, now),
            "Actualizado hace 3 d"
        );
        // Un reloj adelantado no produce una antigüedad negativa.
        assert_eq!(freshness_label(1_700_000_001_000, now), "Actualizado ahora");
    }

    #[test]
    fn f_04_5_graph_state_covers_loading_error_empty_and_ready() {
        let empty = Arc::new(graph(Vec::new()));
        let ready = Arc::new(graph(vec![node()]));

        assert!(matches!(graph_state(None, None), GraphState::Loading));
        assert!(matches!(
            graph_state(None, Some("sin conexión")),
            GraphState::Error("sin conexión")
        ));
        assert!(matches!(graph_state(Some(&empty), None), GraphState::Empty));
        assert!(matches!(
            graph_state(Some(&ready), None),
            GraphState::Ready(_)
        ));
        // Un refresco fallido muestra el error aunque exista una copia anterior.
        assert!(matches!(
            graph_state(Some(&ready), Some("timeout")),
            GraphState::Error("timeout")
        ));
    }
}
