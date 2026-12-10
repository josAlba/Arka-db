// SPDX-License-Identifier: GPL-3.0-or-later

//! Grafo ER de una base (F-04): pan, zoom y foco naranja sobre la tabla seleccionada.
//!
//! El núcleo entrega nodos, aristas, cardinalidad y coordenadas mediante `schema.graph`; esta
//! vista solo se encarga de la cámara, la presentación y el estado de carga.

use arka_db_contract::connection::EngineKindDto;
use arka_db_contract::schema::{GraphNodeDto, MigrationPlanDto, SchemaGraphDto};
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::features::data::DataSheet;
use crate::features::map::Workspace;
use crate::features::redis::RedisView;
use crate::features::schema::ddl::DdlDialog;
use crate::features::schema::escape::{escape_action, EscapeAction, EscapeContext};
use crate::features::schema::export::{default_filename, download, ErdFormat};
use crate::features::schema::migration_view::{DiffDialog, PlanDialog};
use crate::features::schema::relations::{cardinality_modifier, edge_focus, focus, Focus};
use crate::features::settings::Shell;
use crate::features::tree::model::{DbRef, TableRef};

const VISIBLE_COLUMNS: usize = 7;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Camera {
    x: f64,
    y: f64,
    scale: f64,
}

const MIN_SCALE: f64 = 0.12;
const MAX_SCALE: f64 = 2.0;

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
    Ready(&'a SchemaGraphDto),
}

fn graph_state<'a>(graph: Option<&'a SchemaGraphDto>, error: Option<&'a str>) -> GraphState<'a> {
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
        return "Actualizado ahora".to_owned();
    }

    let seconds = (elapsed / 1_000.0).floor() as u64;
    if seconds < 60 {
        format!("Actualizado hace {seconds} s")
    } else if seconds < 3_600 {
        format!("Actualizado hace {} min", seconds / 60)
    } else if seconds < 86_400 {
        format!("Actualizado hace {} h", seconds / 3_600)
    } else {
        format!("Actualizado hace {} d", seconds / 86_400)
    }
}

fn fit(graph: &SchemaGraphDto, width: f64, height: f64) -> Camera {
    let scale = ((width - 80.0) / graph.width.max(1.0))
        .min((height - 80.0) / graph.height.max(1.0))
        .clamp(MIN_SCALE, 1.0);
    Camera {
        x: (width - graph.width * scale) / 2.0,
        y: ((height - graph.height * scale) / 2.0).max(24.0),
        scale,
    }
}

/// Curva entre los bordes enfrentados de dos nodos, y su punto medio.
fn edge_path(from: &GraphNodeDto, to: &GraphNodeDto) -> (String, f64, f64) {
    let y1 = from.y + from.height / 2.0;
    let y2 = to.y + to.height / 2.0;
    let (x1, x2, bend) = if from.x + from.width <= to.x {
        (from.x + from.width, to.x, 0.0)
    } else if to.x + to.width <= from.x {
        (from.x, to.x + to.width, 0.0)
    } else {
        // Misma columna (o ciclo): el cable sale y vuelve por la derecha.
        (from.x + from.width, to.x + to.width, 70.0)
    };
    let middle = (x1 + x2) / 2.0;
    let (c1, c2) = if bend > 0.0 {
        (x1 + bend, x2 + bend)
    } else {
        (middle, middle)
    };
    (
        format!("M {x1} {y1} C {c1} {y1}, {c2} {y2}, {x2} {y2}"),
        // Punto t = 0,5 de la curva de Bézier.
        (x1 + x2 + 3.0 * (c1 + c2)) / 8.0,
        (y1 + y2) / 2.0,
    )
}

fn table_node(
    workspace: Workspace,
    db: DbRef,
    node: GraphNodeDto,
    node_focus: Memo<Focus>,
    order: usize,
) -> impl IntoView {
    let GraphNodeDto {
        schema,
        table,
        x,
        y,
        width,
        height,
    } = node;
    let reference = TableRef {
        db,
        schema,
        table: table.name.clone(),
    };
    let foreign: Vec<&str> = table
        .foreign_keys
        .iter()
        .flat_map(|key| key.columns.iter().map(String::as_str))
        .collect();
    let mut columns = table.columns.clone();
    columns.sort_by_key(|column| {
        (
            !column.is_primary_key,
            !foreign.contains(&column.name.as_str()),
            column.ordinal,
        )
    });
    let hidden = columns.len().saturating_sub(VISIBLE_COLUMNS);
    let rows = columns
        .into_iter()
        .take(VISIBLE_COLUMNS)
        .map(|column| {
            let badge = if column.is_primary_key {
                "PK"
            } else if foreign.contains(&column.name.as_str()) {
                "FK"
            } else {
                ""
            };
            view! {
                <span class="er-node__column">
                    <span>{column.name}</span>
                    <span class="er-node__type">{column.data_type}</span>
                    <span class="er-node__badge">{badge}</span>
                </span>
            }
        })
        .collect_view();
    let label = format!("Tabla {}", table.name);

    view! {
        <button
            type="button"
            role="option"
            class=move || format!("er-node er-node--{}", node_focus.get().class())
            style=format!(
                "left:{x}px;top:{y}px;width:{width}px;height:{height}px;--order:{}",
                order.min(30),
            )
            aria-label=label
            aria-selected=move || (node_focus.get() == Focus::Selected).to_string()
            on:click=move |event| {
                event.stop_propagation();
                workspace.select(reference.clone());
            }
        >
            <span class="er-node__title">{table.name}</span>
            {rows}
            {(hidden > 0).then(|| view! { <span class="er-node__more">{format!("+{hidden} columnas")}</span> })}
        </button>
    }
}

fn graph_view(workspace: Workspace, db: DbRef, graph: SchemaGraphDto) -> impl IntoView {
    let viewport = NodeRef::<leptos::html::Div>::new();
    let camera = RwSignal::new(Camera {
        x: 40.0,
        y: 40.0,
        scale: 1.0,
    });
    // Último punto del arrastre y si llegó a moverse (para distinguirlo de un clic).
    let drag = StoredValue::new(None::<(i32, i32, bool)>);
    // Dimensiones reales del viewport. Antes del montaje (o durante la animación de entrada)
    // puede valer cero: en ese caso no se encuadra y se espera a que el DOM tenga tamaño.
    let size = move || -> Option<(f64, f64)> {
        let element = viewport.get_untracked()?;
        let width = f64::from(element.client_width());
        let height = f64::from(element.client_height());
        (width > 0.0 && height > 0.0).then_some((width, height))
    };

    let model = StoredValue::new(graph);
    let selected = Memo::new({
        let db = db.clone();
        move |_| {
            let table = workspace.selected.get().filter(|table| table.db == db)?;
            model.with_value(|graph| {
                graph
                    .nodes
                    .iter()
                    .position(|node| node.schema == table.schema && node.table.name == table.table)
            })
        }
    });

    let fit_all = move || {
        let Some((width, height)) = size() else {
            return;
        };
        camera.set(model.with_value(|graph| fit(graph, width, height)));
    };

    // El panel de consulta reduce el stage después de montar el grafo. Un doble
    // `requestAnimationFrame` espera al layout real y el `ResizeObserver` reencuadra cada vez
    // que cambia el tamaño del lienzo (ventana, panel, divisores).
    Effect::new(move |_| {
        request_animation_frame(move || {
            request_animation_frame(fit_all);
        });
    });

    let resize_observer = StoredValue::new_local(
        None::<(
            web_sys::ResizeObserver,
            wasm_bindgen::closure::Closure<dyn FnMut(js_sys::Array, web_sys::ResizeObserver)>,
        )>,
    );
    Effect::new(move |_| {
        request_animation_frame(move || {
            let Some(element) = viewport.get_untracked() else {
                return;
            };
            if resize_observer.with_value(Option::is_some) {
                return;
            }
            let callback = wasm_bindgen::closure::Closure::<
                dyn FnMut(js_sys::Array, web_sys::ResizeObserver),
            >::new(
                move |_entries: js_sys::Array, _observer: web_sys::ResizeObserver| fit_all(),
            );
            if let Ok(observer) = web_sys::ResizeObserver::new(callback.as_ref().unchecked_ref()) {
                observer.observe(element.unchecked_ref::<web_sys::Element>());
                resize_observer.set_value(Some((observer, callback)));
            }
        });
    });
    on_cleanup(move || {
        resize_observer.update_value(|slot| {
            if let Some((observer, _callback)) = slot.take() {
                observer.disconnect();
            }
        });
    });

    // La cámara acompaña a la selección sin mover los nodos.
    Effect::new(move |_: Option<()>| {
        let target = selected.get();
        request_animation_frame(move || {
            if let Some(index) = target {
                let center = model.with_value(|graph| {
                    graph
                        .nodes
                        .get(index)
                        .map(|node| (node.x + node.width / 2.0, node.y + node.height / 2.0))
                });
                if let (Some((center_x, center_y)), Some((width, height))) = (center, size()) {
                    camera.update(|camera| {
                        camera.scale = camera.scale.max(0.75);
                        camera.x = width / 2.0 - center_x * camera.scale;
                        camera.y = height / 2.0 - center_y * camera.scale;
                    });
                }
            }
        });
    });

    let zoom_at = move |px: f64, py: f64, factor: f64| {
        camera.update(|camera| {
            let scale = (camera.scale * factor).clamp(MIN_SCALE, MAX_SCALE);
            let ratio = scale / camera.scale;
            camera.x = px - (px - camera.x) * ratio;
            camera.y = py - (py - camera.y) * ratio;
            camera.scale = scale;
        });
    };

    let edges = move || {
        // Con una tabla seleccionada solo se dibuja su vecindario directo.
        let active = selected.get();
        model.with_value(|graph| {
            graph
                .edges
                .iter()
                .filter(|edge| {
                    active.is_none_or(|index| edge.from == index || edge.to == index)
                })
                .filter_map(|edge| {
                    let from = graph.nodes.get(edge.from)?;
                    let to = graph.nodes.get(edge.to)?;
                    let (path, x, y) = edge_path(from, to);
                    let many = cardinality_modifier(edge.cardinality);
                    let label = edge.label.clone();
                    let cardinality = edge.cardinality;
                    let class = format!(
                        "er-edge er-edge--{}{many}",
                        edge_focus(active, edge.from, edge.to).class()
                    );
                    Some(view! {
                        <g class=class>
                            <title>{label}</title>
                            <path class="er-edge__line" d=path pathLength="1"></path>
                            <rect class="er-edge__pill" x=x - 18.0 y=y - 10.0 width="36" height="20" rx="10"></rect>
                            <text class="er-edge__text" x=x y=y + 4.0>{cardinality.label()}</text>
                        </g>
                    })
                })
                .collect_view()
        })
    };

    let nodes = model.with_value(|graph| {
        graph
            .nodes
            .iter()
            .cloned()
            .enumerate()
            .map(|(index, node)| {
                let node_focus = Memo::new(move |_| {
                    model.with_value(|graph| focus(&graph.edges, selected.get(), index))
                });
                table_node(workspace, db.clone(), node, node_focus, index)
            })
            .collect_view()
    });

    let summary = move || {
        model.with_value(|graph| {
            let totals = format!(
                "{} tablas · {} relaciones",
                graph.nodes.len(),
                graph.edges.len()
            );
            let Some(index) = selected.get() else {
                return totals;
            };
            let related: Vec<String> = graph
                .edges
                .iter()
                .filter(|edge| edge.from == index || edge.to == index)
                .map(|edge| {
                    let other = if edge.from == index {
                        edge.to
                    } else {
                        edge.from
                    };
                    let name = graph
                        .nodes
                        .get(other)
                        .map_or("?", |node| node.table.name.as_str());
                    format!("{name} {}", edge.cardinality.label())
                })
                .collect();
            let related = if related.is_empty() {
                "Sin relaciones".to_owned()
            } else {
                related.join(" · ")
            };
            format!(
                "Seleccionada: {} · {related} · {totals}",
                graph.nodes[index].table.name
            )
        })
    };

    view! {
        <div class="er-canvas">
        <div
            class="er-viewport"
            node_ref=viewport
            on:wheel=move |event| {
                event.prevent_default();
                let Some(element) = viewport.get_untracked() else { return };
                let rect = element.get_bounding_client_rect();
                let factor = (-event.delta_y() * 0.0015).exp();
                zoom_at(
                    f64::from(event.client_x()) - rect.left(),
                    f64::from(event.client_y()) - rect.top(),
                    factor,
                );
            }
            on:pointerdown=move |event| {
                drag.set_value(Some((event.client_x(), event.client_y(), false)));
            }
            on:pointermove=move |event| {
                let Some((x, y, moved)) = drag.get_value() else { return };
                if event.buttons() == 0 {
                    drag.set_value(None);
                    return;
                }
                let (dx, dy) = (event.client_x() - x, event.client_y() - y);
                if !moved && dx.abs() + dy.abs() < 4 {
                    return;
                }
                camera.update(|camera| {
                    camera.x += f64::from(dx);
                    camera.y += f64::from(dy);
                });
                drag.set_value(Some((event.client_x(), event.client_y(), true)));
            }
            on:click=move |event| {
                let dragged = drag.get_value().is_some_and(|(_, _, moved)| moved);
                drag.set_value(None);
                // Clic en el fondo: limpia la selección.
                let on_node = event
                    .target()
                    .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                    .is_some_and(|element| element.closest(".er-node").ok().flatten().is_some());
                if !dragged && !on_node {
                    workspace.selected.set(None);
                }
            }
        >
            <div
                class="er-world"
                role="listbox"
                aria-label="Tablas del esquema"
                style=move || {
                    let camera = camera.get();
                    format!("transform:translate({}px,{}px) scale({})", camera.x, camera.y, camera.scale)
                }
            >
                <svg class="er-edges" width="1" height="1" aria-hidden="true">{edges}</svg>
                {nodes}
            </div>
        </div>
        <div class="er-tools">
            <button type="button" class="button" aria-label="Alejar" on:click=move |_| {
                if let Some((width, height)) = size() {
                    zoom_at(width / 2.0, height / 2.0, 0.8);
                }
            }>"−"</button>
            <button type="button" class="button" aria-label="Acercar" on:click=move |_| {
                if let Some((width, height)) = size() {
                    zoom_at(width / 2.0, height / 2.0, 1.25);
                }
            }>"+"</button>
            <button type="button" class="button" aria-label="Ajustar el grafo a la ventana" on:click=move |_| fit_all()>"Ajustar"</button>
        </div>
        <p class="er-summary" role="status">{summary}</p>
        </div>
    }
}

#[component]
fn ErdView() -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let shell = expect_context::<Shell>();
    // Panel de datos de la tabla seleccionada (F-08). Vive en esta vista para limpiar el
    // borrador al cambiar de tabla y desaparecer al volver al mapa.
    let data_open = RwSignal::new(false);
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
            EscapeAction::Ignore => {}
            EscapeAction::CloseSchemaDialog => schema_dialog.set(None),
            EscapeAction::Collapse => workspace.schema_expanded.set(false),
            EscapeAction::ClearSelection => workspace.selected.set(None),
            EscapeAction::Leave => workspace.leave(),
        }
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
    let content = Memo::new(move |_| {
        let db = workspace.open.get()?;
        let graph = workspace.graphs.with(|graphs| graphs.get(&db).cloned());
        let error = workspace
            .graph_errors
            .with(|errors| errors.get(&db).cloned());
        Some((db, graph, error))
    });

    let status = move || {
        let Some(db) = workspace.open.get() else {
            return String::new();
        };
        if workspace.is_refreshing(&db.connection) {
            return "Actualizando…".to_owned();
        }
        workspace.catalogs.with(|catalogs| {
            catalogs
                .get(&db.connection)
                .map_or_else(String::new, |snapshot| {
                    freshness_label(snapshot.refreshed_at_unix_ms, js_sys::Date::now())
                })
        })
    };

    // Exportación del ERD (F-04.5). Solo se ofrece con un grafo cargado; el nombre lleva
    // conexión, base y fecha. PNG queda fuera de esta oleada: el SVG se puede rasterizar.
    let export_open = RwSignal::new(false);
    let export_erd = move |format: ErdFormat| {
        let Some(db) = workspace.open.get_untracked() else {
            return;
        };
        let Some(graph) = workspace
            .graphs
            .with_untracked(|graphs| graphs.get(&db).cloned())
        else {
            return;
        };
        let connection = workspace
            .targets
            .with_untracked(|targets| {
                targets
                    .get(&db.connection)
                    .map(|target| target.name.clone())
            })
            .unwrap_or_else(|| db.connection.clone());

        let content = format.render(&graph);
        let filename = default_filename(&connection, &db.database, format);
        download(&filename, &content, format.mime());
        export_open.set(false);
    };
    let close_export = window_event_listener(leptos::ev::click, move |_| export_open.set(false));
    on_cleanup(move || close_export.remove());

    view! {
        <div
            class="er-layout"
            class:er-layout--expanded=move || workspace.schema_expanded.get()
        >
        <header class="er-header">
            <div class="er-header__group">
                <button type="button" class="button" on:click=move |_| workspace.leave()>"← Mapa"</button>
                <div class="er-tabs" role="tablist" aria-label="Vistas de la base">
                    <button
                        type="button"
                        role="tab"
                        class="er-tab"
                        aria-selected=move || (!data_open.get()).to_string()
                        on:click=move |_| data_open.set(false)
                    >
                        "Esquema"
                    </button>
                    <button
                        type="button"
                        role="tab"
                        class="er-tab"
                        aria-selected=move || data_open.get().to_string()
                        disabled=move || workspace.selected.get().is_none()
                        on:click=move |_| data_open.set(true)
                    >
                        "Datos"
                    </button>
                </div>
                <strong
                    class="er-header__database"
                    title=move || workspace.open.get().map(|db| db.database).unwrap_or_default()
                >
                    {move || workspace.open.get().map(|db| db.database)}
                </strong>
            </div>
            <div class="er-header__group er-header__group--end">
            <Show when=move || workspace.selected.get().is_some()>
                <button
                    type="button"
                    class="button"
                    aria-haspopup="dialog"
                    aria-expanded=move || {
                        matches!(schema_dialog.get(), Some(SchemaDialog::Ddl(_))).to_string()
                    }
                    aria-label="Ver el DDL de la tabla seleccionada"
                    on:click=move |_| {
                        if let Some(table) = workspace.selected.get_untracked() {
                            schema_dialog.set(Some(SchemaDialog::Ddl(table)));
                        }
                    }
                >
                    <span class="er-action__icon" aria-hidden="true">"<>"</span>
                    <span class="er-action__label">"DDL"</span>
                </button>
            </Show>
            <button
                type="button"
                class="button"
                aria-label="Actualizar catálogo"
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
                <span class="er-action__icon" aria-hidden="true">"⟳"</span>
                <span class="er-action__label">"Actualizar"</span>
            </button>
            <Show when=move || workspace.open.get().is_some()>
                <button
                    type="button"
                    class="button"
                    aria-haspopup="dialog"
                    aria-expanded=move || {
                        matches!(schema_dialog.get(), Some(SchemaDialog::Diff)).to_string()
                    }
                    aria-label="Comparar dos esquemas"
                    on:click=move |_| schema_dialog.set(Some(SchemaDialog::Diff))
                >
                    <span class="er-action__icon" aria-hidden="true">"⇄"</span>
                    <span class="er-action__label">"Comparar"</span>
                </button>
            </Show>
            <Show when=move || {
                workspace.open.get().is_some_and(|db| {
                    workspace.graphs.with(|graphs| graphs.contains_key(&db))
                })
            }>
                <div class="export-menu">
                    <button
                        type="button"
                        class="button export-menu__toggle"
                        aria-haspopup="menu"
                        aria-expanded=move || export_open.get().to_string()
                        on:click=move |event| {
                            event.stop_propagation();
                            export_open.update(|open| *open = !*open);
                        }
                    >
                        "Exportar"
                    </button>
                    {move || export_open.get().then(move || view! {
                        <div class="export-menu__list" role="menu" aria-label="Formato del ERD">
                            {ErdFormat::ALL.into_iter().map(|format| view! {
                                <button
                                    type="button"
                                    role="menuitem"
                                    class="export-menu__item"
                                    on:click=move |event| {
                                        event.stop_propagation();
                                        export_erd(format);
                                    }
                                >
                                    {format.label()}
                                </button>
                            }).collect_view()}
                            <p class="export-menu__note" role="note">
                                "PNG no está disponible: el SVG es vectorial."
                            </p>
                        </div>
                    })}
                </div>
            </Show>
            <button
                type="button"
                class="button"
                aria-pressed=move || workspace.schema_expanded.get().to_string()
                title=move || if workspace.schema_expanded.get() { "Volver a la vista normal" } else { "Ver el esquema en grande" }
                on:click=move |_| workspace.schema_expanded.update(|open| *open = !*open)
            >
                <span class="er-action__icon" aria-hidden="true">
                    {move || if workspace.schema_expanded.get() { "⤡" } else { "⤢" }}
                </span>
                <span class="er-action__label">
                    {move || if workspace.schema_expanded.get() { "Reducir" } else { "Ampliar" }}
                </span>
            </button>
            <span class="er-status" role="status">{status}</span>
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
                                "Leyendo esquema…"
                            </p>
                        }
                        .into_any()
                    }
                    GraphState::Empty => {
                        view! { <p class="er-message">"Esta base no tiene tablas."</p> }.into_any()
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
                                    "Reintentar"
                                </button>
                            </div>
                        }
                        .into_any()
                    }
                    GraphState::Ready(graph) => {
                        graph_view(workspace, db, graph.clone()).into_any()
                    }
                }
            })
        }}
        </Show>
        <Show when=move || data_open.get() && workspace.selected.get().is_some()>
            <div class="data-tab">
                <DataSheet on_close=Callback::new(move |_| data_open.set(false)) />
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
        let empty = graph(Vec::new());
        let ready = graph(vec![node()]);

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
