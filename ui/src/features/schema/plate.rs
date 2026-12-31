// SPDX-License-Identifier: GPL-3.0-or-later

//! Placa estelar del ERD (F-04, #72, #75): columna de tablas, lienzo en canvas, barra de
//! herramientas, leyenda de magnitudes y espejo accesible.
//!
//! El lienzo no crea DOM por tabla: se repinta por `requestAnimationFrame` solo cuando cambia
//! algo (cámara, foco, filtro, hover) o hay una animación en curso. La columna izquierda es el
//! equivalente accesible: un `listbox` virtualizado con `aria-activedescendant` que comparte
//! la tabla activa y la selección con el lienzo. Una región viva anuncia cada movimiento.

use std::sync::Arc;

use arka_db_contract::schema::SchemaGraphDto;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

use crate::features::map::Workspace;
use crate::features::schema::export::{download, erd_filename, ErdFormat, SvgPalette};
use crate::features::schema::relations::Focus;
use crate::features::schema::star_canvas::{draw, Frame, Palette, Scratch};
use crate::features::schema::starfield::{
    cycle_related, describe, ease_out, focus_camera, initial_camera, list_order, list_step, lod,
    neighbourhood_rect, neighbourhood_summary, star_radius, step, visible_mask, volume_label,
    Camera, Direction, FocusMap, KindFilter, Layout, Lod, StarIndex,
};
use crate::features::settings::Shell;
use crate::features::tree::model::{DbRef, TableRef};
use crate::i18n::{t, tf};

const ROW_HEIGHT: f64 = 30.0;
const OVERSCAN: usize = 8;
const FADE_MS: f64 = 320.0;
const DAWN_MS: f64 = 1100.0;
const CAMERA_MS: f64 = 420.0;
const LAYOUT_KEY: &str = "arka-db.erd.layout";
/// Ayuda de teclado de la carta (clave i18n).
const KEYS_HELP: &str = "erd.keys_help";

fn now() -> f64 {
    js_sys::Date::now()
}

fn root() -> Option<web_sys::Element> {
    web_sys::window()?.document()?.document_element()
}

fn reduced_motion() -> bool {
    let attribute = root()
        .and_then(|root| root.get_attribute("data-motion"))
        .is_some_and(|value| value == "reduced");
    attribute
        || web_sys::window()
            .and_then(|window| {
                window
                    .match_media("(prefers-reduced-motion: reduce)")
                    .ok()
                    .flatten()
            })
            .is_some_and(|query| query.matches())
}

fn theme_key() -> String {
    root()
        .and_then(|root| root.get_attribute("data-theme"))
        .unwrap_or_default()
}

fn load_layout() -> Layout {
    web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| storage.get_item(LAYOUT_KEY).ok().flatten())
        .map_or(Layout::Chart, |key| Layout::from_key(&key))
}

fn save_layout(layout: Layout) {
    if let Some(storage) =
        web_sys::window().and_then(|window| window.local_storage().ok().flatten())
    {
        let _ = storage.set_item(LAYOUT_KEY, layout.key());
    }
}

/// Descarga una URL `data:` (PNG rasterizado en el propio canvas).
fn download_url(filename: &str, url: &str) {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    let Ok(anchor) = document
        .create_element("a")
        .map(|element| element.unchecked_into::<web_sys::HtmlAnchorElement>())
    else {
        return;
    };
    anchor.set_href(url);
    anchor.set_download(filename);
    if let Some(body) = document.body() {
        let _ = body.append_child(&anchor);
    }
    anchor.click();
    anchor.remove();
}

#[derive(Debug, Clone, Copy, Default)]
struct Motion {
    fade_start: f64,
    dawn_start: f64,
    camera: Option<(Camera, Camera, f64)>,
}

struct Renderer {
    ctx: CanvasRenderingContext2d,
    palette: Palette,
    theme: String,
}

fn context(canvas: &HtmlCanvasElement) -> Option<CanvasRenderingContext2d> {
    canvas
        .get_context("2d")
        .ok()
        .flatten()
        .and_then(|context| context.dyn_into::<CanvasRenderingContext2d>().ok())
}

/// Icono de trazo de la retícula (anillo y cruz), el mismo motivo que en el lienzo.
fn reticle_icon() -> impl IntoView {
    view! {
        <svg class="er-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
            <circle cx="8" cy="8" r="4.5" />
            <path d="M8 0.5v3.5M8 12v3.5M0.5 8h3.5M12 8h3.5" />
        </svg>
    }
}

#[allow(clippy::too_many_lines)]
pub fn plate_view(
    workspace: Workspace,
    db: DbRef,
    graph: Arc<SchemaGraphDto>,
    on_open: Callback<()>,
) -> impl IntoView {
    let initial_layout = load_layout();
    let layout = RwSignal::new(initial_layout);
    let index = StoredValue::new(StarIndex::build(&graph, initial_layout));
    let total_tables = graph.nodes.len();
    let total_edges = graph.edges.len();
    let database = graph.database.clone();
    let graph = StoredValue::new(graph);
    let basis = index.with_value(|index| index.basis);

    let focus = StoredValue::new(FocusMap::default());
    let previous = StoredValue::new(FocusMap::default());
    let focus_version = RwSignal::new(0u64);
    let index_version = RwSignal::new(0u64);
    let tick = RwSignal::new(0u64);

    let camera = RwSignal::new(Camera {
        x: 40.0,
        y: 40.0,
        scale: 0.5,
    });
    let size = StoredValue::new((0.0f64, 0.0f64, 1.0f64));
    let user_moved = StoredValue::new(false);
    let motion = StoredValue::new(Motion::default());
    let pending = StoredValue::new(false);

    let kind_filter = RwSignal::new(KindFilter::All);
    let isolate = RwSignal::new(false);
    let search = RwSignal::new(String::new());
    let active = RwSignal::new(None::<usize>);
    let hover = RwSignal::new(None::<usize>);
    let hover_edge = RwSignal::new(None::<usize>);
    let tip = RwSignal::new(None::<(f64, f64, String, String, bool)>);
    let live = RwSignal::new(String::new());
    let export_open = RwSignal::new(false);
    let legend_open = RwSignal::new(true);

    let sky = NodeRef::<leptos::html::Div>::new();
    let canvas = NodeRef::<leptos::html::Canvas>::new();
    let list = NodeRef::<leptos::html::Div>::new();
    let scroll_top = RwSignal::new(0.0f64);
    let list_height = RwSignal::new(720.0f64);
    let renderer = StoredValue::new_local(None::<Renderer>);
    let scratch = StoredValue::new_local(Scratch::default());

    let selected = Memo::new({
        let db = db.clone();
        move |_| {
            index_version.track();
            let table = workspace.selected.get().filter(|table| table.db == db)?;
            index.with_value(|index| index.position(&table.schema, &table.table))
        }
    });

    let mask = Memo::new(move |_| {
        focus_version.track();
        index_version.track();
        let kind = kind_filter.get();
        let isolated = isolate.get();
        index.with_value(|index| {
            focus.with_value(|focus| visible_mask(index, kind, isolated, focus))
        })
    });

    let order = Memo::new(move |_| {
        let needle = search.get();
        let mask = mask.get();
        graph.with_value(|graph| {
            let names: Vec<&str> = graph
                .nodes
                .iter()
                .map(|node| node.table.name.as_str())
                .collect();
            index.with_value(|index| list_order(index, &names, &mask, &needle))
        })
    });

    /* Cámara y animación ------------------------------------------------- */

    let animate_camera = move |target: Camera| {
        if reduced_motion() {
            motion.update_value(|motion| motion.camera = None);
            camera.set(target);
        } else {
            let from = camera.get_untracked();
            motion.update_value(|motion| motion.camera = Some((from, target, now())));
            tick.update(|tick| *tick += 1);
        }
    };
    let stop_camera = move || motion.update_value(|motion| motion.camera = None);

    let fit_all = move |animated: bool| {
        let (width, height, _) = size.get_value();
        if width <= 0.0 {
            return;
        }
        let target = index.with_value(|index| Camera::fit(index.bounds, width, height));
        if animated {
            animate_camera(target);
        } else {
            camera.set(target);
        }
    };

    let zoom_center = move |factor: f64| {
        let (width, height, _) = size.get_value();
        user_moved.set_value(true);
        stop_camera();
        camera.update(|camera| *camera = camera.zoom_at(width / 2.0, height / 2.0, factor));
    };

    // Pinta un fotograma; devuelve `true` si hay una animación en curso.
    let render = move || -> bool {
        let Some(element) = canvas.try_get_untracked().flatten() else {
            return false;
        };
        let (width, height, ratio) = size.get_value();
        if width <= 0.0 || height <= 0.0 {
            return false;
        }
        let reduced = reduced_motion();
        let time = now();
        let mut animating = false;

        let state = motion.get_value();
        if let Some((from, to, start)) = state.camera {
            let progress = if reduced {
                1.0
            } else {
                (time - start) / CAMERA_MS
            };
            camera.set(from.lerp(to, ease_out(progress)));
            if progress >= 1.0 {
                motion.update_value(|motion| motion.camera = None);
            } else {
                animating = true;
            }
        }
        let fade = if reduced {
            1.0
        } else {
            ease_out((time - state.fade_start) / FADE_MS)
        };
        let dawn = if reduced {
            1.0
        } else {
            ((time - state.dawn_start) / DAWN_MS).clamp(0.0, 1.0)
        };
        animating |= fade < 1.0 || dawn < 1.0;

        let theme = theme_key();
        renderer.update_value(|slot| {
            let stale = slot.as_ref().is_none_or(|renderer| renderer.theme != theme);
            if stale {
                if let Some(ctx) = slot
                    .take()
                    .map(|renderer| renderer.ctx)
                    .or_else(|| context(&element))
                {
                    *slot = Some(Renderer {
                        ctx,
                        palette: Palette::read(&element),
                        theme: theme.clone(),
                    });
                }
            }
        });

        let camera_now = camera.get_untracked();
        let active_now = active.get_untracked();
        let hover_now = hover.get_untracked();
        let hover_edge_now = hover_edge.get_untracked();
        mask.with_untracked(|mask| {
            renderer.with_value(|renderer| {
                let Some(renderer) = renderer else { return };
                graph.with_value(|graph| {
                    index.with_value(|index| {
                        focus.with_value(|focus| {
                            previous.with_value(|previous| {
                                scratch.update_value(|scratch| {
                                    let frame = Frame {
                                        graph,
                                        index,
                                        focus,
                                        previous,
                                        fade,
                                        dawn,
                                        mask,
                                        camera: camera_now,
                                        width,
                                        height,
                                        ratio,
                                        active: active_now,
                                        hover: hover_now,
                                        hover_edge: hover_edge_now,
                                    };
                                    draw(&renderer.ctx, &frame, &renderer.palette, scratch);
                                });
                            });
                        });
                    });
                });
            });
        });
        animating
    };

    // Un único `requestAnimationFrame` pendiente: los cambios se agrupan en el siguiente
    // fotograma y el bucle se detiene cuando no hay nada que animar.
    // El tema (claro/oscuro) vive en los ajustes: al cambiarlos se relee la paleta.
    let shell = use_context::<Shell>();
    Effect::new(move |_| {
        if let Some(shell) = shell {
            shell.settings.track();
        }
        camera.track();
        focus_version.track();
        mask.track();
        active.track();
        hover.track();
        hover_edge.track();
        index_version.track();
        tick.track();
        // Los rótulos del lienzo se traducen al pintar: cambiar de idioma repinta.
        let _ = crate::i18n::language();
        if pending.get_value() {
            return;
        }
        pending.set_value(true);
        request_animation_frame(move || {
            pending.set_value(false);
            if render() {
                tick.update(|tick| *tick += 1);
            }
        });
    });

    /* Tamaño del lienzo ---------------------------------------------------- */

    let selected_point = move || -> (f64, f64) {
        selected
            .get_untracked()
            .and_then(|table| index.with_value(|index| index.stars.get(table).map(|s| (s.x, s.y))))
            .unwrap_or((0.0, 0.0))
    };

    let resize = move || {
        let (Some(element), Some(canvas_element)) = (sky.get_untracked(), canvas.get_untracked())
        else {
            return;
        };
        let width = f64::from(element.client_width());
        let height = f64::from(element.client_height());
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        let ratio = web_sys::window().map_or(1.0, |window| window.device_pixel_ratio().max(1.0));
        canvas_element.set_width((width * ratio).round() as u32);
        canvas_element.set_height((height * ratio).round() as u32);
        let first = size.get_value().0 <= 0.0;
        size.set_value((width, height, ratio));
        if first {
            motion.update_value(|motion| {
                motion.dawn_start = now();
                motion.fade_start = 0.0;
            });
        }
        if !user_moved.get_value() {
            match selected.get_untracked().and_then(|_| {
                focus.with_value(|focus| index.with_value(|index| neighbourhood_rect(index, focus)))
            }) {
                Some(rect) => {
                    let base = index.with_value(|index| Camera::fit(index.bounds, width, height));
                    let anchor = selected_point();
                    camera.set(focus_camera(base, rect, anchor, width, height).unwrap_or(base));
                }
                None => {
                    camera.set(index.with_value(|index| initial_camera(index, width, height)));
                }
            }
        }
        tick.update(|tick| *tick += 1);
    };

    let resize_observer = StoredValue::new_local(
        None::<(
            web_sys::ResizeObserver,
            wasm_bindgen::closure::Closure<dyn FnMut(js_sys::Array, web_sys::ResizeObserver)>,
        )>,
    );
    Effect::new(move |_| {
        request_animation_frame(move || {
            // La lámina puede haberse cerrado antes de este fotograma.
            let Some(element) = sky.try_get_untracked().flatten() else {
                return;
            };
            if resize_observer.with_value(Option::is_some) {
                return;
            }
            let callback = wasm_bindgen::closure::Closure::<
                dyn FnMut(js_sys::Array, web_sys::ResizeObserver),
            >::new(
                move |_entries: js_sys::Array, _observer: web_sys::ResizeObserver| resize(),
            );
            if let Ok(observer) = web_sys::ResizeObserver::new(callback.as_ref().unchecked_ref()) {
                observer.observe(element.unchecked_ref::<web_sys::Element>());
                resize_observer.set_value(Some((observer, callback)));
            }
            resize();
        });
    });
    on_cleanup(move || {
        resize_observer.update_value(|slot| {
            if let Some((observer, _callback)) = slot.take() {
                observer.disconnect();
            }
        });
    });

    /* Selección, tabla activa y anuncios -------------------------------- */

    let table_ref = {
        let db = db.clone();
        move |table: usize| -> Option<TableRef> {
            graph.with_value(|graph| {
                graph.nodes.get(table).map(|node| TableRef {
                    db: db.clone(),
                    schema: node.schema.clone(),
                    table: node.table.name.clone(),
                })
            })
        }
    };
    let select = {
        let table_ref = table_ref.clone();
        move |table: usize| {
            if let Some(reference) = table_ref(table) {
                active.set(Some(table));
                workspace.select(reference);
            }
        }
    };

    let describe_table = move |table: usize| -> String {
        graph.with_value(|graph| {
            index.with_value(|index| focus.with_value(|focus| describe(graph, index, focus, table)))
        })
    };

    let reveal = move |table: usize| {
        let (width, height, _) = size.get_value();
        if width <= 0.0 {
            return;
        }
        let current = camera.get_untracked();
        let Some(star) = index.with_value(|index| index.stars.get(table).copied()) else {
            return;
        };
        let margin = 56.0 / current.scale;
        let view = current.view_rect(width, height).expand(-margin, -margin);
        if !view.contains(star.x, star.y) {
            animate_camera(current.centered_on(star.x, star.y, width, height, current.scale));
        }
    };

    let set_active = move |table: usize| {
        active.set(Some(table));
        reveal(table);
        live.set(describe_table(table));
    };

    Effect::new(move |previous_run: Option<()>| {
        let target = selected.get();
        let computed = index.with_value(|index| FocusMap::compute(index, target));
        focus.update_value(|current| {
            let old = std::mem::replace(current, computed);
            previous.set_value(old);
        });
        motion.update_value(|motion| motion.fade_start = now());
        focus_version.update(|version| *version += 1);
        match target {
            Some(table) => {
                active.set(Some(table));
                let summary = graph.with_value(|graph| {
                    focus.with_value(|focus| neighbourhood_summary(graph, focus))
                });
                live.set(tf(
                    "erd.live.selected",
                    &[("summary", &summary.unwrap_or_default())],
                ));
                let (width, height, _) = size.get_value();
                if width > 0.0 {
                    let rect = focus.with_value(|focus| {
                        index.with_value(|index| neighbourhood_rect(index, focus))
                    });
                    let anchor = selected_point();
                    if let Some(target) = rect.and_then(|rect| {
                        focus_camera(camera.get_untracked(), rect, anchor, width, height)
                    }) {
                        animate_camera(target);
                    }
                }
            }
            None => {
                if isolate.get_untracked() {
                    isolate.set(false);
                }
                if previous_run.is_some() {
                    live.set(t("erd.live.no_selection").to_owned());
                }
            }
        }
    });

    /* Columna de tablas (listbox virtualizado) ---------------------------- */

    let scroll_to_row = move |table: usize| {
        let Some(position) = order.with_untracked(|order| order.iter().position(|t| *t == table))
        else {
            return;
        };
        let Some(element) = list.get_untracked() else {
            return;
        };
        let top = position as f64 * ROW_HEIGHT;
        let height = f64::from(element.client_height()).max(ROW_HEIGHT);
        let current = f64::from(element.scroll_top());
        let next = if top < current {
            top
        } else if top + ROW_HEIGHT > current + height {
            top + ROW_HEIGHT - height
        } else {
            return;
        };
        element.set_scroll_top(next.round() as i32);
        scroll_top.set(next);
    };

    Effect::new(move |_| {
        if let Some(table) = active.get() {
            request_animation_frame(move || scroll_to_row(table));
        }
    });

    let rows = Memo::new(move |_| {
        let top = scroll_top.get();
        let height = list_height.get().max(480.0);
        order.with(|order| {
            let start = ((top / ROW_HEIGHT).floor() as usize).saturating_sub(OVERSCAN);
            let end =
                (start + (height / ROW_HEIGHT).ceil() as usize + 2 * OVERSCAN).min(order.len());
            (start..end)
                .map(|position| (position, order[position]))
                .collect::<Vec<_>>()
        })
    });

    let relation_label = move |table: usize| -> Option<&'static str> {
        graph.with_value(|graph| {
            focus.with_value(|focus| {
                let selected = focus.selected?;
                focus.edges.iter().find_map(|edge| {
                    let edge = graph.edges.get(*edge)?;
                    let touches = (edge.from == selected && edge.to == table)
                        || (edge.to == selected && edge.from == table);
                    touches.then(|| edge.cardinality.label())
                })
            })
        })
    };

    let multi_schema = graph.with_value(|graph| {
        graph
            .nodes
            .first()
            .is_some_and(|first| graph.nodes.iter().any(|node| node.schema != first.schema))
    });

    let row_view = {
        let select = select.clone();
        move |(position, table): (usize, usize)| {
            let (name, schema, magnitude, volume, view) = graph.with_value(|graph| {
                let node = &graph.nodes[table];
                let star = index.with_value(|index| index.stars[table]);
                (
                    node.table.name.clone(),
                    node.schema.clone(),
                    star.magnitude,
                    volume_label(basis, node.table.size_bytes, node.table.columns.len()),
                    star.view,
                )
            });
            let state = move || {
                focus_version.track();
                focus.with_value(|focus| focus.of(table))
            };
            let select = select.clone();
            let select_dbl = select.clone();
            view! {
                <div
                    role="option"
                    id=format!("er-opt-{table}")
                    class=move || {
                        let mut class = format!("er-row er-row--{}", state().class());
                        if active.get() == Some(table) {
                            class.push_str(" is-active");
                        }
                        if view {
                            class.push_str(" er-row--view");
                        }
                        class
                    }
                    style=format!("top:{}px", position as f64 * ROW_HEIGHT)
                    aria-selected=move || (state() == Focus::Selected).to_string()
                    aria-setsize=move || order.with(Vec::len).to_string()
                    aria-posinset=(position + 1).to_string()
                    on:click=move |_| select(table)
                    on:dblclick=move |_| {
                        select_dbl(table);
                        on_open.run(());
                    }
                >
                    <span class="er-row__star" data-mag=magnitude.to_string() aria-hidden="true"></span>
                    <span class="er-row__name">
                        {multi_schema.then(|| view! { <span class="er-row__schema">{format!("{schema}.")}</span> })}
                        <span class="arka-name">{name}</span>
                        {view.then(|| view! { <span class="arka-sr-only">{move || t("erd.row.view_suffix")}</span> })}
                    </span>
                    <span class="er-row__mark">
                        {move || match state() {
                            Focus::Selected => view! {
                                {reticle_icon()}
                                <span class="arka-sr-only">{move || t("erd.row.selected")}</span>
                            }
                            .into_any(),
                            Focus::Related => view! {
                                <span class="er-row__card arka-mono">{relation_label(table).unwrap_or("")}</span>
                                <span class="arka-sr-only">{move || t("erd.row.related")}</span>
                            }
                            .into_any(),
                            _ => ().into_any(),
                        }}
                    </span>
                    <span class="er-row__volume arka-mono">{volume}</span>
                </div>
            }
        }
    };

    let list_keydown = {
        let select = select.clone();
        move |event: web_sys::KeyboardEvent| {
            let current = active.get_untracked();
            let next = match event.key().as_str() {
                "ArrowDown" => order.with_untracked(|order| list_step(order, current, 1)),
                "ArrowUp" => order.with_untracked(|order| list_step(order, current, -1)),
                "PageDown" => order.with_untracked(|order| list_step(order, current, 10)),
                "PageUp" => order.with_untracked(|order| list_step(order, current, -10)),
                "Home" => order.with_untracked(|order| order.first().copied()),
                "End" => order.with_untracked(|order| order.last().copied()),
                "ArrowRight" | "]" => focus.with_value(|focus| cycle_related(focus, current, true)),
                "ArrowLeft" | "[" => focus.with_value(|focus| cycle_related(focus, current, false)),
                "Enter" | " " => {
                    event.prevent_default();
                    if let Some(table) = current {
                        if event.key() == "Enter" && selected.get_untracked() == Some(table) {
                            on_open.run(());
                        } else {
                            select(table);
                        }
                    }
                    return;
                }
                _ => return,
            };
            event.prevent_default();
            if let Some(table) = next {
                set_active(table);
            }
        }
    };

    /* Lienzo: puntero, rueda y teclado ------------------------------------ */

    let drag = StoredValue::new(None::<(f64, f64, bool)>);
    let local = move |client_x: i32, client_y: i32| -> Option<(f64, f64)> {
        let element = sky.get_untracked()?;
        let rect = element.get_bounding_client_rect();
        Some((
            f64::from(client_x) - rect.left(),
            f64::from(client_y) - rect.top(),
        ))
    };
    let pick = move |sx: f64, sy: f64| -> Option<usize> {
        let current = camera.get_untracked();
        let (wx, wy) = current.to_world(sx, sy);
        let radius = (star_radius(14.0, current.scale) + 8.0) / current.scale;
        let cards = lod(current.scale) == Lod::Cards;
        index
            .with_value(|index| index.hit(wx, wy, radius, cards))
            .filter(|table| mask.with_untracked(|mask| mask.get(*table).copied().unwrap_or(false)))
    };
    let pick_edge = move |sx: f64, sy: f64| -> Option<usize> {
        scratch.with_value(|scratch| {
            scratch
                .edge_hits
                .iter()
                .find(|hit| hit.rect.contains(sx, sy))
                .map(|hit| hit.edge)
        })
    };

    let on_pointer_move = move |event: web_sys::PointerEvent| {
        let Some((sx, sy)) = local(event.client_x(), event.client_y()) else {
            return;
        };
        if let Some((x, y, moved)) = drag.get_value() {
            if event.buttons() == 0 {
                drag.set_value(None);
            } else {
                let (dx, dy) = (sx - x, sy - y);
                if moved || dx.abs() + dy.abs() >= 4.0 {
                    user_moved.set_value(true);
                    stop_camera();
                    camera.update(|camera| *camera = camera.pan(dx, dy));
                    drag.set_value(Some((sx, sy, true)));
                    tip.set(None);
                }
                return;
            }
        }
        let edge = pick_edge(sx, sy);
        let table = if edge.is_some() { None } else { pick(sx, sy) };
        if hover_edge.get_untracked() != edge {
            hover_edge.set(edge);
        }
        if hover.get_untracked() != table {
            hover.set(table);
        }
        let content = if let Some(edge) = edge {
            graph.with_value(|graph| {
                graph
                    .edges
                    .get(edge)
                    .map(|edge| (edge.cardinality.label().to_owned(), edge.label.clone()))
            })
        } else {
            table.map(|table| {
                graph.with_value(|graph| {
                    let node = &graph.nodes[table];
                    let relations = index.with_value(|index| index.adjacency[table].len());
                    let magnitude = index.with_value(|index| index.stars[table].magnitude);
                    (
                        node.table.name.clone(),
                        tf(
                            "erd.tip.detail",
                            &[
                                ("magnitude", &magnitude.to_string()),
                                (
                                    "volume",
                                    &volume_label(
                                        basis,
                                        node.table.size_bytes,
                                        node.table.columns.len(),
                                    ),
                                ),
                                ("relations", &relations.to_string()),
                            ],
                        ),
                    )
                })
            })
        };
        // Cerca del borde derecho el tooltip se abre hacia la izquierda.
        let flip = sx > size.get_value().0 - 300.0;
        tip.set(content.map(|(title, detail)| (sx, sy, title, detail, flip)));
    };

    let sky_keydown = {
        let select = select.clone();
        move |event: web_sys::KeyboardEvent| {
            let key = event.key();
            let current = active.get_untracked().or_else(|| selected.get_untracked());
            if let Some(direction) = Direction::from_key(&key) {
                event.prevent_default();
                if event.shift_key() {
                    let (dx, dy) = match direction {
                        Direction::Up => (0.0, 80.0),
                        Direction::Down => (0.0, -80.0),
                        Direction::Left => (80.0, 0.0),
                        Direction::Right => (-80.0, 0.0),
                    };
                    user_moved.set_value(true);
                    stop_camera();
                    camera.update(|camera| *camera = camera.pan(dx, dy));
                    return;
                }
                let next = match current {
                    Some(from) => index.with_value(|index| {
                        mask.with_untracked(|mask| step(index, from, direction, mask))
                    }),
                    // Sin tabla activa se empieza por la más brillante visible.
                    None => index.with_value(|index| {
                        mask.with_untracked(|mask| {
                            index
                                .priority
                                .iter()
                                .copied()
                                .find(|table| mask.get(*table).copied().unwrap_or(false))
                        })
                    }),
                };
                match next {
                    Some(table) => set_active(table),
                    None => live.set(t("erd.live.no_more").to_owned()),
                }
                return;
            }
            match key.as_str() {
                "+" | "=" => zoom_center(1.25),
                "-" | "_" => zoom_center(0.8),
                "0" => {
                    user_moved.set_value(false);
                    fit_all(true);
                }
                "Enter" | " " => {
                    let Some(table) = current else {
                        live.set(t("erd.live.no_active").to_owned());
                        event.prevent_default();
                        return;
                    };
                    if key == "Enter" && selected.get_untracked() == Some(table) {
                        on_open.run(());
                    } else {
                        select(table);
                    }
                }
                "]" | "[" => {
                    let next = focus.with_value(|focus| cycle_related(focus, current, key == "]"));
                    match next {
                        Some(table) => set_active(table),
                        None => live.set(t("erd.live.no_related").to_owned()),
                    }
                }
                "Home" | "End" => {
                    let next = order.with_untracked(|order| {
                        if key == "Home" {
                            order.first().copied()
                        } else {
                            order.last().copied()
                        }
                    });
                    if let Some(table) = next {
                        set_active(table);
                    }
                }
                _ => return,
            }
            event.prevent_default();
        }
    };

    let click_select = select.clone();
    let dbl_select = select.clone();

    /* Exportación ------------------------------------------------------------ */

    let connection_name = {
        let db = db.clone();
        move || {
            workspace
                .targets
                .with_untracked(|targets| {
                    targets
                        .get(&db.connection)
                        .map(|target| target.name.clone())
                })
                .unwrap_or_else(|| db.connection.clone())
        }
    };
    let export_text = {
        let connection_name = connection_name.clone();
        let database = database.clone();
        move |format: ErdFormat| {
            let Some(element) = canvas.get_untracked() else {
                return;
            };
            let palette = Palette::read(&element);
            let svg_palette = SvgPalette {
                background: palette.bg,
                node: palette.plate,
                line: palette.line_strong,
                text: palette.fg1,
                muted: palette.fg2,
                accent: palette.brand,
                font_ui: palette.font_ui,
                font_mono: palette.font_mono,
            };
            let content = graph.with_value(|graph| format.render(graph, &svg_palette));
            let filename = erd_filename(&connection_name(), &database, format.extension());
            download(&filename, &content, format.mime());
            export_open.set(false);
        }
    };
    let export_png = {
        let database = database.clone();
        move || {
            let Some(element) = canvas.get_untracked() else {
                return;
            };
            let Some(document) = web_sys::window().and_then(|window| window.document()) else {
                return;
            };
            let Ok(target) = document
                .create_element("canvas")
                .map(|element| element.unchecked_into::<HtmlCanvasElement>())
            else {
                return;
            };
            let bounds = index.with_value(|index| index.bounds);
            let scale = (4096.0 / bounds.width().max(1.0))
                .min(4096.0 / bounds.height().max(1.0))
                .min(1.0);
            let width = (bounds.width() * scale + 96.0).ceil();
            let height = (bounds.height() * scale + 96.0).ceil();
            target.set_width(width as u32);
            target.set_height(height as u32);
            let Some(ctx) = context(&target) else {
                return;
            };
            let palette = Palette::read(&element);
            let camera = Camera::fit(bounds, width, height);
            let mut scratch = Scratch::default();
            mask.with_untracked(|mask| {
                graph.with_value(|graph| {
                    index.with_value(|index| {
                        focus.with_value(|focus| {
                            let frame = Frame {
                                graph,
                                index,
                                focus,
                                previous: focus,
                                fade: 1.0,
                                dawn: 1.0,
                                mask,
                                camera,
                                width,
                                height,
                                ratio: 1.0,
                                active: None,
                                hover: None,
                                hover_edge: None,
                            };
                            draw(&ctx, &frame, &palette, &mut scratch);
                        });
                    });
                });
            });
            if let Ok(url) = target.to_data_url_with_type("image/png") {
                download_url(&erd_filename(&connection_name(), &database, "png"), &url);
            }
            export_open.set(false);
        }
    };
    let close_export = window_event_listener(leptos::ev::click, move |_| export_open.set(false));
    on_cleanup(move || close_export.remove());

    let set_layout = move |next: Layout| {
        if layout.get_untracked() == next {
            return;
        }
        layout.set(next);
        save_layout(next);
        let rebuilt = graph.with_value(|graph| StarIndex::build(graph, next));
        index.set_value(rebuilt);
        index_version.update(|version| *version += 1);
        user_moved.set_value(false);
        fit_all(true);
    };

    /* Textos ----------------------------------------------------------------- */

    let summary = move || {
        focus_version.track();
        graph.with_value(|graph| {
            focus.with_value(|focus| {
                neighbourhood_summary(graph, focus).map_or_else(
                    || {
                        tf(
                            "erd.summary",
                            &[
                                ("tables", &total_tables.to_string()),
                                ("relations", &total_edges.to_string()),
                            ],
                        )
                    },
                    |summary| {
                        tf(
                            "erd.summary.selected",
                            &[("summary", &summary), ("tables", &total_tables.to_string())],
                        )
                    },
                )
            })
        })
    };
    let sky_database = database.clone();
    let sky_label = move || {
        tf(
            "erd.sky_label",
            &[
                ("database", &sky_database),
                ("tables", &total_tables.to_string()),
                ("keys", t(KEYS_HELP)),
            ],
        )
    };
    let list_database = database.clone();
    let list_label = move || tf("erd.list_label", &[("database", &list_database)]);

    view! {
        <div class="er-plate">
            <aside class="er-index" aria-label=move || t("erd.index_aria")>
                <div class="column-header">
                    // Cuenta tablas y vistas: el árbol las separa en dos carpetas.
                    <h2 title=move || t("erd.kind.all")>{move || t("erd.index_title")}</h2>
                    <span class="count-badge">
                        {move || {
                            let shown = order.with(Vec::len);
                            if shown == total_tables {
                                total_tables.to_string()
                            } else {
                                format!("{shown}/{total_tables}")
                            }
                        }}
                    </span>
                </div>
                <div class="column-search">
                    <input
                        class="field"
                        type="search"
                        placeholder=move || t("erd.search")
                        aria-label=move || t("erd.search")
                        aria-controls="er-index-list"
                        prop:value=move || search.get()
                        on:input=move |event| {
                            search.set(event_target_value(&event));
                            scroll_top.set(0.0);
                            if let Some(element) = list.get_untracked() {
                                element.set_scroll_top(0);
                            }
                        }
                        on:keydown=move |event: web_sys::KeyboardEvent| {
                            if event.key() == "ArrowDown" {
                                event.prevent_default();
                                if let Some(first) = order.with_untracked(|order| order.first().copied()) {
                                    if active.get_untracked().is_none_or(|table| {
                                        !order.with_untracked(|order| order.contains(&table))
                                    }) {
                                        active.set(Some(first));
                                    }
                                }
                                if let Some(element) = list.get_untracked() {
                                    let _ = element.focus();
                                }
                            }
                        }
                    />
                </div>
                <div
                    class="er-index__scroll"
                    node_ref=list
                    id="er-index-list"
                    role="listbox"
                    tabindex="0"
                    aria-label=list_label
                    aria-activedescendant=move || active.get().and_then(|table| {
                        rows.with(|rows| rows.iter().any(|(_, t)| *t == table))
                            .then(|| format!("er-opt-{table}"))
                    })
                    on:scroll=move |_| {
                        if let Some(element) = list.get_untracked() {
                            scroll_top.set(f64::from(element.scroll_top()));
                            list_height.set(f64::from(element.client_height()));
                        }
                    }
                    on:keydown=list_keydown
                    on:focus=move |_| {
                        if let Some(element) = list.get_untracked() {
                            list_height.set(f64::from(element.client_height()));
                        }
                        if active.get_untracked().is_none() {
                            if let Some(first) = order.with_untracked(|order| order.first().copied()) {
                                active.set(Some(first));
                            }
                        }
                    }
                >
                    <div
                        class="er-index__track"
                        style=move || format!("height:{}px", order.with(Vec::len) as f64 * ROW_HEIGHT)
                    >
                        <For each=move || rows.get() key=|row| *row children=row_view.clone() />
                    </div>
                </div>
                <Show when=move || order.with(Vec::is_empty)>
                    <p class="er-index__empty">
                        {move || {
                            let needle = search.get();
                            if needle.trim().is_empty() {
                                t("erd.empty_filter").to_owned()
                            } else {
                                tf("erd.empty_search", &[("search", needle.trim())])
                            }
                        }}
                    </p>
                </Show>
            </aside>

            <section class="er-stage" aria-label=move || t("erd.stage")>
                <div class="er-toolbar" role="toolbar" aria-label=move || t("erd.toolbar")>
                    <div class="er-toolbar__group" role="group" aria-label=move || t("erd.zoom_group")>
                        <button
                            type="button"
                            class="button button--ghost er-tool"
                            aria-label=move || t("erd.fit_aria")
                            on:click=move |_| {
                                user_moved.set_value(false);
                                fit_all(true);
                            }
                        >
                            <svg class="er-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
                                <path d="M1.5 5.5v-4h4M10.5 1.5h4v4M14.5 10.5v4h-4M5.5 14.5h-4v-4" />
                            </svg>
                            <span class="er-tool__label">{move || t("map.fit")}</span>
                        </button>
                        <button type="button" class="button button--ghost er-tool er-tool--icon" aria-label=move || t("map.zoom_out") on:click=move |_| zoom_center(0.8)>
                            <svg class="er-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M3 8h10" /></svg>
                        </button>
                        <output class="er-zoom arka-mono" aria-label=move || t("map.zoom_level")>
                            {move || format!("{:.0} %", camera.get().scale * 100.0)}
                        </output>
                        <button type="button" class="button button--ghost er-tool er-tool--icon" aria-label=move || t("map.zoom_in") on:click=move |_| zoom_center(1.25)>
                            <svg class="er-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M3 8h10M8 3v10" /></svg>
                        </button>
                    </div>
                    <div class="er-toolbar__group er-segmented" role="group" aria-label=move || t("erd.layout")>
                        {Layout::ALL.into_iter().map(|option| view! {
                            <button
                                type="button"
                                class="er-segmented__item"
                                aria-pressed=move || (layout.get() == option).to_string()
                                on:click=move |_| set_layout(option)
                            >
                                {move || option.label()}
                            </button>
                        }).collect_view()}
                    </div>
                    <div class="er-toolbar__group">
                        <select
                            class="field er-select"
                            aria-label=move || t("erd.kind_filter")
                            on:change=move |event| kind_filter.set(KindFilter::from_key(&event_target_value(&event)))
                        >
                            {KindFilter::ALL.into_iter().map(|option| view! {
                                <option value=option.key() prop:selected=move || kind_filter.get() == option>
                                    {move || option.label()}
                                </option>
                            }).collect_view()}
                        </select>
                        <button
                            type="button"
                            class="button button--ghost er-tool"
                            aria-pressed=move || isolate.get().to_string()
                            disabled=move || selected.get().is_none()
                            aria-label=move || t("erd.isolate_aria")
                            title=move || t("erd.isolate_title")
                            on:click=move |_| isolate.update(|on| *on = !*on)
                        >
                            {reticle_icon()}
                            <span class="er-tool__label">{move || t("erd.isolate")}</span>
                        </button>
                    </div>
                    <div class="er-toolbar__group er-toolbar__group--end">
                        <button
                            type="button"
                            class="button button--ghost er-tool"
                            aria-expanded=move || legend_open.get().to_string()
                            aria-controls="er-legend"
                            aria-label=move || t("erd.legend_aria")
                            on:click=move |_| legend_open.update(|open| *open = !*open)
                        >
                            <svg class="er-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
                                <circle cx="4" cy="4.5" r="2.5" />
                                <circle cx="4" cy="11.5" r="1.2" />
                                <path d="M9 4.5h5.5M9 11.5h5.5" />
                            </svg>
                            <span class="er-tool__label">{move || t("map.legend")}</span>
                        </button>
                        <div class="er-menu">
                            <button
                                type="button"
                                class="button er-tool"
                                aria-haspopup="menu"
                                aria-label=move || t("erd.export_aria")
                                aria-expanded=move || export_open.get().to_string()
                                on:click=move |event| {
                                    event.stop_propagation();
                                    export_open.update(|open| *open = !*open);
                                }
                            >
                                <svg class="er-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
                                    <path d="M8 1.5v9M4.5 7 8 10.5 11.5 7M2 14.5h12" />
                                </svg>
                                <span class="er-tool__label">{move || t("erd.export")}</span>
                            </button>
                            {move || {
                                let export_png = export_png.clone();
                                let export_text = export_text.clone();
                                export_open.get().then(move || view! {
                                    <div class="er-menu__list" role="menu" aria-label=move || t("erd.export_format")>
                                        <button
                                            type="button"
                                            role="menuitem"
                                            class="er-menu__item"
                                            on:click=move |event| {
                                                event.stop_propagation();
                                                export_png();
                                            }
                                        >
                                            <span>"PNG"</span>
                                            <span class="er-menu__hint">{move || t("erd.export.png_hint")}</span>
                                        </button>
                                        {ErdFormat::ALL.into_iter().map(|format| {
                                            let export_text = export_text.clone();
                                            view! {
                                                <button
                                                    type="button"
                                                    role="menuitem"
                                                    class="er-menu__item"
                                                    on:click=move |event| {
                                                        event.stop_propagation();
                                                        export_text(format);
                                                    }
                                                >
                                                    <span>{format.label()}</span>
                                                    <span class="er-menu__hint">
                                                        {move || match format {
                                                            ErdFormat::Svg => t("erd.export.svg_hint"),
                                                            ErdFormat::Mermaid => "erDiagram",
                                                            ErdFormat::Dbml => "dbdiagram.io",
                                                        }}
                                                    </span>
                                                </button>
                                            }
                                        }).collect_view()}
                                    </div>
                                })
                            }}
                        </div>
                    </div>
                </div>

                <div
                    class="er-sky"
                    node_ref=sky
                    tabindex="0"
                    role="application"
                    aria-roledescription=move || t("erd.roledescription")
                    aria-label=sky_label
                    aria-describedby="er-live"
                    on:keydown=sky_keydown
                    on:wheel=move |event| {
                        event.prevent_default();
                        let Some((sx, sy)) = local(event.client_x(), event.client_y()) else { return };
                        user_moved.set_value(true);
                        stop_camera();
                        let factor = (-event.delta_y() * 0.0015).exp();
                        camera.update(|camera| *camera = camera.zoom_at(sx, sy, factor));
                    }
                    on:pointerdown=move |event| {
                        if event.button() != 0 {
                            return;
                        }
                        if let Some((sx, sy)) = local(event.client_x(), event.client_y()) {
                            drag.set_value(Some((sx, sy, false)));
                        }
                    }
                    on:pointermove=on_pointer_move
                    on:pointerleave=move |_| {
                        hover.set(None);
                        hover_edge.set(None);
                        tip.set(None);
                    }
                    on:click=move |event| {
                        let dragged = drag.get_value().is_some_and(|(_, _, moved)| moved);
                        drag.set_value(None);
                        if dragged {
                            return;
                        }
                        let Some((sx, sy)) = local(event.client_x(), event.client_y()) else { return };
                        if pick_edge(sx, sy).is_some() {
                            return;
                        }
                        match pick(sx, sy) {
                            Some(table) => click_select(table),
                            None => workspace.deselect(),
                        }
                    }
                    on:dblclick=move |event| {
                        let Some((sx, sy)) = local(event.client_x(), event.client_y()) else { return };
                        if let Some(table) = pick(sx, sy) {
                            dbl_select(table);
                            on_open.run(());
                        }
                    }
                >
                    <canvas class="er-sky__canvas" node_ref=canvas aria-hidden="true"></canvas>
                    {move || tip.get().map(|(x, y, title, detail, flip)| view! {
                        <div
                            class="er-tip"
                            class:er-tip--flip=flip
                            role="tooltip"
                            style=format!("left:{x:.0}px;top:{y:.0}px")
                        >
                            <span class="er-tip__title arka-name">{title}</span>
                            <span class="er-tip__detail arka-mono">{detail}</span>
                        </div>
                    })}
                </div>

                <Show when=move || legend_open.get()>
                    <div class="er-legend" id="er-legend">
                        <p class="arka-label">{move || basis.title()}</p>
                        <ul class="er-legend__mags">
                            {move || basis.legend().into_iter().enumerate().map(|(level, text)| view! {
                                <li>
                                    <span class="er-legend__star" data-mag=level.to_string() aria-hidden="true"></span>
                                    <span class="arka-mono">{text}</span>
                                </li>
                            }).collect_view()}
                        </ul>
                        <ul class="er-legend__keys">
                            <li><span class="er-legend__glyph er-legend__glyph--selected">{reticle_icon()}</span>{move || t("erd.legend.selected")}</li>
                            <li><span class="er-legend__glyph er-legend__glyph--related" aria-hidden="true"></span>{move || t("erd.legend.related")}</li>
                            <li><span class="er-legend__glyph er-legend__glyph--rest" aria-hidden="true"></span>{move || t("erd.legend.rest")}</li>
                            <li><span class="er-legend__glyph er-legend__glyph--view" aria-hidden="true"></span>{move || t("erd.legend.view")}</li>
                        </ul>
                        <p class="er-legend__cards">{move || t("erd.legend.cardinality")} <span class="arka-mono">"1:1 · 1:N · N:M"</span></p>
                    </div>
                </Show>

                <p class="er-summary">
                    <span class="er-summary__text">{summary}</span>
                    <span class="er-summary__keys">{move || t("erd.keys_short")}</span>
                </p>
                <p id="er-live" class="arka-sr-only" role="status" aria-live="polite">{move || live.get()}</p>
            </section>
        </div>
    }
}
