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

use crate::features::map::sky::{cluster_meta, Sky, LABEL_H};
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

/// Recorta un rótulo con «…» para que quepa en `max_width` px (ancho estimado).
pub fn fit_text(text: &str, font_px: f64, max_width: f64) -> String {
    if label_width(text, font_px) <= max_width {
        return text.to_owned();
    }
    let fits = (max_width / (font_px * 0.56)).floor() as usize;
    let keep = fits.saturating_sub(1).max(1);
    let mut out: String = text.chars().take(keep).collect();
    out = out.trim_end().to_owned();
    out.push('…');
    out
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

    draw_regions(pen, frame, palette, &clusters);
    draw_stars(pen, frame, palette, &visible, scratch);
    let mut grid = LabelGrid::new(frame.width, frame.height);
    draw_cluster_labels(pen, frame, palette, &clusters, &mut grid);
    draw_star_names(pen, frame, palette, view, &mut grid);
    draw_markers(pen, frame, palette);
    pen.alpha(1.0);
    scratch.visible = visible;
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
            palette.magnitudes[usize::from(magnitude.min(5))],
            camera.scale,
        )
    };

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
            pen.alpha(0.16 * dawn_alpha(frame.dawn, item.magnitude));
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

        // Cada cúmulo tiene su celda: el rótulo se recorta a ella y siempre se dibuja.
        let room = (cluster.label_room * camera.scale).max(90.0);
        let code_width = label_width(&cluster.code, 11.0);
        let name = fit_text(&cluster.name, 14.0, room - 28.0 - code_width);
        let name_width = label_width(&name, 14.0);
        let total = 20.0 + name_width + 8.0 + code_width;
        let x0 = sx - total / 2.0;
        let line1 = top - LABEL_H * 0.62 * camera.scale.clamp(0.5, 1.0) - 8.0;
        let line2 = line1 + 17.0;
        let guarded = cluster.production || cluster.read_only;
        let meta = fit_text(
            &cluster_meta(cluster),
            11.0,
            room - if guarded { 26.0 } else { 14.0 },
        );
        let meta_width = label_width(&meta, 11.0) + if guarded { 26.0 } else { 14.0 };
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

/// Nombres de base en la sans de UI: brillantes primero, sin solaparse con nada.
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
            palette.magnitudes[usize::from(item.magnitude.min(5))],
            camera.scale,
        );
        let (sx, sy) = camera.to_screen(item.x, item.y);
        let size = if item.magnitude <= 1 || force {
            13.0
        } else {
            12.0
        };
        let x = sx + radius + 5.0;
        let rect = Rect {
            x0: x,
            y0: sy - size * 0.6,
            x1: x + label_width(&item.name, size),
            y1: sy + size * 0.6,
        };
        if !grid.place(rect, force) {
            continue;
        }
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
            palette.magnitudes[usize::from(item.magnitude.min(5))],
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
        assert_eq!(fit_text("shop", 14.0, 200.0), "shop");
        let clipped = fit_text("Facturación · producción", 14.0, 80.0);
        assert!(clipped.ends_with('…'));
        assert!(label_width(&clipped, 14.0) <= 80.0 + 14.0 * 0.56);
        assert_eq!(fit_text("abc", 14.0, 1.0), "a…");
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

    #[test]
    fn f_03_4_dawn_lights_bright_stars_first_and_ends_lit() {
        assert!(dawn_alpha(0.2, 0) > dawn_alpha(0.2, 5));
        assert_eq!(dawn_alpha(0.0, 5), 0.0);
        assert_eq!(dawn_alpha(1.0, 5), 1.0);
        assert_eq!(dawn_alpha(0.9, 5), 1.0);
    }
}
