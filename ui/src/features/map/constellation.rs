// SPDX-License-Identifier: GPL-3.0-or-later

//! Mapa de inicio (F-03): un único cielo en canvas con **todas** las bases como astros.
//!
//! Cada servidor es un cúmulo sin líneas (contención, ADR-0004) rotulado con su logo, nombre,
//! código `S-xx`, entorno/candado y latencia. Un clic o Intro sobre un astro hace un tránsito
//! de cámara hacia él y abre su ERD con `Workspace::enter`. El lienzo es `role="application"`
//! con teclado completo y región viva; el árbol de la columna es su espejo accesible y comparte
//! el foco con él (`sky_link`). Sin DOM por astro: se repinta con un único
//! `requestAnimationFrame` pendiente y solo lo que cae en el viewport.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, HtmlImageElement};

use crate::features::logos;
use crate::features::map::plate::short_count;
use crate::features::map::sky::{
    describe_cluster, describe_star, display_error, next_cluster, step, Direction, Look, Sky,
};
use crate::features::map::sky_canvas::{draw_sky, CanvasPen, SkyFrame, SkyScratch};
use crate::features::map::sky_link::{set_sky_focus, sky_focus, SkyFocus};
use crate::features::map::Workspace;
use crate::features::settings::Shell;
use crate::features::starmap::chart::draw_reticle_grid;
use crate::features::starmap::dom::{context, now, reduced_motion, theme_key};
use crate::features::starmap::geometry::{
    ease_out, star_radius, Camera, Rect, MAX_SCALE, MIN_SCALE,
};
use crate::features::starmap::palette::Palette;
use crate::features::tree::model::{
    display_environment_label, environment_label, format_size, DbRef,
};
use crate::i18n::{t, tf};

/// El amanecer del cielo se reproduce una sola vez por sesión.
static DAWN_PLAYED: AtomicBool = AtomicBool::new(false);

/// Duración del amanecer (= `--motion-dawn`).
const DAWN_MS: f64 = 1_100.0;
/// Tránsito de cámara normal y el de entrada en una base.
const CAMERA_MS: f64 = 420.0;
const ENTER_MS: f64 = 460.0;
/// Periodo del pulso de los cúmulos que se están comprobando.
const PULSE_MS: f64 = 1_600.0;

/// Ayuda de teclado del lienzo (clave i18n).
const KEYS_HELP: &str = "map.keys_help";

/// Claves i18n de los rótulos de la leyenda (rampa fija de `plate::magnitude`, 0 = más
/// brillante).
pub const LEGEND: [&str; 6] = [
    "map.legend.mag0",
    "map.legend.mag1",
    "map.legend.mag2",
    "map.legend.mag3",
    "map.legend.mag4",
    "map.legend.mag5",
];

#[derive(Debug, Clone, Copy, Default)]
struct Motion {
    dawn_start: f64,
    camera: Option<(Camera, Camera, f64, f64)>,
}

struct Renderer {
    ctx: CanvasRenderingContext2d,
    palette: Palette,
    theme: String,
}

/// SVG del logo teñido como `data:` URL (los logos de Simple Icons heredan `fill`).
fn logo_url(svg: &str, color: &str) -> String {
    let tinted = svg.replacen("<svg ", &format!("<svg fill=\"{color}\" "), 1);
    format!(
        "data:image/svg+xml;charset=utf-8,{}",
        String::from(js_sys::encode_uri_component(&tinted))
    )
}

/// Posición del astro en % del lienzo: el zoom de capa de `map_screen` sigue hacia él.
fn origin_percent(point: (f64, f64), width: f64, height: f64) -> (f64, f64) {
    (
        (point.0 / width.max(1.0) * 100.0).clamp(0.0, 100.0),
        (point.1 / height.max(1.0) * 100.0).clamp(0.0, 100.0),
    )
}

/// Cámara de llegada al entrar en una base: centrada en el astro y bastante más cerca.
fn enter_camera(current: Camera, point: (f64, f64), width: f64, height: f64) -> Camera {
    let scale = (current.scale * 2.8).clamp(1.2, MAX_SCALE);
    Camera {
        x: width / 2.0 - point.0 * scale,
        y: height / 2.0 - point.1 * scale,
        scale,
    }
}

/// Alto de la regla de coordenadas superior: las placas empiezan justo debajo.
const RULER: f64 = 26.0;

/// Encuadre de todo el cielo: la carta se ancla arriba, justo bajo la regla (sin banda
/// vacía), centrada en horizontal, y deja libre abajo la leyenda y la toolbar.
fn fit_camera(bounds: Rect, width: f64, height: f64, legend: bool) -> Camera {
    let (side, bottom) = (40.0, if legend { 130.0 } else { 60.0 });
    let scale = ((width - 2.0 * side) / bounds.width().max(1.0))
        .min((height - RULER - bottom).max(120.0) / bounds.height().max(1.0))
        .clamp(MIN_SCALE, 1.0);
    Camera {
        x: width / 2.0 - bounds.center().0 * scale,
        y: RULER - bounds.y0 * scale,
        scale,
    }
}

/// Tamaño de una base según el catálogo ya cargado (la suma de sus tablas), si se conoce.
fn database_size(workspace: Workspace, connection: &str, database: &str) -> Option<u64> {
    workspace.catalogs.with_untracked(|catalogs| {
        let snapshot = catalogs.get(connection)?;
        let database = snapshot
            .databases
            .iter()
            .find(|item| item.name == database)?;
        let sizes: Vec<u64> = database
            .schemas
            .iter()
            .flat_map(|schema| schema.tables.iter().filter_map(|table| table.size_bytes))
            .collect();
        (!sizes.is_empty()).then(|| sizes.iter().sum())
    })
}

#[allow(clippy::too_many_lines)]
#[component]
pub fn Constellation() -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let shell = use_context::<Shell>();

    let build = move || {
        workspace.map.with(|map| {
            workspace.targets.with(|targets| {
                let servers = map
                    .as_ref()
                    .map(|map| map.servers.as_slice())
                    .unwrap_or(&[]);
                Sky::build(servers, |server| match targets.get(&server.id) {
                    Some(summary) => Look {
                        color: summary.color.clone(),
                        environment: display_environment_label(
                            summary.environment,
                            summary.environment_label.as_deref(),
                        ),
                        read_only: summary.read_only,
                    },
                    None => Look {
                        color: None,
                        environment: environment_label(server.environment).to_owned(),
                        read_only: server.read_only,
                    },
                })
            })
        })
    };
    let sky = StoredValue::new(Sky::build(&[], |_| Look::default()));
    let sky_version = RwSignal::new(0u64);

    let camera = RwSignal::new(Camera {
        x: 0.0,
        y: 0.0,
        scale: 0.6,
    });
    let size = StoredValue::new((0.0f64, 0.0f64, 1.0f64));
    let user_moved = StoredValue::new(false);
    let motion = StoredValue::new(Motion::default());
    let pending = StoredValue::new(false);
    let tick = RwSignal::new(0u64);
    let entering = StoredValue::new(None::<usize>);
    let return_camera = StoredValue::new(None::<Camera>);

    let active = RwSignal::new(None::<usize>);
    let hover = RwSignal::new(None::<usize>);
    let focus_cluster = RwSignal::new(None::<usize>);
    let tip = RwSignal::new(None::<(f64, f64, String, String, bool)>);
    let live = RwSignal::new(String::new());
    // Plegada de inicio: abierta tapa la última fila de servidores en ventanas pequeñas.
    let legend_open = RwSignal::new(false);

    let stage = NodeRef::<leptos::html::Div>::new();
    let canvas = NodeRef::<leptos::html::Canvas>::new();
    let renderer = StoredValue::new_local(None::<Renderer>);
    let scratch = StoredValue::new_local(SkyScratch::default());
    let logo_cache = StoredValue::new_local(HashMap::<String, HtmlImageElement>::new());

    /* Cielo: se reconstruye cuando cambia el mapa o el resumen de conexiones ---------- */

    Effect::new(move |_| {
        let rebuilt = build();
        // El foco sobrevive a la reconstrucción por nombre (conexión + base).
        let keep = active.get_untracked().and_then(|star| {
            sky.with_value(|sky| {
                let item = sky.stars.get(star)?;
                Some((sky.clusters[item.cluster].id.clone(), item.name.clone()))
            })
        });
        let keep_cluster = focus_cluster.get_untracked().and_then(|cluster| {
            sky.with_value(|sky| sky.clusters.get(cluster).map(|c| c.id.clone()))
        });
        active
            .set(keep.and_then(|(connection, database)| rebuilt.position(&connection, &database)));
        focus_cluster.set(keep_cluster.and_then(|id| rebuilt.cluster_of(&id)));
        hover.set(None);
        sky.set_value(rebuilt);
        sky_version.update(|version| *version += 1);
        if !user_moved.get_value() {
            let (width, height, _) = size.get_value();
            if width > 0.0 {
                camera.set(sky.with_value(|sky| {
                    fit_camera(sky.bounds, width, height, legend_open.get_untracked())
                }));
            }
        }
    });

    /* Cámara y animación ------------------------------------------------------------ */

    let animate_camera = move |target: Camera, duration: f64| {
        if reduced_motion() {
            motion.update_value(|motion| motion.camera = None);
            camera.set(target);
        } else {
            let from = camera.get_untracked();
            motion.update_value(|motion| motion.camera = Some((from, target, now(), duration)));
            tick.update(|tick| *tick += 1);
        }
    };
    let stop_camera = move || motion.update_value(|motion| motion.camera = None);

    let fit_all = move |animated: bool| {
        let (width, height, _) = size.get_value();
        if width <= 0.0 {
            return;
        }
        let target = sky
            .with_value(|sky| fit_camera(sky.bounds, width, height, legend_open.get_untracked()));
        if animated {
            animate_camera(target, CAMERA_MS);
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

    let star_point =
        move |star: usize| sky.with_value(|sky| sky.stars.get(star).map(|s| (s.x, s.y)));

    // Abre la base del astro: el zoom de capa sigue hacia él y el núcleo carga su grafo.
    let finish_enter = move |star: usize| {
        let Some(db) = sky.with_value(|sky| {
            let item = sky.stars.get(star)?;
            Some(DbRef {
                connection: sky.clusters[item.cluster].id.clone(),
                database: item.name.clone(),
            })
        }) else {
            return;
        };
        let (width, height, _) = size.get_value();
        let point = star_point(star)
            .map(|(x, y)| camera.get_untracked().to_screen(x, y))
            .unwrap_or((width / 2.0, height / 2.0));
        workspace.origin.set(origin_percent(point, width, height));
        workspace.enter(db);
    };

    let begin_enter = move |star: usize| {
        let Some(point) = star_point(star) else {
            return;
        };
        let (width, height, _) = size.get_value();
        let current = camera.get_untracked();
        return_camera.set_value(Some(current));
        active.set(Some(star));
        if reduced_motion() || width <= 0.0 {
            finish_enter(star);
            return;
        }
        entering.set_value(Some(star));
        animate_camera(enter_camera(current, point, width, height), ENTER_MS);
    };

    // Al volver al mapa la cámara deshace el tránsito de entrada.
    Effect::new(move |previous: Option<bool>| {
        let open = workspace.open.with(Option::is_some);
        if previous == Some(true) && !open {
            if let Some(back) = return_camera.get_value() {
                return_camera.set_value(None);
                animate_camera(back, CAMERA_MS);
            }
        }
        open
    });

    /* Pintura ------------------------------------------------------------------------ */

    let logo_for = move |engine: &str, color: &str| -> Option<HtmlImageElement> {
        let key = format!("{engine}|{color}");
        if let Some(image) = logo_cache.with_value(|cache| cache.get(&key).cloned()) {
            return Some(image);
        }
        let kind = sky.with_value(|sky| {
            sky.clusters
                .iter()
                .find(|cluster| cluster.engine_key == engine)
                .map(|cluster| cluster.engine)
        })?;
        let svg = logos::engine_logo(kind)?;
        let image = web_sys::window()?
            .document()?
            .create_element("img")
            .ok()?
            .dyn_into::<HtmlImageElement>()
            .ok()?;
        // Cuando carga, otro fotograma lo pinta.
        let loaded = wasm_bindgen::closure::Closure::once_into_js(move || {
            let _ = tick.try_update(|tick| *tick += 1);
        });
        image.set_onload(Some(loaded.unchecked_ref()));
        image.set_src(&logo_url(svg, color));
        logo_cache.update_value(|cache| {
            cache.insert(key, image.clone());
        });
        Some(image)
    };

    // Pinta un fotograma; devuelve `true` si hay una animación en curso.
    let render = move || -> bool {
        let Some(element) = canvas.try_get_untracked().flatten() else {
            return false;
        };
        // Detrás de una base abierta no se ve: solo se termina el tránsito de entrada.
        let covered = workspace.open.with_untracked(Option::is_some);
        let in_transit = motion.with_value(|motion| motion.camera.is_some())
            || entering.with_value(Option::is_some);
        if covered && !in_transit {
            return false;
        }
        let (width, height, ratio) = size.get_value();
        if width <= 0.0 || height <= 0.0 {
            return false;
        }
        let reduced = reduced_motion();
        let time = now();
        let mut animating = false;

        let state = motion.get_value();
        if let Some((from, to, start, duration)) = state.camera {
            let progress = if reduced {
                1.0
            } else {
                (time - start) / duration
            };
            camera.set(from.lerp(to, ease_out(progress)));
            if progress >= 1.0 {
                motion.update_value(|motion| motion.camera = None);
            } else {
                animating = true;
            }
        }
        let dawn = if reduced {
            1.0
        } else {
            ((time - state.dawn_start) / DAWN_MS).clamp(0.0, 1.0)
        };
        animating |= dawn < 1.0;

        let checking: Vec<bool> = sky.with_value(|sky| {
            sky.clusters
                .iter()
                .map(|cluster| {
                    cluster.pending
                        || workspace
                            .refreshing
                            .with_untracked(|set| set.contains(&cluster.id))
                })
                .collect()
        });
        // Único movimiento continuo: el pulso de lo que se está comprobando.
        let live_state = !reduced && checking.iter().any(|value| *value);
        animating |= live_state;
        let pulse = if live_state {
            (time % PULSE_MS) / PULSE_MS
        } else {
            0.0
        };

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
        let focus_now = focus_cluster.get_untracked();
        renderer.with_value(|renderer| {
            let Some(renderer) = renderer else { return };
            let ctx = &renderer.ctx;
            let palette = &renderer.palette;
            let _ = ctx.set_transform(ratio, 0.0, 0.0, ratio, 0.0, 0.0);
            ctx.set_global_alpha(1.0);
            ctx.set_fill_style_str(&palette.bg);
            ctx.fill_rect(0.0, 0.0, width, height);
            draw_reticle_grid(ctx, camera_now, width, height, palette);
            sky.with_value(|sky| {
                scratch.update_value(|scratch| {
                    let frame = SkyFrame {
                        sky,
                        camera: camera_now,
                        width,
                        height,
                        dawn,
                        pulse,
                        active: active_now,
                        hover: hover_now,
                        focus_cluster: focus_now,
                        checking: &checking,
                    };
                    let mut pen = CanvasPen {
                        ctx,
                        logos: &logo_for,
                    };
                    draw_sky(&mut pen, &frame, palette, scratch);
                });
            });
        });

        // Fin del tránsito de entrada: se abre la base.
        if motion.with_value(|motion| motion.camera.is_none()) {
            if let Some(star) = entering.get_value() {
                entering.set_value(None);
                finish_enter(star);
            }
        }
        animating
    };

    // Un único `requestAnimationFrame` pendiente; el bucle se detiene si no hay animación.
    Effect::new(move |_| {
        if let Some(shell) = shell {
            shell.settings.track();
        }
        camera.track();
        active.track();
        hover.track();
        focus_cluster.track();
        sky_version.track();
        tick.track();
        workspace.refreshing.track();
        // Al volver al mapa se pinta lo que cambió mientras estaba tapado.
        workspace.open.track();
        // Los rótulos del lienzo se traducen al pintar: cambiar de idioma repinta.
        let _ = crate::i18n::language();
        if pending.get_value() {
            return;
        }
        pending.set_value(true);
        request_animation_frame(move || {
            pending.set_value(false);
            if render() {
                let _ = tick.try_update(|tick| *tick += 1);
            }
        });
    });

    /* Tamaño del lienzo ---------------------------------------------------------------- */

    let resize = move || {
        let (Some(element), Some(canvas_element)) = (stage.get_untracked(), canvas.get_untracked())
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
            // Amanecer: solo la primera vez que se monta el cielo en la sesión.
            let start = if DAWN_PLAYED.swap(true, Ordering::Relaxed) {
                0.0
            } else {
                now()
            };
            motion.update_value(|motion| motion.dawn_start = start);
        }
        if !user_moved.get_value() && return_camera.get_value().is_none() {
            fit_all(false);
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
            let Some(element) = stage.try_get_untracked().flatten() else {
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

    /* Foco, anuncios y espejo accesible ------------------------------------------------ */

    let reveal = move |point: (f64, f64)| {
        let (width, height, _) = size.get_value();
        if width <= 0.0 {
            return;
        }
        let current = camera.get_untracked();
        let margin = 80.0 / current.scale;
        let view = current.view_rect(width, height).expand(-margin, -margin);
        if !view.contains(point.0, point.1) {
            animate_camera(
                current.centered_on(point.0, point.1, width, height, current.scale.max(0.35)),
                CAMERA_MS,
            );
        }
    };

    let focus_star = move |star: usize, announce: bool| {
        let Some((point, cluster, focus)) = sky.with_value(|sky| {
            let item = sky.stars.get(star)?;
            Some((
                (item.x, item.y),
                item.cluster,
                SkyFocus {
                    connection: sky.clusters[item.cluster].id.clone(),
                    database: Some(item.name.clone()),
                },
            ))
        }) else {
            return;
        };
        active.set(Some(star));
        focus_cluster.set(Some(cluster));
        reveal(point);
        set_sky_focus(Some(focus));
        if announce {
            live.set(sky.with_value(|sky| describe_star(sky, star)));
        }
    };

    let focus_on_cluster = move |cluster: usize| {
        let Some((point, anchor, id)) = sky.with_value(|sky| {
            let item = sky.clusters.get(cluster)?;
            Some(((item.cx, item.cy), sky.anchor(cluster), item.id.clone()))
        }) else {
            return;
        };
        focus_cluster.set(Some(cluster));
        active.set(anchor);
        reveal(point);
        set_sky_focus(Some(SkyFocus {
            connection: id,
            database: anchor
                .and_then(|star| sky.with_value(|sky| sky.stars.get(star).map(|s| s.name.clone()))),
        }));
        live.set(sky.with_value(|sky| describe_cluster(sky, cluster)));
    };

    // Lo que se enfoca en el árbol se enfoca en el cielo (sin robar el foco del teclado).
    Effect::new(move |_| {
        let Some(target) = sky_focus().get() else {
            return;
        };
        sky_version.track();
        let found = sky.with_value(|sky| match &target.database {
            Some(database) => sky
                .position(&target.connection, database)
                .map(|star| (Some(star), sky.stars[star].cluster)),
            None => sky
                .cluster_of(&target.connection)
                .map(|cluster| (sky.anchor(cluster), cluster)),
        });
        let Some((star, cluster)) = found else {
            return;
        };
        if active.get_untracked() == star && focus_cluster.get_untracked() == Some(cluster) {
            return;
        }
        active.set(star);
        focus_cluster.set(Some(cluster));
        let point = sky.with_value(|sky| {
            star.and_then(|star| sky.stars.get(star).map(|s| (s.x, s.y)))
                .or_else(|| sky.clusters.get(cluster).map(|c| (c.cx, c.cy)))
        });
        if let Some(point) = point {
            reveal(point);
        }
    });

    /* Puntero, rueda y teclado ---------------------------------------------------------- */

    let drag = StoredValue::new(None::<(f64, f64, bool)>);
    let local = move |client_x: i32, client_y: i32| -> Option<(f64, f64)> {
        let element = stage.get_untracked()?;
        let rect = element.get_bounding_client_rect();
        Some((
            f64::from(client_x) - rect.left(),
            f64::from(client_y) - rect.top(),
        ))
    };
    let pick = move |sx: f64, sy: f64| -> Option<usize> {
        let current = camera.get_untracked();
        let (wx, wy) = current.to_world(sx, sy);
        let radius = (star_radius(30.0, current.scale) + 6.0) / current.scale;
        sky.with_value(|sky| sky.hit(wx, wy, radius))
    };
    let pick_cluster = move |sx: f64, sy: f64| -> Option<usize> {
        let (wx, wy) = camera.get_untracked().to_world(sx, sy);
        sky.with_value(|sky| sky.hit_cluster(wx, wy))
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
        let star = pick(sx, sy);
        if hover.get_untracked() != star {
            hover.set(star);
        }
        let content = star.and_then(|star| {
            sky.with_value(|sky| {
                let item = sky.stars.get(star)?;
                let cluster = &sky.clusters[item.cluster];
                let size = database_size(workspace, &cluster.id, &item.name)
                    .map_or_else(|| t("map.tip.size_unknown").to_owned(), format_size);
                Some((
                    item.name.clone(),
                    tf(
                        "map.tip.detail",
                        &[
                            ("server", &cluster.name),
                            ("code", &item.code),
                            ("objects", &short_count(item.objects())),
                            ("tables", &short_count(item.tables)),
                            ("views", &short_count(item.views)),
                            ("size", &size),
                        ],
                    ),
                ))
            })
        });
        let flip = sx > size.get_value().0 - 320.0;
        tip.set(content.map(|(title, detail)| (sx, sy, title, detail, flip)));
    };

    let on_keydown = move |event: web_sys::KeyboardEvent| {
        if event.alt_key() || event.ctrl_key() || event.meta_key() {
            return;
        }
        let key = event.key();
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
            let next = match active.get_untracked() {
                Some(from) => sky.with_value(|sky| step(sky, from, direction)),
                None => sky.with_value(|sky| sky.priority.first().copied()),
            };
            match next {
                Some(star) => focus_star(star, true),
                None => live.set(t("map.live.no_more").to_owned()),
            }
            return;
        }
        match key.as_str() {
            "Tab" => {
                let next = sky.with_value(|sky| {
                    next_cluster(sky, focus_cluster.get_untracked(), !event.shift_key())
                });
                match next {
                    Some(cluster) => focus_on_cluster(cluster),
                    // Al pasar del último servidor el foco sale del lienzo con normalidad.
                    None => return,
                }
            }
            "Enter" | " " => match active.get_untracked() {
                Some(star) => begin_enter(star),
                None => {
                    let down = focus_cluster
                        .get_untracked()
                        .and_then(|cluster| {
                            sky.with_value(|sky| sky.clusters.get(cluster).map(|c| !c.online()))
                        })
                        .unwrap_or(false);
                    if down {
                        live.set(t("map.live.retrying").to_owned());
                        workspace.refresh();
                    } else {
                        live.set(t("map.live.no_active").to_owned());
                    }
                }
            },
            "+" | "=" => zoom_center(1.25),
            "-" | "_" => zoom_center(0.8),
            "0" => {
                user_moved.set_value(false);
                fit_all(true);
            }
            "Escape" => {
                if active.get_untracked().is_none() && focus_cluster.get_untracked().is_none() {
                    return;
                }
                active.set(None);
                focus_cluster.set(None);
                live.set(t("map.live.no_focus").to_owned());
            }
            _ => return,
        }
        event.prevent_default();
    };

    /* Servidores caídos: su error y Reintentar, accesibles, sobre el cúmulo --------------- */

    let faults = move || {
        sky_version.track();
        let current = camera.get();
        let (width, height, _) = size.get_value();
        sky.with_value(|sky| {
            sky.clusters
                .iter()
                .filter(|cluster| !cluster.online() && !cluster.pending)
                .filter_map(|cluster| {
                    let (sx, sy) = current.to_screen(cluster.cx, cluster.cy);
                    let radius = cluster.radius * current.scale;
                    let visible =
                        sx > -radius && sy > -radius && sx < width + radius && sy < height + radius;
                    (visible && radius >= 24.0).then(|| {
                        (
                            cluster.id.clone(),
                            cluster.name.clone(),
                            cluster
                                .error
                                .as_deref()
                                .map(display_error)
                                .unwrap_or_else(|| cluster.status_label().to_owned()),
                            sx,
                            sy,
                            radius >= 48.0,
                        )
                    })
                })
                .collect::<Vec<_>>()
        })
    };

    let zoom_label = move || format!("{:.0} %", camera.get().scale * 100.0);
    let label = move || {
        sky_version.track();
        let (servers, bases) = sky.with_value(|sky| (sky.clusters.len(), sky.stars.len()));
        tf(
            "map.sky_label",
            &[
                ("servers", &servers.to_string()),
                ("bases", &bases.to_string()),
                ("keys", t(KEYS_HELP)),
            ],
        )
    };
    let summary = move || {
        sky_version.track();
        let (servers, bases, down) = sky.with_value(|sky| {
            (
                sky.clusters.len(),
                sky.stars.len(),
                sky.clusters
                    .iter()
                    .filter(|cluster| !cluster.online())
                    .count(),
            )
        });
        let mut text = tf(
            "map.summary",
            &[
                ("servers", &servers.to_string()),
                ("bases", &bases.to_string()),
            ],
        );
        if down > 0 {
            text.push_str(&tf("map.summary.down", &[("down", &down.to_string())]));
        }
        text
    };

    view! {
        <div class="sky">
            <div
                class="sky__stage"
                node_ref=stage
                tabindex="0"
                role="application"
                aria-roledescription=move || t("map.roledescription")
                aria-label=label
                aria-describedby="sky-live"
                on:keydown=on_keydown
                on:focus=move |_| {
                    if active.get_untracked().is_none() && focus_cluster.get_untracked().is_none() {
                        live.set(t(KEYS_HELP).to_owned());
                    }
                }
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
                    tip.set(None);
                }
                on:click=move |event| {
                    let dragged = drag.get_value().is_some_and(|(_, _, moved)| moved);
                    drag.set_value(None);
                    if dragged {
                        return;
                    }
                    let Some((sx, sy)) = local(event.client_x(), event.client_y()) else { return };
                    match pick(sx, sy) {
                        Some(star) => {
                            focus_star(star, false);
                            begin_enter(star);
                        }
                        None => match pick_cluster(sx, sy) {
                            Some(cluster) => focus_on_cluster(cluster),
                            None => {
                                active.set(None);
                                focus_cluster.set(None);
                            }
                        },
                    }
                }
            >
                <canvas class="sky__canvas" node_ref=canvas aria-hidden="true"></canvas>
                {move || tip.get().map(|(x, y, title, detail, flip)| view! {
                    <div
                        class="sky-tip"
                        class:sky-tip--flip=flip
                        role="tooltip"
                        style=format!("left:{x:.0}px;top:{y:.0}px")
                    >
                        <span class="sky-tip__title">{title}</span>
                        <span class="sky-tip__detail arka-mono">{detail}</span>
                    </div>
                })}
            </div>

            <div class="sky-faults">
                <For
                    each=faults
                    key=|fault| (fault.0.clone(), (fault.3 as i64), (fault.4 as i64), fault.5)
                    children=move |(_id, name, error, sx, sy, roomy)| {
                        let retry_name = name.clone();
                        let group_name = name.clone();
                        view! {
                        <div
                            class="sky-fault"
                            class:sky-fault--small=!roomy
                            role="group"
                            aria-label=move || tf("map.fault.group", &[("name", &group_name)])
                            style=format!("left:{sx:.0}px;top:{sy:.0}px")
                        >
                            {roomy.then(|| view! { <p class="sky-fault__error">{error.clone()}</p> })}
                            <button
                                type="button"
                                class="button button--ghost sky-fault__retry"
                                aria-label=move || tf("map.fault.retry_aria", &[("name", &name)])
                                title=error
                                on:click=move |_| {
                                    live.set(tf("map.live.retrying_name", &[("name", &retry_name)]));
                                    workspace.refresh();
                                }
                            >
                                {move || t("common.retry")}
                            </button>
                        </div>
                        }
                    }
                />
            </div>

            <div class="sky-toolbar" role="toolbar" aria-label=move || t("map.toolbar")>
                <button
                    type="button"
                    class="button button--ghost sky-tool"
                    aria-label=move || t("map.fit_aria")
                    on:click=move |_| {
                        user_moved.set_value(false);
                        fit_all(true);
                    }
                >
                    <svg class="sky-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
                        <path d="M1.5 5.5v-4h4M10.5 1.5h4v4M14.5 10.5v4h-4M5.5 14.5h-4v-4" />
                    </svg>
                    <span>{move || t("map.fit")}</span>
                </button>
                <button type="button" class="button button--ghost sky-tool sky-tool--icon" aria-label=move || t("map.zoom_out") on:click=move |_| zoom_center(0.8)>
                    <svg class="sky-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M3 8h10" /></svg>
                </button>
                <output class="sky-zoom arka-mono" aria-label=move || t("map.zoom_level")>{zoom_label}</output>
                <button type="button" class="button button--ghost sky-tool sky-tool--icon" aria-label=move || t("map.zoom_in") on:click=move |_| zoom_center(1.25)>
                    <svg class="sky-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M3 8h10M8 3v10" /></svg>
                </button>
                <button
                    type="button"
                    class="button button--ghost sky-tool"
                    aria-expanded=move || legend_open.get().to_string()
                    aria-controls="sky-legend"
                    on:click=move |_| {
                        legend_open.update(|open| *open = !*open);
                        // Deja libre (o recupera) el hueco de la leyenda.
                        if !user_moved.get_value() {
                            fit_all(true);
                        }
                    }
                >
                    <svg class="sky-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
                        <circle cx="4" cy="4.5" r="2.5" />
                        <circle cx="4" cy="11.5" r="1.2" />
                        <path d="M9 4.5h5.5M9 11.5h5.5" />
                    </svg>
                    <span>{move || t("map.legend")}</span>
                </button>
            </div>

            <Show when=move || legend_open.get()>
                <div class="sky-legend" id="sky-legend">
                    <p class="arka-label">{move || t("map.legend.magnitude")}</p>
                    <ul class="sky-legend__mags">
                        {LEGEND.into_iter().enumerate().map(|(level, text)| view! {
                            <li>
                                <span class="sky-legend__star" style=format!("--mag:var(--sky-mag-{level})") aria-hidden="true"></span>
                                <span class="arka-mono">{move || t(text)}</span>
                            </li>
                        }).collect_view()}
                    </ul>
                    <ul class="sky-legend__keys">
                        <li><span class="sky-legend__pip sky-legend__pip--ok" aria-hidden="true"></span>{move || t("map.legend.online")}</li>
                        <li><span class="sky-legend__pip sky-legend__pip--down" aria-hidden="true"></span>{move || t("map.legend.offline")}</li>
                        <li><span class="sky-legend__pip sky-legend__pip--error" aria-hidden="true"></span>{move || t("map.legend.error")}</li>
                    </ul>
                </div>
            </Show>

            <p class="sky-summary arka-mono">
                <span>{summary}</span>
                <span class="sky-summary__keys">{move || t("map.keys_short")}</span>
            </p>
            <p id="sky-live" class="arka-sr-only" role="status" aria-live="polite">{move || live.get()}</p>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_03_1_entering_zooms_toward_the_star() {
        let current = Camera {
            x: 0.0,
            y: 0.0,
            scale: 0.5,
        };
        let target = enter_camera(current, (300.0, 200.0), 1000.0, 800.0);
        assert!(target.scale > current.scale);
        assert_eq!(target.to_screen(300.0, 200.0), (500.0, 400.0));
        assert_eq!(origin_percent((500.0, 200.0), 1000.0, 800.0), (50.0, 25.0));
        assert_eq!(origin_percent((-5.0, 900.0), 1000.0, 800.0), (0.0, 100.0));
    }

    /// La carta empieza justo bajo la regla (sin banda vacía) y deja libres leyenda y toolbar.
    #[test]
    fn f_03_5_fit_starts_under_the_ruler_and_leaves_room_below() {
        for (w, h) in [(400.0, 300.0), (900.0, 200.0)] {
            let bounds = Rect::around(0.0, 0.0, w, h);
            let camera = fit_camera(bounds, 1000.0, 800.0, true);
            let (left, top) = camera.to_screen(-w, -h);
            let (right, bottom) = camera.to_screen(w, h);
            assert!((top - RULER).abs() < 1e-6, "{top}");
            assert!(bottom <= 800.0 - 130.0 + 1e-6);
            assert!(
                (left - (1000.0 - right)).abs() < 1e-6,
                "centrada en horizontal"
            );
        }
    }

    #[test]
    fn f_03_1_legend_follows_the_fixed_magnitude_ramp() {
        use crate::features::map::plate::magnitude;
        assert_eq!(LEGEND.len(), 6);
        assert_eq!(magnitude(200), 0);
        assert_eq!(magnitude(2), 5);
    }

    /// Regresión F-03.1/ADR-0004: el componente del mapa no dibuja trazos propios. Todo el
    /// cielo pasa por `sky_canvas::draw_sky` (cuyo test graba un fotograma y comprueba que no
    /// emite segmentos) y la retícula de fondo de `starmap::chart`.
    #[test]
    fn f_03_1_home_map_does_not_render_edges_or_orbits() {
        let source = include_str!("constellation.rs");
        let forbidden = [
            format!("{}(", "line_to"),
            format!("<{} ", "line"),
            format!("<{} ", "polyline"),
            format!("class=\"{}", "orbit"),
            format!("class=\"{}", "edge"),
        ];
        for markup in forbidden {
            assert!(
                !source.contains(&markup),
                "el mapa de inicio no puede contener {markup}"
            );
        }
        // El pintor del cielo ni siquiera expone `line_to`.
        let canvas = include_str!("sky_canvas.rs");
        assert!(!canvas.contains(&format!("{}(", "line_to")));
    }
}
