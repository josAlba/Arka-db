// SPDX-License-Identifier: GPL-3.0-or-later

//! Grafo ER de una base (F-04): pan, zoom y foco naranja sobre la tabla seleccionada.

use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::features::map::Workspace;
use crate::features::schema::layout::{layout, Layout, NodeBox, VISIBLE_COLUMNS};
use crate::features::schema::relations::{Cardinality, Focus, SchemaModel, TableEntry};
use crate::features::settings::Shell;
use crate::features::tree::model::{DbRef, TableRef};

#[derive(Debug, Clone, Copy, PartialEq)]
struct Camera {
    x: f64,
    y: f64,
    scale: f64,
}

const MIN_SCALE: f64 = 0.12;
const MAX_SCALE: f64 = 2.0;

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

fn fit(layout: &Layout, width: f64, height: f64) -> Camera {
    let scale = ((width - 80.0) / layout.width.max(1.0))
        .min((height - 80.0) / layout.height.max(1.0))
        .clamp(MIN_SCALE, 1.0);
    Camera {
        x: (width - layout.width * scale) / 2.0,
        y: ((height - layout.height * scale) / 2.0).max(24.0),
        scale,
    }
}

/// Curva entre los bordes enfrentados de dos nodos, y su punto medio.
fn edge_path(from: NodeBox, to: NodeBox) -> (String, f64, f64) {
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
    entry: TableEntry,
    node: NodeBox,
    focus: Memo<Focus>,
    order: usize,
) -> impl IntoView {
    let reference = TableRef {
        db,
        schema: entry.schema.clone(),
        table: entry.table.name.clone(),
    };
    let foreign: Vec<&String> = entry
        .table
        .foreign_keys
        .iter()
        .flat_map(|key| &key.columns)
        .collect();
    let mut columns = entry.table.columns.clone();
    columns.sort_by_key(|column| {
        (
            !column.is_primary_key,
            !foreign.contains(&&column.name),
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
            } else if foreign.contains(&&column.name) {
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

    view! {
        <button
            type="button"
            class=move || format!("er-node er-node--{}", focus.get().class())
            style=format!(
                "left:{}px;top:{}px;width:{}px;height:{}px;--order:{}",
                node.x, node.y, node.width, node.height, order.min(30),
            )
            aria-pressed=move || (focus.get() == Focus::Selected).to_string()
            on:click=move |event| {
                event.stop_propagation();
                workspace.select(reference.clone());
            }
        >
            <span class="er-node__title">{entry.table.name}</span>
            {rows}
            {(hidden > 0).then(|| view! { <span class="er-node__more">{format!("+{hidden} columnas")}</span> })}
        </button>
    }
}

fn graph(workspace: Workspace, db: DbRef, model: SchemaModel, plan: Layout) -> impl IntoView {
    let viewport = NodeRef::<leptos::html::Div>::new();
    let camera = RwSignal::new(Camera {
        x: 40.0,
        y: 40.0,
        scale: 1.0,
    });
    // Último punto del arrastre y si llegó a moverse (para distinguirlo de un clic).
    let drag = StoredValue::new(None::<(i32, i32, bool)>);
    let size = move || {
        viewport
            .get_untracked()
            .map(|element| {
                (
                    f64::from(element.client_width()),
                    f64::from(element.client_height()),
                )
            })
            .unwrap_or((1000.0, 700.0))
    };

    let model = StoredValue::new(model);
    let plan = StoredValue::new(plan);
    let selected = Memo::new({
        let db = db.clone();
        move |_| {
            workspace
                .selected
                .get()
                .filter(|table| table.db == db)
                .and_then(|table| model.with_value(|m| m.find(&table.schema, &table.table)))
        }
    });

    let fit_all = move || {
        let (width, height) = size();
        camera.set(plan.with_value(|plan| fit(plan, width, height)));
    };

    // Primer encuadre; después, la cámara acompaña a la selección sin mover los nodos.
    Effect::new(move |previous: Option<()>| {
        let target = selected.get();
        let first = previous.is_none();
        request_animation_frame(move || {
            if first {
                fit_all();
            }
            if let Some(index) = target {
                let node = plan.with_value(|plan| plan.nodes[index]);
                let (width, height) = size();
                camera.update(|camera| {
                    camera.scale = camera.scale.max(0.75);
                    camera.x = width / 2.0 - (node.x + node.width / 2.0) * camera.scale;
                    camera.y = height / 2.0 - (node.y + node.height / 2.0) * camera.scale;
                });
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

    let edges = model.with_value(|m| {
        m.edges
            .iter()
            .map(|edge| {
                let (from, to) = (edge.from, edge.to);
                let (path, x, y) =
                    plan.with_value(|plan| edge_path(plan.nodes[from], plan.nodes[to]));
                let many = edge.cardinality == Cardinality::ManyToMany;
                let class = move || {
                    let state = match selected.get() {
                        None => "neutral",
                        Some(index) if index == from || index == to => "active",
                        Some(_) => "muted",
                    };
                    let kind = if many { " er-edge--many" } else { "" };
                    format!("er-edge er-edge--{state}{kind}")
                };
                view! {
                    <g class=class>
                        <title>{edge.label.clone()}</title>
                        <path class="er-edge__line" d=path pathLength="1"></path>
                        <rect class="er-edge__pill" x=x - 18.0 y=y - 10.0 width="36" height="20" rx="10"></rect>
                        <text class="er-edge__text" x=x y=y + 4.0>{edge.cardinality.label()}</text>
                    </g>
                }
            })
            .collect_view()
    });

    let nodes = model.with_value(|m| {
        m.tables
            .iter()
            .cloned()
            .enumerate()
            .map(|(index, entry)| {
                let focus = Memo::new(move |_| {
                    let selected = selected.get();
                    model.with_value(|m| m.focus(selected, index))
                });
                let node = plan.with_value(|plan| plan.nodes[index]);
                table_node(workspace, db.clone(), entry, node, focus, index)
            })
            .collect_view()
    });

    let summary = move || {
        model.with_value(|m| {
            let totals = format!("{} tablas · {} relaciones", m.tables.len(), m.edges.len());
            let Some(index) = selected.get() else {
                return totals;
            };
            let related: Vec<String> = m
                .edges
                .iter()
                .filter(|edge| edge.from == index || edge.to == index)
                .map(|edge| {
                    let other = if edge.from == index {
                        edge.to
                    } else {
                        edge.from
                    };
                    format!(
                        "{} {}",
                        m.tables[other].table.name,
                        edge.cardinality.label()
                    )
                })
                .collect();
            let related = if related.is_empty() {
                "Sin relaciones".to_owned()
            } else {
                related.join(" · ")
            };
            format!(
                "Seleccionada: {} · {related} · {totals}",
                m.tables[index].table.name
            )
        })
    };

    view! {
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
                let (width, height) = size();
                zoom_at(width / 2.0, height / 2.0, 0.8);
            }>"−"</button>
            <button type="button" class="button" aria-label="Acercar" on:click=move |_| {
                let (width, height) = size();
                zoom_at(width / 2.0, height / 2.0, 1.25);
            }>"+"</button>
            <button type="button" class="button" on:click=move |_| fit_all()>"Ajustar"</button>
        </div>
        <p class="er-summary" role="status">{summary}</p>
    }
}

#[component]
pub fn SchemaView() -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let shell = expect_context::<Shell>();

    let escape = window_event_listener(leptos::ev::keydown, move |event| {
        // Con un diálogo abierto, Escape es suyo.
        let dialog_open = workspace.dialog.with_untracked(Option::is_some)
            || shell.dialog.with_untracked(Option::is_some);
        if event.key() != "Escape" || dialog_open {
            return;
        }
        if workspace.selected.get_untracked().is_some() {
            workspace.selected.set(None);
        } else {
            workspace.leave();
        }
    });
    on_cleanup(move || escape.remove());

    // Solo se reconstruye al cambiar de base o llegar su catálogo.
    let content = Memo::new(move |_| {
        let db = workspace.open.get()?;
        let database = workspace.catalogs.with(|catalogs| {
            catalogs
                .get(&db.connection)?
                .databases
                .iter()
                .find(|database| database.name == db.database)
                .cloned()
        });
        Some((db, database))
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

    view! {
        <header class="er-header">
            <button type="button" class="button" on:click=move |_| workspace.leave()>"← Mapa"</button>
            <strong>{move || workspace.open.get().map(|db| db.database)}</strong>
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
                "Actualizar"
            </button>
            <span class="er-status" role="status">{status}</span>
        </header>
        {move || {
            content.get().map(|(db, database)| match database {
                Some(database) => {
                    let model = SchemaModel::new(&database);
                    if model.tables.is_empty() {
                        view! { <p class="er-message">"Esta base no tiene tablas."</p> }.into_any()
                    } else {
                        let plan = layout(&model);
                        graph(workspace, db, model, plan).into_any()
                    }
                }
                None => view! { <p class="er-message">"Leyendo catálogo…"</p> }.into_any(),
            })
        }}
    }
}

#[cfg(test)]
mod tests {
    use super::freshness_label;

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
}
