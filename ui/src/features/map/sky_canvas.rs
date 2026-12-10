// SPDX-License-Identifier: GPL-3.0-or-later

//! Pintura del cielo del mapa de inicio en canvas 2D (F-03).
//!
//! Sin DOM por astro: cada fotograma se dibuja solo lo que cae en el viewport (rejilla
//! espacial de `Sky`), los astros se agrupan por estilo en un único `fill` y los rótulos
//! se colocan sin solaparse. Colores y fuentes salen de `tokens.css` (`Palette`).
//!
//! Todo el dibujo de astros y cúmulos pasa por [`Pen`]: así un test puede grabar un
//! fotograma entero y comprobar que **no se emite ningún segmento** (regla «mapa sin
//! aristas», ADR-0004). Los círculos se abren con `move_to` al borde del propio círculo para
//! que el subtrazado no una astros.

use crate::features::map::sky::{cluster_meta_parts, field_points, Sky, LABEL_H};
use crate::features::starmap::geometry::{label_width, star_radius, Camera, LabelGrid, Rect};
use crate::features::starmap::palette::Palette;

const TAU: f64 = std::f64::consts::TAU;
/// Tope de nombres de base por fotograma.
const MAX_LABELS: usize = 260;
/// A partir de este zoom se nombran todas las bases que quepan.
const NAMES_FROM: f64 = 0.55;
/// Por debajo de este zoom el rótulo del cúmulo se reduce a su código.
const CODES_BELOW: f64 = 0.22;

/// Superficie de dibujo mínima. `CanvasRenderingContext2d` la implementa; los tests usan una
/// grabadora. No tiene `line_to`: el cielo no puede trazar segmentos (solo círculos,
/// rectángulos, texto y logos).
pub trait Pen {
    fn fill_color(&mut self, color: &str);
    fn stroke_color(&mut self, color: &str);
    fn alpha(&mut self, alpha: f64);
    fn line_width(&mut self, width: f64);
    fn dash(&mut self, pattern: &[f64]);
    fn font(&mut self, font: &str);
    fn align(&mut self, align: &str);
    fn baseline(&mut self, baseline: &str);
    fn begin(&mut self);
    fn move_to(&mut self, x: f64, y: f64);
    fn circle(&mut self, x: f64, y: f64, radius: f64);
    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64);
    fn fill(&mut self);
    fn stroke(&mut self);
    fn text(&mut self, text: &str, x: f64, y: f64);
    fn outline_text(&mut self, text: &str, x: f64, y: f64);
    /// Logo del motor (imagen cacheada por el lienzo); `false` si aún no ha cargado.
    fn logo(&mut self, engine: &str, color: &str, x: f64, y: f64, size: f64) -> bool;
    /// Ancho real de `text` con `font`; `None` si la superficie no sabe medir (tests).
    fn measure(&mut self, _text: &str, _font: &str) -> Option<f64> {
        None
    }
}

/// Estado de un fotograma del cielo.
pub struct SkyFrame<'a> {
    pub sky: &'a Sky,
    pub camera: Camera,
    pub width: f64,
    pub height: f64,
    /// Amanecer 0..1: los astros se encienden por magnitud, brillantes primero.
    pub dawn: f64,
    /// Fase 0..1 del pulso de los cúmulos que se están comprobando.
    pub pulse: f64,
    pub active: Option<usize>,
    pub hover: Option<usize>,
    pub focus_cluster: Option<usize>,
    /// Cúmulos con introspección en curso (pulso discreto en su punto de estado).
    pub checking: &'a [bool],
}

/// Búferes reutilizados entre fotogramas.
#[derive(Default)]
pub struct SkyScratch {
    visible: Vec<usize>,
    buckets: Vec<Vec<usize>>,
    field: Vec<(f64, f64, u8)>,
}

/// Alfa de un astro durante el amanecer: la magnitud 0 enseguida, la 5 a mitad.
pub fn dawn_alpha(dawn: f64, magnitude: u8) -> f64 {
    if dawn >= 1.0 {
        return 1.0;
    }
    let start = f64::from(magnitude.min(5)) * 0.1;
    ((dawn - start) / 0.4).clamp(0.0, 1.0)
}

/// Color de identidad de un cúmulo: el elegido o el del motor; nunca cambia con el estado.
pub fn identity<'p>(palette: &'p Palette, custom: Option<&'p str>, engine: &str) -> &'p str {
    custom
        .filter(|color| !color.trim().is_empty() && !color.contains("var("))
        .unwrap_or_else(|| palette.engine(engine))
}

/// Cabecera de un cúmulo ya ajustada a su sitio.
#[derive(Debug, Clone, PartialEq)]
pub struct HeaderText {
    /// Nombre (recortado con «…» si hace falta); el código va siempre junto a él.
    pub name: String,
    pub meta: String,
}

/// Recorta `text` con «…» hasta que `measure` diga que cabe en `max_width` px.
fn ellipsize(text: &str, max_width: f64, measure: &mut dyn FnMut(&str) -> f64) -> String {
    if measure(text) <= max_width {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    for keep in (1..chars.len()).rev() {
        let mut out: String = chars[..keep].iter().collect();
        out = out.trim_end().to_owned();
        out.push('…');
        if measure(&out) <= max_width {
            return out;
        }
    }
    let mut out: String = chars.iter().take(1).collect();
    out.push('…');
    out
}

/// Ajusta la cabecera de un cúmulo a `room` px con la misma gramática en todas las placas:
/// primera línea `logo · nombre · S-xx` (el código no cede nunca: con poco sitio se recorta el
/// nombre con «…»); segunda línea `entorno · solo lectura · estado · latencia`, siempre en ese
/// orden. Con poco sitio ceden la latencia y «solo lectura» (el candado ya lo dice); después
/// el entorno se recorta con «…» o desaparece antes que el estado. `lead` es lo que ocupan el
/// punto de estado y el candado; `measure(texto, mono)` mide en px (nombre en la sans a 14 px,
/// el resto en mono a 11 px).
pub fn fit_header(
    name: &str,
    code: &str,
    parts: &[(String, u8)],
    room: f64,
    lead: f64,
    measure: &mut dyn FnMut(&str, bool) -> f64,
) -> HeaderText {
    const LOGO: f64 = 22.0;
    let line1 = room - LOGO - 8.0 - measure(code, true);
    let name = ellipsize(name, line1.max(12.0), &mut |text| measure(text, false));

    let budget = room - lead;
    let mut pieces: Vec<(String, u8)> = parts.to_vec();
    let compose = |pieces: &[(String, u8)]| {
        pieces
            .iter()
            .map(|(text, _)| text.as_str())
            .collect::<Vec<_>>()
            .join(" · ")
    };
    // Ceden primero las piezas de peso < 2 (latencia, «solo lectura»), la de menor peso antes.
    while measure(&compose(&pieces), true) > budget {
        let Some((index, _)) = pieces
            .iter()
            .enumerate()
            .filter(|(_, (_, weight))| *weight < ENVIRONMENT_WEIGHT)
            .min_by_key(|(_, (_, weight))| *weight)
        else {
            break;
        };
        pieces.remove(index);
    }
    // Después el entorno (la primera pieza) se recorta con «…» o se va, antes que el estado.
    if pieces.len() > 1 && measure(&compose(&pieces), true) > budget {
        let rest = format!(" · {}", compose(&pieces[1..]));
        let room = budget - measure(&rest, true);
        let short = ellipsize(&pieces[0].0, room, &mut |text| measure(text, true));
        if short.chars().count() >= 4 && measure(&short, true) <= room {
            pieces[0].0 = short;
        } else {
            pieces.remove(0);
        }
    }
    let meta = ellipsize(&compose(&pieces), budget, &mut |text| measure(text, true));
    HeaderText { name, meta }
}

/// Peso del entorno en el rótulo: lo que pese menos cede antes que él.
pub const ENVIRONMENT_WEIGHT: u8 = 2;

/// Medida estimada sin lienzo (tests y respaldo): sans a 14 px, mono a 11 px.
pub fn estimate(text: &str, mono: bool) -> f64 {
    if mono {
        text.chars().count() as f64 * 11.0 * 0.6
    } else {
        label_width(text, 14.0)
    }
}

/// Pinta el cielo (sin el fondo ni la retícula, que pinta `starmap::chart`).
pub fn draw_sky(pen: &mut impl Pen, frame: &SkyFrame, palette: &Palette, scratch: &mut SkyScratch) {
    let camera = frame.camera;
    let view = camera.view_rect(frame.width, frame.height);
    let margin = 40.0 / camera.scale;
    let mut visible = std::mem::take(&mut scratch.visible);
    frame.sky.query(view.expand(margin, margin), &mut visible);

    let clusters: Vec<usize> = frame
        .sky
        .clusters
        .iter()
        .enumerate()
        .filter(|(_, cluster)| cluster.region().expand(margin, margin).intersects(view))
        .map(|(index, _)| index)
        .collect();

    draw_field(pen, frame, palette, view, &clusters, scratch);
    draw_regions(pen, frame, palette, &clusters);
    draw_stars(pen, frame, palette, &visible, scratch);
    let mut grid = LabelGrid::new(frame.width, frame.height);
    draw_cluster_labels(pen, frame, palette, &clusters, &mut grid);
    reserve_stars(frame, palette, &visible, &mut grid);
    draw_star_names(pen, frame, palette, view, &mut grid);
    draw_markers(pen, frame, palette);
    pen.alpha(1.0);
    scratch.visible = visible;
}

/// Campo estelar de fondo: puntos de magnitud muy baja, deterministas y quietos (ni el
/// amanecer los anima), en la tinta tenue del tema. Nunca dentro de un cúmulo, para no
/// confundirse con una base.
fn draw_field(
    pen: &mut impl Pen,
    frame: &SkyFrame,
    palette: &Palette,
    view: Rect,
    clusters: &[usize],
    scratch: &mut SkyScratch,
) {
    let camera = frame.camera;
    field_points(view, camera.scale, &mut scratch.field);
    let sky = frame.sky;
    scratch.field.retain(|(x, y, _)| {
        !clusters.iter().any(|index| {
            let cluster = &sky.clusters[*index];
            (x - cluster.cx).hypot(y - cluster.cy) < cluster.radius + 10.0 / camera.scale
        })
    });
    pen.fill_color(&palette.fg3);
    for (level, (alpha, radius)) in [(0.24, 0.7), (0.34, 0.9), (0.46, 1.1)].iter().enumerate() {
        pen.alpha(*alpha);
        pen.begin();
        for (x, y, _) in scratch
            .field
            .iter()
            .filter(|point| usize::from(point.2) == level)
        {
            let (sx, sy) = camera.to_screen(*x, *y);
            pen.move_to(sx + radius, sy);
            pen.circle(sx, sy, *radius);
        }
        pen.fill();
    }
    pen.alpha(1.0);
}

/// Contorno hairline muy tenue de cada cúmulo; discontinuo si el servidor está caído,
/// naranja si tiene el foco. Es la región de contención, nunca una arista.
fn draw_regions(pen: &mut impl Pen, frame: &SkyFrame, palette: &Palette, clusters: &[usize]) {
    let camera = frame.camera;
    pen.line_width(1.0);
    for index in clusters {
        let cluster = &frame.sky.clusters[*index];
        let (sx, sy) = camera.to_screen(cluster.cx, cluster.cy);
        let radius = cluster.radius * camera.scale;
        if radius < 3.0 {
            continue;
        }
        let focused = frame.focus_cluster == Some(*index);
        if !cluster.online() {
            pen.fill_color(&palette.rest);
            pen.alpha(0.06);
            pen.begin();
            pen.move_to(sx + radius, sy);
            pen.circle(sx, sy, radius);
            pen.fill();
        }
        pen.stroke_color(if focused {
            &palette.accent
        } else {
            &palette.hairline
        });
        pen.alpha(if focused { 0.9 } else { 0.55 });
        pen.dash(if cluster.online() { &[] } else { &[4.0, 4.0] });
        pen.begin();
        pen.move_to(sx + radius, sy);
        pen.circle(sx, sy, radius);
        pen.stroke();
    }
    pen.dash(&[]);
    pen.alpha(1.0);
}

/// Astros: halo de identidad en los brillantes (por cúmulo) y núcleos agrupados por
/// (caído, magnitud) en un solo `fill`. Las bases con error son anillos huecos.
fn draw_stars(
    pen: &mut impl Pen,
    frame: &SkyFrame,
    palette: &Palette,
    visible: &[usize],
    scratch: &mut SkyScratch,
) {
    let camera = frame.camera;
    let sky = frame.sky;
    let radius_of = |magnitude: u8| {
        star_radius(
            palette.sky_magnitudes[usize::from(magnitude.min(5))],
            camera.scale,
        )
    };

    // Resplandor de tiza alrededor de los mayores: se ven grandes antes de leer nada.
    pen.fill_color(&palette.fg1);
    for magnitude in 0..=2u8 {
        let alpha = [0.10, 0.08, 0.06][usize::from(magnitude)] * dawn_alpha(frame.dawn, magnitude);
        if alpha <= 0.005 {
            continue;
        }
        pen.alpha(alpha);
        pen.begin();
        let radius = radius_of(magnitude) * 3.0;
        for star in visible {
            let item = &sky.stars[*star];
            if item.magnitude != magnitude || item.failed || !sky.clusters[item.cluster].online() {
                continue;
            }
            let (sx, sy) = camera.to_screen(item.x, item.y);
            pen.move_to(sx + radius, sy);
            pen.circle(sx, sy, radius);
        }
        pen.fill();
    }

    // Halos: uno por cúmulo visible con astros brillantes, en su color de identidad.
    let mut current: Option<usize> = None;
    let mut halo_open = false;
    for star in visible {
        let item = &sky.stars[*star];
        if item.magnitude > 2 || item.failed {
            continue;
        }
        let cluster = &sky.clusters[item.cluster];
        if !cluster.online() {
            continue;
        }
        if current != Some(item.cluster) {
            if halo_open {
                pen.fill();
            }
            current = Some(item.cluster);
            pen.fill_color(identity(
                palette,
                cluster.color.as_deref(),
                cluster.engine_key,
            ));
            pen.alpha(0.22 * dawn_alpha(frame.dawn, item.magnitude));
            pen.begin();
            halo_open = true;
        }
        let (sx, sy) = camera.to_screen(item.x, item.y);
        let radius = radius_of(item.magnitude) * 2.0;
        pen.move_to(sx + radius, sy);
        pen.circle(sx, sy, radius);
    }
    if halo_open {
        pen.fill();
    }

    // Núcleos: 2 estados × 6 magnitudes.
    scratch.buckets.resize_with(12, Vec::new);
    scratch.buckets.iter_mut().for_each(Vec::clear);
    let mut failed = Vec::new();
    for star in visible {
        let item = &sky.stars[*star];
        if item.failed {
            failed.push(*star);
            continue;
        }
        let down = !sky.clusters[item.cluster].online();
        scratch.buckets[usize::from(down) * 6 + usize::from(item.magnitude.min(5))].push(*star);
    }
    for (bucket, members) in scratch.buckets.iter().enumerate() {
        if members.is_empty() {
            continue;
        }
        let magnitude = (bucket % 6) as u8;
        let down = bucket >= 6;
        let alpha = dawn_alpha(frame.dawn, magnitude) * if down { 0.45 } else { 1.0 };
        if alpha <= 0.01 {
            continue;
        }
        let radius = radius_of(magnitude);
        pen.fill_color(if down { &palette.rest } else { &palette.fg1 });
        pen.alpha(alpha);
        pen.begin();
        for star in members {
            let item = &sky.stars[*star];
            let (sx, sy) = camera.to_screen(item.x, item.y);
            pen.move_to(sx + radius, sy);
            pen.circle(sx, sy, radius);
        }
        pen.fill();
    }
    if !failed.is_empty() {
        pen.stroke_color(&palette.danger);
        pen.line_width(1.5);
        pen.alpha(dawn_alpha(frame.dawn, 5));
        pen.begin();
        for star in failed {
            let item = &sky.stars[star];
            let radius = radius_of(item.magnitude).max(3.0);
            let (sx, sy) = camera.to_screen(item.x, item.y);
            pen.move_to(sx + radius, sy);
            pen.circle(sx, sy, radius);
        }
        pen.stroke();
    }
    pen.alpha(1.0);
}

/// Candado de trazo (arco + cuerpo), sin segmentos sueltos.
fn lock(pen: &mut impl Pen, x: f64, y: f64, color: &str) {
    pen.stroke_color(color);
    pen.fill_color(color);
    pen.line_width(1.3);
    pen.begin();
    pen.move_to(x + 6.5, y + 4.0);
    pen.circle(x + 4.5, y + 4.0, 2.0);
    pen.stroke();
    pen.begin();
    pen.rect(x + 1.5, y + 4.5, 6.0, 5.0);
    pen.fill();
}

/// Rótulo de cada cúmulo sobre su contorno: logo, nombre (sans semibold), código S-xx y,
/// debajo, entorno/candado, estado y latencia. Con poco zoom solo el código.
fn draw_cluster_labels(
    pen: &mut impl Pen,
    frame: &SkyFrame,
    palette: &Palette,
    clusters: &[usize],
    grid: &mut LabelGrid,
) {
    let camera = frame.camera;
    let compact = camera.scale < CODES_BELOW;
    pen.baseline("middle");
    pen.align("left");
    for index in clusters {
        let cluster = &frame.sky.clusters[*index];
        let (sx, top) = camera.to_screen(cluster.cx, cluster.cy - cluster.radius);
        let focused = frame.focus_cluster == Some(*index);
        let down = !cluster.online();
        let color = identity(palette, cluster.color.as_deref(), cluster.engine_key);
        if compact {
            let width = label_width(&cluster.code, 11.0);
            let rect = Rect::around(sx, top - 8.0, width / 2.0 + 2.0, 7.0);
            if !grid.place(rect, focused) {
                continue;
            }
            pen.font(&format!("500 11px {}", palette.font_mono));
            pen.align("center");
            pen.fill_color(if focused {
                &palette.accent
            } else {
                &palette.fg2
            });
            pen.alpha(if down { 0.7 } else { 1.0 });
            pen.text(&cluster.code, sx, top - 8.0);
            pen.align("left");
            continue;
        }

        // Cada cúmulo tiene su celda: el rótulo se ajusta a ella y siempre se dibuja. Cede
        // antes la segunda línea (latencia, estado) y el código que el nombre.
        let room = (cluster.label_room * camera.scale - 10.0).max(90.0);
        let guarded = cluster.production || cluster.read_only;
        let lead = if guarded { 26.0 } else { 14.0 };
        let name_font = format!("600 14px {}", palette.font_ui);
        let mono_font = format!("500 11px {}", palette.font_mono);
        let mut measure = |text: &str, mono: bool| {
            pen.measure(text, if mono { &mono_font } else { &name_font })
                .unwrap_or_else(|| estimate(text, mono))
        };
        let header = fit_header(
            &cluster.name,
            &cluster.code,
            &cluster_meta_parts(cluster),
            room,
            lead,
            &mut measure,
        );
        let name = header.name;
        let code_width = 8.0 + measure(&cluster.code, true);
        let name_width = measure(&name, false);
        let total = 22.0 + name_width + code_width;
        let x0 = sx - total / 2.0;
        let line1 = top - LABEL_H * 0.62 * camera.scale.clamp(0.5, 1.0) - 8.0;
        let line2 = line1 + 17.0;
        let meta = header.meta;
        let meta_width = measure(&meta, true) + lead;
        let rect = Rect {
            x0: x0.min(sx - meta_width / 2.0),
            y0: line1 - 9.0,
            x1: (x0 + total).max(sx + meta_width / 2.0),
            y1: line2 + 8.0,
        };
        grid.place(rect, true);
        pen.alpha(if down { 0.6 } else { 1.0 });
        if !pen.logo(
            cluster.engine_key,
            if down { &palette.rest } else { color },
            x0,
            line1 - 8.0,
            16.0,
        ) {
            // Mientras carga el logo, un punto del color de identidad ocupa su sitio.
            pen.fill_color(color);
            pen.begin();
            pen.move_to(x0 + 13.0, line1);
            pen.circle(x0 + 8.0, line1, 5.0);
            pen.fill();
        }
        pen.alpha(1.0);
        pen.font(&format!("600 14px {}", palette.font_ui));
        pen.stroke_color(&palette.bg);
        pen.line_width(3.0);
        pen.fill_color(if focused {
            &palette.accent
        } else if down {
            &palette.fg2
        } else {
            &palette.fg1
        });
        pen.outline_text(&name, x0 + 22.0, line1);
        pen.text(&name, x0 + 22.0, line1);
        pen.font(&format!("500 11px {}", palette.font_mono));
        pen.fill_color(&palette.fg3);
        pen.text(&cluster.code, x0 + 22.0 + name_width + 8.0, line1);

        // Segunda línea: punto de estado (forma, no solo color), candado y meta.
        let mut x = sx - meta_width / 2.0;
        let pip = match (
            cluster.pending || frame.checking.get(*index).copied().unwrap_or(false),
            cluster.status,
        ) {
            (true, _) => &palette.running,
            (false, arka_db_contract::map::ServerStatusDto::Online) => &palette.ok,
            (false, arka_db_contract::map::ServerStatusDto::Error) => &palette.danger,
            (false, arka_db_contract::map::ServerStatusDto::Offline) => &palette.rest,
        };
        let checking = cluster.pending || frame.checking.get(*index).copied().unwrap_or(false);
        pen.alpha(if checking {
            0.45 + 0.55 * (frame.pulse * TAU).cos().abs()
        } else {
            1.0
        });
        pen.begin();
        pen.move_to(x + 6.5, line2);
        pen.circle(x + 3.5, line2, 3.0);
        if cluster.online() || checking {
            pen.fill_color(pip);
            pen.fill();
        } else {
            pen.stroke_color(pip);
            pen.line_width(1.3);
            pen.stroke();
        }
        pen.alpha(1.0);
        x += 12.0;
        if guarded {
            lock(pen, x, line2 - 6.0, &palette.warn);
            x += 12.0;
        }
        pen.font(&format!("500 11px {}", palette.font_mono));
        pen.fill_color(if guarded { &palette.warn } else { &palette.fg3 });
        pen.text(&meta, x, line2);
    }
    pen.alpha(1.0);
    pen.baseline("alphabetic");
}

/// Los astros visibles son obstáculos: ningún nombre de base se pinta encima de otro astro.
fn reserve_stars(frame: &SkyFrame, palette: &Palette, visible: &[usize], grid: &mut LabelGrid) {
    let camera = frame.camera;
    for star in visible {
        let item = &frame.sky.stars[*star];
        let radius = star_radius(
            palette.sky_magnitudes[usize::from(item.magnitude.min(5))],
            camera.scale,
        ) + 1.0;
        let (sx, sy) = camera.to_screen(item.x, item.y);
        grid.reserve(Rect::around(sx, sy, radius, radius));
    }
}

/// Nombres de base en la sans de UI: brillantes primero, sin solaparse con nada. Cada uno
/// prueba derecha, izquierda, arriba y abajo de su astro antes de ocultarse; el activo y el
/// del hover se pintan siempre.
fn draw_star_names(
    pen: &mut impl Pen,
    frame: &SkyFrame,
    palette: &Palette,
    view: Rect,
    grid: &mut LabelGrid,
) {
    let camera = frame.camera;
    let sky = frame.sky;
    let mut drawn = 0usize;
    pen.baseline("middle");
    pen.align("left");
    let forced = frame.active.into_iter().chain(frame.hover);
    for star in forced.chain(sky.priority.iter().copied()) {
        if drawn >= MAX_LABELS {
            break;
        }
        let item = &sky.stars[star];
        if !view.contains(item.x, item.y) {
            continue;
        }
        let force = frame.active == Some(star) || frame.hover == Some(star);
        if !force && camera.scale < NAMES_FROM && item.magnitude > 1 {
            continue;
        }
        let radius = star_radius(
            palette.sky_magnitudes[usize::from(item.magnitude.min(5))],
            camera.scale,
        );
        let (sx, sy) = camera.to_screen(item.x, item.y);
        let size = if item.magnitude <= 1 || force {
            13.0
        } else {
            12.0
        };
        let Some(rect) = grid.place_label(
            (sx, sy),
            radius + 5.0,
            label_width(&item.name, size),
            size * 1.2,
            force,
        ) else {
            continue;
        };
        let (x, sy) = (rect.x0, rect.center().1);
        let down = !sky.clusters[item.cluster].online();
        pen.alpha(dawn_alpha(frame.dawn, item.magnitude) * if down { 0.6 } else { 1.0 });
        pen.font(&format!("600 {size}px {}", palette.font_ui));
        pen.stroke_color(&palette.bg);
        pen.line_width(3.0);
        pen.fill_color(if force {
            &palette.fg1
        } else if down {
            &palette.rest
        } else if item.magnitude <= 1 {
            &palette.fg1
        } else {
            &palette.fg2
        });
        pen.outline_text(&item.name, x, sy);
        pen.text(&item.name, x, sy);
        drawn += 1;
    }
    pen.alpha(1.0);
    pen.baseline("alphabetic");
}

/// Retícula naranja (dos anillos) sobre el astro activo y anillo tenue sobre el hover.
fn draw_markers(pen: &mut impl Pen, frame: &SkyFrame, palette: &Palette) {
    let camera = frame.camera;
    for (star, strong) in [(frame.hover, false), (frame.active, true)] {
        let Some(star) = star else { continue };
        let Some(item) = frame.sky.stars.get(star) else {
            continue;
        };
        let (sx, sy) = camera.to_screen(item.x, item.y);
        let radius = star_radius(
            palette.sky_magnitudes[usize::from(item.magnitude.min(5))],
            camera.scale,
        );
        pen.stroke_color(if strong {
            &palette.accent
        } else {
            &palette.fg2
        });
        pen.alpha(if strong { 1.0 } else { 0.6 });
        pen.line_width(1.5);
        for ring in if strong {
            [radius + 6.0, radius + 11.0]
        } else {
            [radius + 6.0, 0.0]
        } {
            if ring <= 0.0 {
                continue;
            }
            pen.begin();
            pen.move_to(sx + ring, sy);
            pen.circle(sx, sy, ring);
            pen.stroke();
        }
    }
    pen.alpha(1.0);
}

/* Implementación real ------------------------------------------------------- */

/// `Pen` sobre el contexto 2D del lienzo, con la caché de logos del motor.
pub struct CanvasPen<'a> {
    pub ctx: &'a web_sys::CanvasRenderingContext2d,
    pub logos: &'a dyn Fn(&str, &str) -> Option<web_sys::HtmlImageElement>,
}

impl Pen for CanvasPen<'_> {
    fn measure(&mut self, text: &str, font: &str) -> Option<f64> {
        self.ctx.set_font(font);
        self.ctx
            .measure_text(text)
            .ok()
            .map(|metrics| metrics.width())
    }
    fn fill_color(&mut self, color: &str) {
        self.ctx.set_fill_style_str(color);
    }
    fn stroke_color(&mut self, color: &str) {
        self.ctx.set_stroke_style_str(color);
    }
    fn alpha(&mut self, alpha: f64) {
        self.ctx.set_global_alpha(alpha);
    }
    fn line_width(&mut self, width: f64) {
        self.ctx.set_line_width(width);
    }
    fn dash(&mut self, pattern: &[f64]) {
        let array = js_sys::Array::new();
        for value in pattern {
            array.push(&wasm_bindgen::JsValue::from_f64(*value));
        }
        let _ = self.ctx.set_line_dash(&array);
    }
    fn font(&mut self, font: &str) {
        self.ctx.set_font(font);
    }
    fn align(&mut self, align: &str) {
        self.ctx.set_text_align(align);
    }
    fn baseline(&mut self, baseline: &str) {
        self.ctx.set_text_baseline(baseline);
    }
    fn begin(&mut self) {
        self.ctx.begin_path();
    }
    fn move_to(&mut self, x: f64, y: f64) {
        self.ctx.move_to(x, y);
    }
    fn circle(&mut self, x: f64, y: f64, radius: f64) {
        let _ = self.ctx.arc(x, y, radius, 0.0, TAU);
    }
    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        self.ctx.rect(x, y, w, h);
    }
    fn fill(&mut self) {
        self.ctx.fill();
    }
    fn stroke(&mut self) {
        self.ctx.stroke();
    }
    fn text(&mut self, text: &str, x: f64, y: f64) {
        let _ = self.ctx.fill_text(text, x, y);
    }
    fn outline_text(&mut self, text: &str, x: f64, y: f64) {
        self.ctx.set_line_join("round");
        let _ = self.ctx.stroke_text(text, x, y);
    }
    fn logo(&mut self, engine: &str, color: &str, x: f64, y: f64, size: f64) -> bool {
        match (self.logos)(engine, color) {
            Some(image) if image.complete() && image.natural_width() > 0 => self
                .ctx
                .draw_image_with_html_image_element_and_dw_and_dh(&image, x, y, size, size)
                .is_ok(),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use arka_db_contract::connection::{EngineKindDto, EnvironmentDto};
    use arka_db_contract::map::{
        DatabaseNodeDto, DatabaseStatusDto, ServerNodeDto, ServerStatusDto,
    };

    use super::*;
    use crate::features::map::sky::Look;

    #[derive(Debug, Clone, PartialEq)]
    enum Op {
        Move(f64, f64),
        Circle(f64, f64, f64),
        Rect,
        Begin,
        Fill,
        Stroke,
        Text(String),
        Logo,
    }

    #[derive(Default)]
    struct Recorder {
        ops: Vec<Op>,
    }

    impl Pen for Recorder {
        fn fill_color(&mut self, _: &str) {}
        fn stroke_color(&mut self, _: &str) {}
        fn alpha(&mut self, _: f64) {}
        fn line_width(&mut self, _: f64) {}
        fn dash(&mut self, _: &[f64]) {}
        fn font(&mut self, _: &str) {}
        fn align(&mut self, _: &str) {}
        fn baseline(&mut self, _: &str) {}
        fn begin(&mut self) {
            self.ops.push(Op::Begin);
        }
        fn move_to(&mut self, x: f64, y: f64) {
            self.ops.push(Op::Move(x, y));
        }
        fn circle(&mut self, x: f64, y: f64, radius: f64) {
            self.ops.push(Op::Circle(x, y, radius));
        }
        fn rect(&mut self, _: f64, _: f64, _: f64, _: f64) {
            self.ops.push(Op::Rect);
        }
        fn fill(&mut self) {
            self.ops.push(Op::Fill);
        }
        fn stroke(&mut self) {
            self.ops.push(Op::Stroke);
        }
        fn text(&mut self, text: &str, _: f64, _: f64) {
            self.ops.push(Op::Text(text.to_owned()));
        }
        fn outline_text(&mut self, _: &str, _: f64, _: f64) {}
        fn logo(&mut self, _: &str, _: &str, _: f64, _: f64, _: f64) -> bool {
            self.ops.push(Op::Logo);
            true
        }
    }

    fn palette() -> Palette {
        let color = || "c".to_owned();
        Palette {
            bg: color(),
            grid: color(),
            line: color(),
            line_strong: color(),
            plate: color(),
            fg1: color(),
            fg2: color(),
            fg3: color(),
            brand: color(),
            accent: color(),
            related: color(),
            related_ink: color(),
            rest: color(),
            font_ui: color(),
            font_mono: color(),
            hairline: color(),
            ok: color(),
            warn: color(),
            danger: color(),
            running: color(),
            engines: Vec::new(),
            magnitudes: [14.0, 11.0, 9.0, 7.0, 5.0, 3.0],
            sky_magnitudes: [30.0, 21.0, 14.0, 9.0, 5.5, 3.0],
        }
    }

    fn servers() -> Vec<ServerNodeDto> {
        (0..12)
            .map(|s| ServerNodeDto {
                id: format!("c{s}"),
                name: format!("servidor {s}"),
                engine: EngineKindDto::Postgres,
                environment: if s % 3 == 0 {
                    EnvironmentDto::Prod
                } else {
                    EnvironmentDto::Dev
                },
                status: if s == 5 {
                    ServerStatusDto::Offline
                } else {
                    ServerStatusDto::Online
                },
                read_only: s % 3 == 0,
                latency_ms: Some(9),
                databases: (0..8)
                    .map(|d| DatabaseNodeDto {
                        name: format!("base{d}"),
                        tables: d * 30,
                        views: 1,
                        status: if d == 7 {
                            DatabaseStatusDto::Error
                        } else {
                            DatabaseStatusDto::Online
                        },
                    })
                    .collect(),
                last_error: (s == 5).then(|| "rechazada".to_owned()),
            })
            .collect()
    }

    fn record(scale: f64) -> (Sky, Vec<Op>) {
        let sky = Sky::build(&servers(), |_| Look {
            environment: "DEV".to_owned(),
            ..Look::default()
        });
        let first = &sky.clusters[0];
        let camera = Camera {
            x: 720.0 - first.cx * scale,
            y: 450.0 - first.cy * scale,
            scale,
        };
        let checking = vec![false; sky.clusters.len()];
        let frame = SkyFrame {
            sky: &sky,
            camera,
            width: 1440.0,
            height: 900.0,
            dawn: 1.0,
            pulse: 0.0,
            active: Some(0),
            hover: Some(3),
            focus_cluster: Some(1),
            checking: &checking,
        };
        let mut recorder = Recorder::default();
        draw_sky(
            &mut recorder,
            &frame,
            &palette(),
            &mut SkyScratch::default(),
        );
        (sky, recorder.ops)
    }

    /// Regresión F-03.1/ADR-0004 en canvas: un fotograma completo del cielo no emite ni un
    /// solo segmento, y cada subtrazado empieza en el borde de su propio círculo (no une
    /// astros ni cúmulos).
    #[test]
    fn f_03_1_sky_frame_emits_no_segments_between_stars() {
        for scale in [0.05, 0.3, 0.8, 1.6] {
            let (_, ops) = record(scale);
            for pair in ops.windows(2) {
                if let [Op::Move(x, y), next] = pair {
                    match next {
                        Op::Circle(cx, cy, r) => {
                            assert!((x - (cx + r)).abs() < 1e-6 && (y - cy).abs() < 1e-6);
                        }
                        other => panic!("move_to seguido de {other:?}"),
                    }
                }
            }
        }
    }

    #[test]
    fn f_03_1_sky_frame_draws_every_visible_star_and_cluster_label() {
        let (sky, ops) = record(0.8);
        let circles = ops.iter().filter(|op| matches!(op, Op::Circle(..))).count();
        assert!(circles >= 8, "faltan astros");
        let texts: Vec<&String> = ops
            .iter()
            .filter_map(|op| match op {
                Op::Text(text) => Some(text),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|text| *text == &sky.clusters[0].name));
        assert!(texts.iter().any(|text| text.as_str() == "S-01"));
        assert!(ops.contains(&Op::Logo));
        // Con muy poco zoom solo quedan los códigos de cúmulo.
        let (_, far) = record(0.05);
        assert!(!far.contains(&Op::Logo));
    }

    #[test]
    fn f_03_1_cluster_labels_are_clipped_to_their_cell() {
        let mut sans = |text: &str| estimate(text, false);
        assert_eq!(ellipsize("shop", 200.0, &mut sans), "shop");
        let clipped = ellipsize("Facturación · producción", 80.0, &mut sans);
        assert!(clipped.ends_with('…'));
        assert!(estimate(&clipped, false) <= 80.0);
        assert_eq!(ellipsize("abc", 1.0, &mut sans), "a…");
    }

    /// Todos los cúmulos visibles llevan rótulo aunque los nombres sean largos.
    #[test]
    fn f_03_1_every_visible_cluster_is_labelled() {
        let (sky, ops) = record(0.6);
        let texts: Vec<String> = ops
            .iter()
            .filter_map(|op| match op {
                Op::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        for cluster in sky.clusters.iter().take(3) {
            assert!(texts.contains(&cluster.code), "falta {}", cluster.code);
        }
    }

    /// Misma gramática en todas las placas: el código S-xx no cede nunca (se recorta el
    /// nombre) y el estado aguanta más que el entorno, que se recorta o se va antes.
    #[test]
    fn f_03_1_cluster_headers_always_keep_code_and_state_in_the_same_order() {
        let parts = |items: &[(&str, u8)]| {
            items
                .iter()
                .map(|(text, weight)| ((*text).to_owned(), *weight))
                .collect::<Vec<_>>()
        };
        let mut measure = estimate;
        // Sitio de sobra: todo en su sitio.
        let roomy = fit_header(
            "Tienda · local",
            "S-01",
            &parts(&[("DEVELOPMENT", 2), ("2 ms", 0)]),
            400.0,
            14.0,
            &mut measure,
        );
        assert_eq!(roomy.name, "Tienda · local");
        assert_eq!(roomy.meta, "DEVELOPMENT · 2 ms");

        // Sin sitio para nombre + código: el nombre se recorta, el código se queda.
        let name = "Facturación · producción";
        let room = 22.0 + estimate(name, false) + 4.0;
        let tight = fit_header(
            name,
            "S-03",
            &parts(&[("PRODUCTION", 2), ("solo lectura", 1), ("41 ms", 0)]),
            room,
            26.0,
            &mut measure,
        );
        assert!(tight.name.ends_with('…'), "{}", tight.name);
        assert!(
            22.0 + estimate(&tight.name, false) + 8.0 + estimate("S-03", true) <= room,
            "nombre + código caben"
        );
        // Ceden latencia y «solo lectura»; el entorno se queda.
        assert!(tight.meta.starts_with("PRODUCTION"), "{}", tight.meta);
        assert!(!tight.meta.contains("41 ms"), "{}", tight.meta);
        assert!(estimate(&tight.meta, true) + 26.0 <= room);

        // El estado aguanta más que el entorno: este se recorta con «…» antes.
        let full = "STAGING · Sin conexión";
        let down = fit_header(
            "ERP",
            "S-05",
            &parts(&[("STAGING", 2), ("solo lectura", 1), ("Sin conexión", 3)]),
            14.0 + estimate(full, true) - 2.0 * 11.0 * 0.6,
            14.0,
            &mut measure,
        );
        assert!(down.meta.ends_with("Sin conexión"), "{}", down.meta);
        assert!(
            down.meta.starts_with("STA") && down.meta.contains('…'),
            "{}",
            down.meta
        );

        // Con aún menos sitio el entorno se va y el estado sigue.
        let gone = fit_header(
            "ERP",
            "S-05",
            &parts(&[("STAGING", 2), ("Sin conexión", 3)]),
            14.0 + estimate("ST… · Sin conexión", true),
            14.0,
            &mut measure,
        );
        assert_eq!(gone.meta, "Sin conexión");

        // Orden estable: entorno antes que estado en todas las placas.
        let order = fit_header(
            "CRM",
            "S-04",
            &parts(&[
                ("PRODUCTION", 2),
                ("solo lectura", 1),
                ("Sin conexión", 3),
                ("9 ms", 0),
            ]),
            400.0,
            26.0,
            &mut measure,
        );
        assert_eq!(
            order.meta,
            "PRODUCTION · solo lectura · Sin conexión · 9 ms"
        );
    }

    #[test]
    fn f_03_4_dawn_lights_bright_stars_first_and_ends_lit() {
        assert!(dawn_alpha(0.2, 0) > dawn_alpha(0.2, 5));
        assert_eq!(dawn_alpha(0.0, 5), 0.0);
        assert_eq!(dawn_alpha(1.0, 5), 1.0);
        assert_eq!(dawn_alpha(0.9, 5), 1.0);
    }
}
