// SPDX-License-Identifier: GPL-3.0-or-later

//! Pintura de la placa estelar del ERD en canvas 2D (F-04, #72).
//!
//! No hay un nodo del DOM por tabla: cada fotograma se dibuja solo lo que cae en el viewport
//! (rejilla espacial de `starfield`), los astros se agrupan por estilo en un único `fill` y,
//! con selección, solo se trazan las aristas del vecindario. Los colores y tipografías se leen
//! de las custom properties de `tokens.css`, así que el tema claro y el oscuro funcionan sin
//! ningún color escrito en Rust.

use arka_db_contract::schema::{CardinalityDto, SchemaGraphDto};
use wasm_bindgen::JsValue;
use web_sys::CanvasRenderingContext2d;

use crate::features::schema::relations::Focus;
use crate::features::schema::starfield::{
    dash_pattern, label_width, lod, shows_name, star_radius, trim_segment, Camera, FocusMap,
    LabelGrid, Lod, Rect, StarIndex,
};
use crate::features::starmap::chart::draw_reticle_grid;
use crate::features::starmap::geometry::{place_on_segment, Segment};
pub use crate::features::starmap::palette::Palette;

const TAU: f64 = std::f64::consts::TAU;
/// Tope de nombres por fotograma: el resto se lee en la columna o al acercarse.
const MAX_LABELS: usize = 320;
const CARD_HEADER: f64 = 34.0;
const CARD_ROW: f64 = 20.0;
const CARD_COLUMNS: usize = 7;
const REST_ALPHA: f64 = 0.35;

/// Color de un astro según su foco en el ERD.
fn focus_color(palette: &Palette, focus: Focus) -> &str {
    match focus {
        Focus::Neutral => &palette.fg1,
        Focus::Selected => &palette.brand,
        Focus::Related => &palette.related,
        Focus::Unrelated => &palette.rest,
    }
}

/// Todo lo que necesita un fotograma.
pub struct Frame<'a> {
    pub graph: &'a SchemaGraphDto,
    pub index: &'a StarIndex,
    pub focus: &'a FocusMap,
    /// Foco anterior y progreso 0..1 del fundido entre ambos (`stateCrossfade`).
    pub previous: &'a FocusMap,
    pub fade: f64,
    /// Amanecer de la placa 0..1: los astros aparecen por magnitud, brillantes primero.
    pub dawn: f64,
    pub mask: &'a [bool],
    pub camera: Camera,
    pub width: f64,
    pub height: f64,
    pub ratio: f64,
    pub active: Option<usize>,
    pub hover: Option<usize>,
    pub hover_edge: Option<usize>,
}

/// Zona de una etiqueta de cardinalidad en pantalla (para el tooltip con columnas).
#[derive(Debug, Clone, Copy)]
pub struct EdgeHit {
    pub rect: Rect,
    pub edge: usize,
}

/// Búferes reutilizados entre fotogramas para no reservar memoria en cada uno.
#[derive(Default)]
pub struct Scratch {
    visible: Vec<usize>,
    buckets: Vec<Vec<usize>>,
    /// Tramos del vecindario que piden etiqueta de cardinalidad: se colocan después de los
    /// nombres del foco, en la misma rejilla de rótulos, para no pisarse nunca.
    edge_slots: Vec<EdgeSlot>,
    /// Tramos dibujados del vecindario (con su arista): obstáculos para chips y nombres.
    edge_segments: Vec<Segment>,
    pub edge_hits: Vec<EdgeHit>,
}

/// Tramo visible de una arista del vecindario y punto preferido para su cardinalidad.
#[derive(Debug, Clone, Copy)]
struct EdgeSlot {
    edge: usize,
    start: (f64, f64),
    end: (f64, f64),
    t: f64,
}

/// Qué nombres pinta cada pasada: primero el foco (seleccionada y relacionadas), luego el
/// resto en los huecos que queden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NamePass {
    Focus,
    Rest,
}

fn dawn_alpha(dawn: f64, magnitude: u8) -> f64 {
    if dawn >= 1.0 {
        return 1.0;
    }
    // Magnitud 0 empieza enseguida; la 5, a mitad del amanecer.
    let start = f64::from(magnitude) * 0.1;
    ((dawn - start) / 0.4).clamp(0.0, 1.0)
}

fn focus_alpha(focus: Focus) -> f64 {
    if focus == Focus::Unrelated {
        REST_ALPHA
    } else {
        1.0
    }
}

fn dashes(pattern: &[f64]) -> JsValue {
    let array = js_sys::Array::new();
    for value in pattern {
        array.push(&JsValue::from_f64(*value));
    }
    array.into()
}

fn rounded(ctx: &CanvasRenderingContext2d, rect: Rect, radius: f64) {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    ctx.move_to(rect.x0 + r, rect.y0);
    let _ = ctx.arc_to(rect.x1, rect.y0, rect.x1, rect.y1, r);
    let _ = ctx.arc_to(rect.x1, rect.y1, rect.x0, rect.y1, r);
    let _ = ctx.arc_to(rect.x0, rect.y1, rect.x0, rect.y0, r);
    let _ = ctx.arc_to(rect.x0, rect.y0, rect.x1, rect.y0, r);
    ctx.close_path();
}

/// Pinta un fotograma completo.
pub fn draw(
    ctx: &CanvasRenderingContext2d,
    frame: &Frame,
    palette: &Palette,
    scratch: &mut Scratch,
) {
    let Frame {
        camera,
        width,
        height,
        ratio,
        ..
    } = *frame;
    let _ = ctx.set_transform(ratio, 0.0, 0.0, ratio, 0.0, 0.0);
    ctx.set_global_alpha(1.0);
    ctx.set_fill_style_str(&palette.bg);
    ctx.fill_rect(0.0, 0.0, width, height);

    draw_reticle_grid(ctx, frame.camera, frame.width, frame.height, palette);

    let level = lod(camera.scale);
    let view = camera.view_rect(width, height);
    let reach = if level == Lod::Cards {
        frame.index.max_half
    } else {
        let margin = 24.0 / camera.scale;
        (margin, margin)
    };
    let mut visible = std::mem::take(&mut scratch.visible);
    frame
        .index
        .query(view.expand(reach.0, reach.1), &mut visible);
    visible.retain(|table| frame.mask.get(*table).copied().unwrap_or(false));

    scratch.edge_hits.clear();
    scratch.edge_slots.clear();
    scratch.edge_segments.clear();
    draw_edges(ctx, frame, palette, level, view, scratch);
    // Una sola rejilla para todos los rótulos del fotograma: nombres del foco, cardinalidades
    // y el resto de nombres compiten por el mismo espacio y nunca se solapan ni se recortan.
    // Las aristas del vecindario son obstáculos: ni chips ni nombres se sientan sobre ellas.
    let mut grid = LabelGrid::new(width, height);
    for (start, end, edge) in &scratch.edge_segments {
        grid.add_segment(*start, *end, *edge);
    }

    if level == Lod::Cards {
        draw_cards(ctx, frame, palette, &visible);
        place_edge_labels(&mut grid, scratch);
    } else {
        if frame.fade < 1.0 {
            draw_stars(
                ctx,
                frame,
                palette,
                &visible,
                frame.previous,
                1.0 - frame.fade,
                scratch,
            );
        }
        draw_stars(
            ctx,
            frame,
            palette,
            &visible,
            frame.focus,
            frame.fade,
            scratch,
        );
        reserve_focus_stars(&mut grid, frame, palette);
        draw_names(ctx, frame, palette, level, view, &mut grid, NamePass::Focus);
        reserve_reticle(&mut grid, frame, palette);
        place_edge_labels(&mut grid, scratch);
        draw_names(ctx, frame, palette, level, view, &mut grid, NamePass::Rest);
    }
    draw_labels_on_edges(ctx, frame, palette, scratch);
    draw_markers(ctx, frame, palette, level);
    scratch.visible = visible;
    ctx.set_global_alpha(1.0);
}

/// Los astros del foco son obstáculos: ningún rótulo se pinta encima de ellos.
fn reserve_focus_stars(grid: &mut LabelGrid, frame: &Frame, palette: &Palette) {
    let focus = frame.focus;
    for table in focus
        .selected
        .into_iter()
        .chain(focus.related.iter().copied())
    {
        if !frame.mask.get(table).copied().unwrap_or(false) {
            continue;
        }
        let star = frame.index.stars[table];
        let (sx, sy) = frame.camera.to_screen(star.x, star.y);
        let radius = screen_radius(frame, palette, table) + 2.0;
        grid.reserve(Rect::around(sx, sy, radius, radius));
    }
}

/// La retícula de la seleccionada (tras colocar su nombre) también es un obstáculo.
fn reserve_reticle(grid: &mut LabelGrid, frame: &Frame, palette: &Palette) {
    let Some(table) = frame
        .focus
        .selected
        .filter(|table| frame.mask.get(*table).copied().unwrap_or(false))
    else {
        return;
    };
    let star = frame.index.stars[table];
    let (sx, sy) = frame.camera.to_screen(star.x, star.y);
    let ring = screen_radius(frame, palette, table) + 8.0 + 14.0;
    grid.reserve(Rect::around(sx, sy, ring, ring));
}

/// Cardinalidades en la rejilla común: cada una se desliza por su línea hasta un hueco libre
/// dentro del lienzo; si no hay ninguno se omite (sigue en la columna y en el resumen).
fn place_edge_labels(grid: &mut LabelGrid, scratch: &mut Scratch) {
    for slot in &scratch.edge_slots {
        if let Some(rect) = place_on_segment(
            grid,
            slot.start,
            slot.end,
            slot.t,
            17.0,
            9.0,
            Some(slot.edge),
        ) {
            scratch.edge_hits.push(EdgeHit {
                rect,
                edge: slot.edge,
            });
        }
    }
}

fn screen_radius(frame: &Frame, palette: &Palette, table: usize) -> f64 {
    let star = frame.index.stars[table];
    star_radius(
        palette.magnitudes[usize::from(star.magnitude.min(5))],
        frame.camera.scale,
    )
}

/// Sin selección: todas las aristas visibles, en un solo trazo tenue. Con selección: solo el
/// vecindario, como líneas de constelación punteadas en ámbar.
fn draw_edges(
    ctx: &CanvasRenderingContext2d,
    frame: &Frame,
    palette: &Palette,
    level: Lod,
    view: Rect,
    scratch: &mut Scratch,
) {
    let graph = frame.graph;
    let camera = frame.camera;
    let stars = &frame.index.stars;
    let shown = |table: usize| frame.mask.get(table).copied().unwrap_or(false);

    if frame.focus.selected.is_none() {
        // El trazo neutro se apaga a zoom muy bajo para no convertir la placa en una maraña.
        let alpha = if level == Lod::Stars { 0.22 } else { 0.4 } * frame.dawn * frame.fade;
        if alpha <= 0.01 {
            return;
        }
        ctx.set_global_alpha(alpha);
        ctx.set_stroke_style_str(&palette.line_strong);
        ctx.set_line_width(1.0);
        for many in [false, true] {
            let _ = ctx.set_line_dash(&dashes(if many { &[2.0, 4.0] } else { &[] }));
            ctx.begin_path();
            for edge in &graph.edges {
                if (edge.cardinality == CardinalityDto::ManyToMany) != many
                    || !shown(edge.from)
                    || !shown(edge.to)
                {
                    continue;
                }
                let (Some(a), Some(b)) = (stars.get(edge.from), stars.get(edge.to)) else {
                    continue;
                };
                let bounds = Rect {
                    x0: a.x.min(b.x),
                    y0: a.y.min(b.y),
                    x1: a.x.max(b.x),
                    y1: a.y.max(b.y),
                };
                if !bounds.intersects(view) {
                    continue;
                }
                let (ax, ay) = camera.to_screen(a.x, a.y);
                let (bx, by) = camera.to_screen(b.x, b.y);
                ctx.move_to(ax, ay);
                ctx.line_to(bx, by);
            }
            ctx.stroke();
        }
        let _ = ctx.set_line_dash(&dashes(&[]));
        ctx.set_global_alpha(1.0);
        return;
    }

    ctx.set_global_alpha(frame.fade * frame.dawn);
    ctx.set_line_width(1.5);
    let mut placed_pairs: Vec<(usize, usize)> = Vec::new();
    for edge_index in &frame.focus.edges {
        let Some(edge) = graph.edges.get(*edge_index) else {
            continue;
        };
        if !shown(edge.from) || !shown(edge.to) {
            continue;
        }
        let (a, b) = (stars[edge.from], stars[edge.to]);
        let start = camera.to_screen(a.x, a.y);
        let end = camera.to_screen(b.x, b.y);
        let (ra, rb) = if level == Lod::Cards {
            (0.0, 0.0)
        } else {
            (
                screen_radius(frame, palette, edge.from) + 9.0,
                screen_radius(frame, palette, edge.to) + 5.0,
            )
        };
        let Some((start, end)) = trim_segment(start, end, ra, rb) else {
            continue;
        };
        let hovered = frame.hover_edge == Some(*edge_index);
        ctx.set_stroke_style_str(if hovered {
            &palette.accent
        } else {
            &palette.related
        });
        let _ = ctx.set_line_dash(&dashes(&dash_pattern(edge.cardinality)));
        ctx.begin_path();
        ctx.move_to(start.0, start.1);
        ctx.line_to(end.0, end.1);
        ctx.stroke();
        scratch.edge_segments.push((start, end, *edge_index));

        // Rótulo de cardinalidad: en el centro del tramo, desplazado si hay varias claves
        // entre el mismo par; se omite si el tramo es tan corto que taparía los astros. Se
        // coloca más tarde, en la rejilla común de rótulos (`place_edge_labels`).
        let length = (end.0 - start.0).hypot(end.1 - start.1);
        if length < 64.0 {
            continue;
        }
        let pair = (edge.from.min(edge.to), edge.from.max(edge.to));
        let repeat = placed_pairs.iter().filter(|other| **other == pair).count();
        placed_pairs.push(pair);
        let t = 0.5 + if repeat % 2 == 1 { -0.16 } else { 0.16 } * repeat.div_ceil(2) as f64;
        scratch.edge_slots.push(EdgeSlot {
            edge: *edge_index,
            start,
            end,
            t,
        });
    }
    let _ = ctx.set_line_dash(&dashes(&[]));
    ctx.set_global_alpha(1.0);
}

/// Cardinalidad legible sobre cada línea del vecindario (`1:1`, `1:N`, `N:M`).
fn draw_labels_on_edges(
    ctx: &CanvasRenderingContext2d,
    frame: &Frame,
    palette: &Palette,
    scratch: &Scratch,
) {
    if scratch.edge_hits.is_empty() {
        return;
    }
    ctx.set_global_alpha(frame.fade * frame.dawn);
    ctx.set_font(&format!("600 10px {}", palette.font_mono));
    ctx.set_text_align("center");
    ctx.set_text_baseline("middle");
    for hit in &scratch.edge_hits {
        let Some(edge) = frame.graph.edges.get(hit.edge) else {
            continue;
        };
        let hovered = frame.hover_edge == Some(hit.edge);
        ctx.begin_path();
        rounded(ctx, hit.rect, 4.0);
        ctx.set_fill_style_str(&palette.plate);
        ctx.fill();
        ctx.set_line_width(1.0);
        ctx.set_stroke_style_str(if hovered {
            &palette.accent
        } else {
            &palette.related
        });
        ctx.stroke();
        ctx.set_fill_style_str(&palette.fg1);
        let (cx, cy) = hit.rect.center();
        let _ = ctx.fill_text(edge.cardinality.label(), cx, cy + 0.5);
    }
    ctx.set_text_align("left");
    ctx.set_text_baseline("alphabetic");
    ctx.set_global_alpha(1.0);
}

/// Astros agrupados por (foco, vista, magnitud): un `fill` por grupo.
fn draw_stars(
    ctx: &CanvasRenderingContext2d,
    frame: &Frame,
    palette: &Palette,
    visible: &[usize],
    focus: &FocusMap,
    weight: f64,
    scratch: &mut Scratch,
) {
    if weight <= 0.01 {
        return;
    }
    const FOCI: [Focus; 4] = [
        Focus::Unrelated,
        Focus::Neutral,
        Focus::Related,
        Focus::Selected,
    ];
    let bucket_of = |focus: Focus, view: bool, magnitude: u8| -> usize {
        let focus = FOCI.iter().position(|f| *f == focus).unwrap_or(0);
        (focus * 2 + usize::from(view)) * 6 + usize::from(magnitude.min(5))
    };
    scratch.buckets.resize_with(48, Vec::new);
    scratch.buckets.iter_mut().for_each(Vec::clear);
    for table in visible {
        let star = frame.index.stars[*table];
        scratch.buckets[bucket_of(focus.of(*table), star.view, star.magnitude)].push(*table);
    }

    let camera = frame.camera;
    for (bucket, members) in scratch.buckets.iter().enumerate() {
        if members.is_empty() {
            continue;
        }
        let magnitude = (bucket % 6) as u8;
        let view = (bucket / 6) % 2 == 1;
        let star_focus = FOCI[bucket / 12];
        let alpha = weight * focus_alpha(star_focus) * dawn_alpha(frame.dawn, magnitude);
        if alpha <= 0.01 {
            continue;
        }
        let radius = star_radius(palette.magnitudes[usize::from(magnitude)], camera.scale);
        let color = focus_color(palette, star_focus);

        // Halo tenue en las magnitudes brillantes (y siempre en el foco).
        if magnitude <= 1 || matches!(star_focus, Focus::Selected | Focus::Related) {
            ctx.set_global_alpha(alpha * 0.16);
            ctx.set_fill_style_str(color);
            ctx.begin_path();
            for table in members {
                let star = frame.index.stars[*table];
                let (sx, sy) = camera.to_screen(star.x, star.y);
                ctx.move_to(sx + radius * 2.1, sy);
                let _ = ctx.arc(sx, sy, radius * 2.1, 0.0, TAU);
            }
            ctx.fill();
        }

        ctx.set_global_alpha(alpha);
        ctx.begin_path();
        for table in members {
            let star = frame.index.stars[*table];
            let (sx, sy) = camera.to_screen(star.x, star.y);
            ctx.move_to(sx + radius, sy);
            let _ = ctx.arc(sx, sy, radius, 0.0, TAU);
        }
        if view {
            // Las vistas son astros huecos: forma distinta, no solo color.
            ctx.set_stroke_style_str(color);
            ctx.set_line_width(1.4);
            ctx.stroke();
        } else {
            ctx.set_fill_style_str(color);
            ctx.fill();
        }
    }
    ctx.set_global_alpha(1.0);
}

/// Nombres en la sans de UI (peso 600) en dos pasadas: el foco (seleccionada y relacionadas)
/// y después el resto por magnitud. Cada nombre prueba derecha, izquierda, arriba y abajo de
/// su astro dentro del lienzo antes de ocultarse; los del foco nunca se ocultan.
fn draw_names(
    ctx: &CanvasRenderingContext2d,
    frame: &Frame,
    palette: &Palette,
    level: Lod,
    view: Rect,
    grid: &mut LabelGrid,
    pass: NamePass,
) {
    let camera = frame.camera;
    let focus = frame.focus;
    let mut drawn = 0usize;
    let in_focus = |table: usize| matches!(focus.of(table), Focus::Selected | Focus::Related);
    let order: Box<dyn Iterator<Item = usize>> = match pass {
        NamePass::Focus => Box::new(
            focus
                .selected
                .into_iter()
                .chain(focus.related.iter().copied()),
        ),
        NamePass::Rest => Box::new(
            frame
                .index
                .priority
                .iter()
                .copied()
                .filter(move |table| !in_focus(*table)),
        ),
    };
    ctx.set_text_baseline("middle");
    ctx.set_text_align("left");
    for table in order {
        if drawn >= MAX_LABELS {
            break;
        }
        if !frame.mask.get(table).copied().unwrap_or(false) {
            continue;
        }
        let star = frame.index.stars[table];
        if !view.contains(star.x, star.y) {
            continue;
        }
        let state = focus.of(table);
        if !shows_name(level, star.magnitude, state) {
            continue;
        }
        let name = &frame.graph.nodes[table].table.name;
        let size = match state {
            Focus::Selected => 15.0,
            Focus::Related => 13.0,
            _ if star.magnitude <= 1 => 13.0,
            _ => 12.0,
        };
        let radius = screen_radius(frame, palette, table);
        let anchor = camera.to_screen(star.x, star.y);
        let gap = if state == Focus::Selected {
            radius + 18.0
        } else {
            radius + 5.0
        };
        let (w, h) = (label_width(name, size), size * 1.2);
        // Con vecindario dibujado ningún nombre se atraviesa con una línea: el de la
        // seleccionada busca hueco limpio más lejos (y solo como último recurso se fuerza);
        // relacionadas y resto solo se pintan si hay hueco limpio. Lo omitido se lee en hover,
        // foco, inspector y columna.
        let placed = if state == Focus::Selected {
            grid.place_clear(anchor, gap, w, h, true)
                .or_else(|| grid.place_label(anchor, gap, w, h, true))
        } else if grid.has_segments() {
            grid.place_clear(anchor, gap, w, h, state == Focus::Related)
        } else {
            grid.place_label(anchor, gap, w, h, pass == NamePass::Focus)
        };
        let Some(rect) = placed else {
            continue;
        };
        let (x, y) = (rect.x0, rect.center().1);
        let alpha = match state {
            Focus::Unrelated => 0.55,
            _ => 1.0,
        } * dawn_alpha(frame.dawn, star.magnitude);
        ctx.set_global_alpha(alpha);
        ctx.set_fill_style_str(match state {
            Focus::Selected => &palette.fg1,
            Focus::Related => &palette.related_ink,
            Focus::Unrelated => &palette.rest,
            Focus::Neutral if star.magnitude <= 1 => &palette.fg1,
            Focus::Neutral => &palette.fg2,
        });
        ctx.set_font(&format!("600 {size}px {}", palette.font_ui));
        // Halo del color del fondo: el nombre se lee aunque lo cruce una línea.
        ctx.set_stroke_style_str(&palette.bg);
        ctx.set_line_width(3.0);
        ctx.set_line_join("round");
        let _ = ctx.stroke_text(name, x, y);
        let _ = ctx.fill_text(name, x, y);
        drawn += 1;
    }
    ctx.set_global_alpha(1.0);
    ctx.set_text_baseline("alphabetic");
}

/// Fichas de tabla (LOD alto): cabecera con el nombre y hasta siete columnas.
fn draw_cards(ctx: &CanvasRenderingContext2d, frame: &Frame, palette: &Palette, visible: &[usize]) {
    let camera = frame.camera;
    let ratio = frame.ratio;
    // Las fichas se dibujan en coordenadas de mundo: el texto escala con la cámara.
    let _ = ctx.set_transform(
        camera.scale * ratio,
        0.0,
        0.0,
        camera.scale * ratio,
        camera.x * ratio,
        camera.y * ratio,
    );
    for table in visible {
        let node = &frame.graph.nodes[*table];
        let star = frame.index.stars[*table];
        let state = frame.focus.of(*table);
        let card = star.card();
        ctx.set_global_alpha(focus_alpha(state) * frame.dawn.max(0.2));

        ctx.begin_path();
        rounded(ctx, card, 6.0);
        ctx.set_fill_style_str(&palette.plate);
        ctx.fill();
        let (stroke, width) = match state {
            Focus::Selected => (&palette.brand, 2.5),
            Focus::Related => (&palette.related, 1.5),
            Focus::Unrelated => (&palette.rest, 1.0),
            Focus::Neutral => (&palette.line_strong, 1.0),
        };
        ctx.set_stroke_style_str(stroke);
        ctx.set_line_width(width);
        ctx.stroke();

        // Astro de la ficha: misma magnitud que en la placa.
        let dot = palette.magnitudes[usize::from(star.magnitude.min(5))] / 2.0;
        ctx.begin_path();
        let _ = ctx.arc(
            card.x0 + 16.0,
            card.y0 + CARD_HEADER / 2.0,
            dot.max(2.0),
            0.0,
            TAU,
        );
        ctx.set_fill_style_str(focus_color(palette, state));
        if star.view {
            ctx.set_stroke_style_str(focus_color(palette, state));
            ctx.set_line_width(1.4);
            ctx.stroke();
        } else {
            ctx.fill();
        }

        ctx.set_fill_style_str(if state == Focus::Unrelated {
            &palette.rest
        } else {
            &palette.fg1
        });
        ctx.set_font(&format!("600 15px {}", palette.font_ui));
        ctx.set_text_baseline("middle");
        let _ = ctx.fill_text_with_max_width(
            &node.table.name,
            card.x0 + 30.0,
            card.y0 + CARD_HEADER / 2.0,
            card.width() - 40.0,
        );
        ctx.set_stroke_style_str(&palette.line);
        ctx.set_line_width(1.0);
        ctx.begin_path();
        ctx.move_to(card.x0, card.y0 + CARD_HEADER);
        ctx.line_to(card.x1, card.y0 + CARD_HEADER);
        ctx.stroke();

        let foreign: Vec<&str> = node
            .table
            .foreign_keys
            .iter()
            .flat_map(|key| key.columns.iter().map(String::as_str))
            .collect();
        let mut columns: Vec<_> = node.table.columns.iter().collect();
        columns.sort_by_key(|column| {
            (
                !column.is_primary_key,
                !foreign.contains(&column.name.as_str()),
                column.ordinal,
            )
        });
        let room = ((card.height() - CARD_HEADER - 6.0) / CARD_ROW)
            .floor()
            .max(0.0) as usize;
        let shown = room.min(CARD_COLUMNS);
        ctx.set_font(&format!("400 11px {}", palette.font_mono));
        for (row, column) in columns.iter().take(shown).enumerate() {
            let y = card.y0 + CARD_HEADER + 10.0 + row as f64 * CARD_ROW;
            let last_row = row + 1 == shown && columns.len() > shown;
            if last_row {
                ctx.set_fill_style_str(&palette.fg3);
                ctx.set_text_align("left");
                let _ = ctx.fill_text(
                    &crate::i18n::tf(
                        "erd.card.more_columns",
                        &[("count", &(columns.len() - shown + 1).to_string())],
                    ),
                    card.x0 + 12.0,
                    y,
                );
                break;
            }
            let badge = if column.is_primary_key {
                "PK"
            } else if foreign.contains(&column.name.as_str()) {
                "FK"
            } else {
                ""
            };
            ctx.set_text_align("left");
            ctx.set_fill_style_str(&palette.fg2);
            let _ =
                ctx.fill_text_with_max_width(&column.name, card.x0 + 12.0, y, card.width() * 0.5);
            ctx.set_text_align("right");
            ctx.set_fill_style_str(&palette.fg3);
            let _ = ctx.fill_text_with_max_width(
                &column.data_type,
                card.x1 - 34.0,
                y,
                card.width() * 0.32,
            );
            if !badge.is_empty() {
                ctx.set_fill_style_str(&palette.related_ink);
                let _ = ctx.fill_text(badge, card.x1 - 10.0, y);
            }
        }
        ctx.set_text_align("left");
        ctx.set_text_baseline("alphabetic");
    }
    ctx.set_global_alpha(1.0);
    let _ = ctx.set_transform(ratio, 0.0, 0.0, ratio, 0.0, 0.0);
}

/// Retícula naranja (anillo y cruz) sobre la seleccionada, cursor de teclado y hover.
fn draw_markers(ctx: &CanvasRenderingContext2d, frame: &Frame, palette: &Palette, level: Lod) {
    let camera = frame.camera;
    let shown = |table: usize| frame.mask.get(table).copied().unwrap_or(false);
    let extent = |table: usize| -> (f64, f64, f64, f64) {
        let star = frame.index.stars[table];
        let (sx, sy) = camera.to_screen(star.x, star.y);
        if level == Lod::Cards {
            let half_w = star.w / 2.0 * camera.scale;
            let half_h = star.h / 2.0 * camera.scale;
            (sx, sy, half_w, half_h)
        } else {
            let radius = screen_radius(frame, palette, table);
            (sx, sy, radius, radius)
        }
    };

    if let Some(table) = frame.hover.filter(|table| shown(*table)) {
        if Some(table) != frame.focus.selected {
            let (sx, sy, hw, hh) = extent(table);
            ctx.set_stroke_style_str(&palette.fg2);
            ctx.set_line_width(1.0);
            ctx.begin_path();
            if level == Lod::Cards {
                rounded(ctx, Rect::around(sx, sy, hw + 4.0, hh + 4.0), 8.0);
            } else {
                let _ = ctx.arc(sx, sy, hw + 5.0, 0.0, TAU);
            }
            ctx.stroke();
        }
    }

    if let Some(table) = frame.focus.selected.filter(|table| shown(*table)) {
        let (sx, sy, hw, hh) = extent(table);
        // El anillo se cierra sobre el astro con el fundido de selección.
        let settle = (1.0 - frame.fade) * 14.0;
        ctx.set_global_alpha(frame.fade.max(0.15));
        ctx.set_stroke_style_str(&palette.accent);
        ctx.set_line_width(1.6);
        ctx.begin_path();
        if level == Lod::Cards {
            // Escuadras de mira en las esquinas de la ficha.
            let rect = Rect::around(sx, sy, hw + 8.0 + settle, hh + 8.0 + settle);
            let arm = 14.0;
            for (x, y, dx, dy) in [
                (rect.x0, rect.y0, 1.0, 1.0),
                (rect.x1, rect.y0, -1.0, 1.0),
                (rect.x0, rect.y1, 1.0, -1.0),
                (rect.x1, rect.y1, -1.0, -1.0),
            ] {
                ctx.move_to(x + dx * arm, y);
                ctx.line_to(x, y);
                ctx.line_to(x, y + dy * arm);
            }
            let (cx, cy) = rect.center();
            for (x0, y0, x1, y1) in [
                (cx, rect.y0 - 10.0, cx, rect.y0 + 2.0),
                (cx, rect.y1 - 2.0, cx, rect.y1 + 10.0),
                (rect.x0 - 10.0, cy, rect.x0 + 2.0, cy),
                (rect.x1 - 2.0, cy, rect.x1 + 10.0, cy),
            ] {
                ctx.move_to(x0, y0);
                ctx.line_to(x1, y1);
            }
        } else {
            let ring = hw + 8.0 + settle;
            ctx.move_to(sx + ring, sy);
            let _ = ctx.arc(sx, sy, ring, 0.0, TAU);
            for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                ctx.move_to(sx + dx * (ring - 3.0), sy + dy * (ring - 3.0));
                ctx.line_to(sx + dx * (ring + 9.0), sy + dy * (ring + 9.0));
            }
            // Anillo exterior fino: la mira se lee también en gris (no solo por color).
            ctx.move_to(sx + ring + 14.0, sy);
            let _ = ctx.arc(sx, sy, ring + 14.0, 0.0, TAU);
        }
        ctx.stroke();
        ctx.set_global_alpha(1.0);
    }

    if let Some(table) = frame
        .active
        .filter(|table| shown(*table) && Some(*table) != frame.focus.selected)
    {
        let (sx, sy, hw, hh) = extent(table);
        ctx.set_stroke_style_str(&palette.accent);
        ctx.set_line_width(1.5);
        let _ = ctx.set_line_dash(&dashes(&[3.0, 3.0]));
        ctx.begin_path();
        if level == Lod::Cards {
            rounded(ctx, Rect::around(sx, sy, hw + 6.0, hh + 6.0), 8.0);
        } else {
            let _ = ctx.arc(sx, sy, hw + 7.0, 0.0, TAU);
        }
        ctx.stroke();
        let _ = ctx.set_line_dash(&dashes(&[]));
    }
}
