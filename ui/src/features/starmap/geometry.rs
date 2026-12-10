// SPDX-License-Identifier: GPL-3.0-or-later

//! Geometría compartida de las cartas estelares (mapa de inicio y ERD): rectángulos, cámara
//! con zoom en el puntero, rampa de radio por magnitud, retícula, rejilla espacial para
//! culling/hit-test y rejilla de rótulos sin solape. Lógica pura, sin DOM.

/// Límites de zoom: con 10 000 tablas hace falta alejarse mucho para ver la placa entera.
pub const MIN_SCALE: f64 = 0.02;
pub const MAX_SCALE: f64 = 2.5;

/* Geometría -------------------------------------------------------------- */

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Rect {
    pub const EMPTY: Self = Self {
        x0: 0.0,
        y0: 0.0,
        x1: 0.0,
        y1: 0.0,
    };

    pub fn around(x: f64, y: f64, half_w: f64, half_h: f64) -> Self {
        Self {
            x0: x - half_w,
            y0: y - half_h,
            x1: x + half_w,
            y1: y + half_h,
        }
    }

    pub fn width(self) -> f64 {
        self.x1 - self.x0
    }

    pub fn height(self) -> f64 {
        self.y1 - self.y0
    }

    pub fn center(self) -> (f64, f64) {
        ((self.x0 + self.x1) / 2.0, (self.y0 + self.y1) / 2.0)
    }

    pub fn intersects(self, other: Self) -> bool {
        self.x0 <= other.x1 && other.x0 <= self.x1 && self.y0 <= other.y1 && other.y0 <= self.y1
    }

    pub fn contains(self, x: f64, y: f64) -> bool {
        x >= self.x0 && x <= self.x1 && y >= self.y0 && y <= self.y1
    }

    pub fn expand(self, dx: f64, dy: f64) -> Self {
        Self {
            x0: self.x0 - dx,
            y0: self.y0 - dy,
            x1: self.x1 + dx,
            y1: self.y1 + dy,
        }
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }
}

/* Cámara ----------------------------------------------------------------- */

/// Cámara del lienzo: `pantalla = mundo × scale + (x, y)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
}

impl Camera {
    pub fn to_screen(self, wx: f64, wy: f64) -> (f64, f64) {
        (wx * self.scale + self.x, wy * self.scale + self.y)
    }

    pub fn to_world(self, sx: f64, sy: f64) -> (f64, f64) {
        ((sx - self.x) / self.scale, (sy - self.y) / self.scale)
    }

    /// Rectángulo del mundo visible en un lienzo de `width × height` px.
    pub fn view_rect(self, width: f64, height: f64) -> Rect {
        let (x0, y0) = self.to_world(0.0, 0.0);
        let (x1, y1) = self.to_world(width, height);
        Rect { x0, y0, x1, y1 }
    }

    /// Zoom manteniendo fijo el punto de pantalla `(px, py)`.
    pub fn zoom_at(self, px: f64, py: f64, factor: f64) -> Self {
        let scale = (self.scale * factor).clamp(MIN_SCALE, MAX_SCALE);
        let ratio = scale / self.scale;
        Self {
            x: px - (px - self.x) * ratio,
            y: py - (py - self.y) * ratio,
            scale,
        }
    }

    pub fn pan(self, dx: f64, dy: f64) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            ..self
        }
    }

    /// Centra el punto del mundo `(wx, wy)` con al menos `min_scale` de zoom.
    pub fn centered_on(self, wx: f64, wy: f64, width: f64, height: f64, min_scale: f64) -> Self {
        let scale = self.scale.max(min_scale).clamp(MIN_SCALE, MAX_SCALE);
        Self {
            x: width / 2.0 - wx * scale,
            y: height / 2.0 - wy * scale,
            scale,
        }
    }

    /// Encuadra `bounds` con un margen de 48 px, sin pasar del 100 %.
    pub fn fit(bounds: Rect, width: f64, height: f64) -> Self {
        let margin = 48.0;
        let scale = ((width - 2.0 * margin) / bounds.width().max(1.0))
            .min((height - 2.0 * margin) / bounds.height().max(1.0))
            .clamp(MIN_SCALE, 1.0);
        let (cx, cy) = bounds.center();
        Self {
            x: width / 2.0 - cx * scale,
            y: height / 2.0 - cy * scale,
            scale,
        }
    }

    /// Interpolación para los tránsitos de cámara (zoom en escala logarítmica).
    pub fn lerp(self, to: Self, t: f64) -> Self {
        let t = t.clamp(0.0, 1.0);
        if t >= 1.0 {
            return to;
        }
        if t <= 0.0 {
            return self;
        }
        let scale = (self.scale.ln() + (to.scale.ln() - self.scale.ln()) * t).exp();
        // Posición lineal y zoom logarítmico: el acercamiento se percibe uniforme.
        Self {
            x: self.x + (to.x - self.x) * t,
            y: self.y + (to.y - self.y) * t,
            scale,
        }
    }
}

/// Curva de salida exponencial (`--ease-out`): rápida al principio, sin rebote.
pub fn ease_out(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    if t >= 1.0 {
        1.0
    } else {
        1.0 - 2f64.powf(-10.0 * t)
    }
}

/// Radio en pantalla de un astro: el diámetro del token de magnitud crece suave con el zoom.
pub fn star_radius(diameter_px: f64, scale: f64) -> f64 {
    let growth = (scale / 0.5).sqrt().clamp(0.75, 2.4);
    (diameter_px * growth / 2.0).max(1.2)
}

/// Paso de la retícula de coordenadas (en unidades de mundo) para que en pantalla quede
/// entre 80 y 160 px.
pub fn grid_step(scale: f64) -> f64 {
    let mut step = 96.0;
    while step * scale < 80.0 {
        step *= 2.0;
    }
    while step * scale >= 160.0 && step > 6.0 {
        step /= 2.0;
    }
    step
}

/// Rejilla espacial uniforme para culling y hit-testing sin recorrer todas las tablas.
#[derive(Debug, Clone)]
pub struct SpatialGrid {
    origin_x: f64,
    origin_y: f64,
    cell: f64,
    columns: usize,
    rows: usize,
    cells: Vec<Vec<u32>>,
}

impl SpatialGrid {
    const MAX_SIDE: usize = 96;

    /// Indexa puntos `(x, y)`; el índice de cada punto es su posición en el iterador.
    pub fn build(points: impl IntoIterator<Item = (f64, f64)>, bounds: Rect) -> Self {
        let side = bounds.width().max(bounds.height()).max(1.0);
        let cell = (side / Self::MAX_SIDE as f64).max(64.0);
        let columns = ((bounds.width() / cell).ceil() as usize).clamp(1, Self::MAX_SIDE);
        let rows = ((bounds.height() / cell).ceil() as usize).clamp(1, Self::MAX_SIDE);
        let mut grid = Self {
            origin_x: bounds.x0,
            origin_y: bounds.y0,
            cell,
            columns,
            rows,
            cells: vec![Vec::new(); columns * rows],
        };
        for (index, (x, y)) in points.into_iter().enumerate() {
            let (column, row) = grid.cell_of(x, y);
            grid.cells[row * columns + column].push(index as u32);
        }
        grid
    }

    fn cell_of(&self, x: f64, y: f64) -> (usize, usize) {
        let column = ((x - self.origin_x) / self.cell).floor().max(0.0) as usize;
        let row = ((y - self.origin_y) / self.cell).floor().max(0.0) as usize;
        (column.min(self.columns - 1), row.min(self.rows - 1))
    }

    /// Añade a `out` los índices de las celdas que toca `rect` (el llamador filtra).
    pub fn query(&self, rect: Rect, out: &mut Vec<usize>) {
        let (c0, r0) = self.cell_of(rect.x0, rect.y0);
        let (c1, r1) = self.cell_of(rect.x1, rect.y1);
        for row in r0..=r1 {
            for column in c0..=c1 {
                out.extend(
                    self.cells[row * self.columns + column]
                        .iter()
                        .map(|index| *index as usize),
                );
            }
        }
    }
}

/* Colisión de rótulos ----------------------------------------------------- */

/// Ocupación de pantalla en celdas gruesas para no apilar nombres.
#[derive(Debug, Clone)]
pub struct LabelGrid {
    cell_w: f64,
    cell_h: f64,
    columns: usize,
    rows: usize,
    width: f64,
    height: f64,
    /// Índices de `rects` que tocan cada celda: la colisión es exacta, la rejilla solo acota.
    cells: Vec<Vec<u32>>,
    rects: Vec<Rect>,
    /// Aristas dibujadas (tramo en pantalla e id): los rótulos las evitan si pueden.
    segments: Vec<Segment>,
}

/// Tramo de arista en pantalla: inicio, fin e id de la arista.
pub type Segment = ((f64, f64), (f64, f64), usize);

/// Lado del astro en el que se coloca un rótulo, por orden de preferencia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Right,
    Left,
    Above,
    Below,
}

impl Side {
    pub const ALL: [Self; 4] = [Self::Right, Self::Left, Self::Above, Self::Below];
}

/// Rectángulo de un rótulo de `w`×`h` al lado `side` de un astro en `(x, y)` a distancia `gap`
/// de su centro (a la derecha/izquierda, centrado en vertical; arriba/abajo, centrado en
/// horizontal).
pub fn label_rect(anchor: (f64, f64), gap: f64, w: f64, h: f64, side: Side) -> Rect {
    let (x, y) = anchor;
    match side {
        Side::Right => Rect {
            x0: x + gap,
            y0: y - h / 2.0,
            x1: x + gap + w,
            y1: y + h / 2.0,
        },
        Side::Left => Rect {
            x0: x - gap - w,
            y0: y - h / 2.0,
            x1: x - gap,
            y1: y + h / 2.0,
        },
        Side::Above => Rect {
            x0: x - w / 2.0,
            y0: y - gap - h,
            x1: x + w / 2.0,
            y1: y - gap,
        },
        Side::Below => Rect {
            x0: x - w / 2.0,
            y0: y + gap,
            x1: x + w / 2.0,
            y1: y + gap + h,
        },
    }
}

/// Margen que un rótulo deja con el borde del lienzo.
const EDGE: f64 = 4.0;

impl LabelGrid {
    pub fn new(width: f64, height: f64) -> Self {
        let (cell_w, cell_h) = (48.0, 24.0);
        let columns = (width / cell_w).ceil().max(1.0) as usize;
        let rows = (height / cell_h).ceil().max(1.0) as usize;
        Self {
            cell_w,
            cell_h,
            columns,
            rows,
            width,
            height,
            cells: vec![Vec::new(); columns * rows],
            rects: Vec::new(),
            segments: Vec::new(),
        }
    }

    /// Registra una arista dibujada como obstáculo blando para los rótulos.
    pub fn add_segment(&mut self, start: (f64, f64), end: (f64, f64), id: usize) {
        self.segments.push((start, end, id));
    }

    /// `true` si `rect` cruza alguna arista registrada distinta de `skip`.
    pub fn crosses_segment(&self, rect: Rect, skip: Option<usize>) -> bool {
        self.segments
            .iter()
            .any(|(a, b, id)| Some(*id) != skip && segment_hits_rect(*a, *b, rect))
    }

    fn span(&self, rect: Rect) -> Option<(usize, usize, usize, usize)> {
        if rect.x1 < 0.0 || rect.y1 < 0.0 || rect.x0 > self.width || rect.y0 > self.height {
            return None;
        }
        let c0 = (rect.x0.max(0.0) / self.cell_w) as usize;
        let r0 = (rect.y0.max(0.0) / self.cell_h) as usize;
        if c0 >= self.columns || r0 >= self.rows {
            return None;
        }
        let c1 = ((rect.x1.max(0.0) / self.cell_w) as usize).min(self.columns - 1);
        let r1 = ((rect.y1.max(0.0) / self.cell_h) as usize).min(self.rows - 1);
        Some((c0, r0, c1, r1))
    }

    /// `true` si `rect` no pisa ningún rectángulo reservado (bordes que se tocan no cuentan).
    pub fn is_free(&self, rect: Rect) -> bool {
        let Some((c0, r0, c1, r1)) = self.span(rect) else {
            return true;
        };
        for row in r0..=r1 {
            for column in c0..=c1 {
                for index in &self.cells[row * self.columns + column] {
                    if overlaps(self.rects[*index as usize], rect) {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// `true` si `rect` cabe entero dentro del lienzo, con un pequeño margen.
    pub fn inside(&self, rect: Rect) -> bool {
        rect.x0 >= EDGE
            && rect.y0 >= EDGE
            && rect.x1 <= self.width - EDGE
            && rect.y1 <= self.height - EDGE
    }

    /// Desplaza `rect` lo justo para que quede dentro del lienzo (nunca se recorta en el borde).
    pub fn clamp(&self, rect: Rect) -> Rect {
        let dx = if rect.x0 < EDGE {
            EDGE - rect.x0
        } else if rect.x1 > self.width - EDGE {
            (self.width - EDGE - rect.x1).max(EDGE - rect.x0)
        } else {
            0.0
        };
        let dy = if rect.y0 < EDGE {
            EDGE - rect.y0
        } else if rect.y1 > self.height - EDGE {
            (self.height - EDGE - rect.y1).max(EDGE - rect.y0)
        } else {
            0.0
        };
        Rect {
            x0: rect.x0 + dx,
            y0: rect.y0 + dy,
            x1: rect.x1 + dx,
            y1: rect.y1 + dy,
        }
    }

    /// Reserva `rect` sin comprobar nada (obstáculos: retícula, astros del foco).
    pub fn reserve(&mut self, rect: Rect) {
        let Some((c0, r0, c1, r1)) = self.span(rect) else {
            return;
        };
        let index = self.rects.len() as u32;
        self.rects.push(rect);
        for row in r0..=r1 {
            for column in c0..=c1 {
                self.cells[row * self.columns + column].push(index);
            }
        }
    }

    /// Reserva el rectángulo si está libre. `force` lo reserva siempre.
    pub fn place(&mut self, rect: Rect, force: bool) -> bool {
        if self.span(rect).is_none() {
            // Fuera del lienzo: no se pinta salvo que sea forzado (y entonces no reserva nada).
            return force;
        }
        if force || self.is_free(rect) {
            self.reserve(rect);
            true
        } else {
            false
        }
    }

    /// Cuántos rectángulos reservados pisa `rect` (para elegir el punto menos malo).
    pub fn overlap_count(&self, rect: Rect) -> usize {
        self.rects
            .iter()
            .filter(|other| overlaps(**other, rect))
            .count()
    }

    /// `true` si hay aristas registradas (hay una selección con vecindario dibujado).
    pub fn has_segments(&self) -> bool {
        !self.segments.is_empty()
    }

    /// Coloca un rótulo solo donde no pise otro rótulo **ni cruce ninguna arista**: los cuatro
    /// lados y las cuatro diagonales, separándose del astro un poco más en cada vuelta (más
    /// con `wide`). Nunca recorta ni fuerza: `None` si no hay hueco limpio (el nombre se ve
    /// entonces en hover, foco y en la columna).
    pub fn place_clear(
        &mut self,
        anchor: (f64, f64),
        gap: f64,
        w: f64,
        h: f64,
        wide: bool,
    ) -> Option<Rect> {
        let reach: &[f64] = if wide {
            &[0.0, 8.0, 16.0, 26.0, 36.0]
        } else {
            &[0.0, 8.0]
        };
        let chosen = reach.iter().find_map(|extra| {
            let g = gap + extra;
            let d = g * 0.72;
            let (x, y) = anchor;
            let corners = [
                Rect {
                    x0: x + d,
                    y0: y - d - h,
                    x1: x + d + w,
                    y1: y - d,
                },
                Rect {
                    x0: x - d - w,
                    y0: y - d - h,
                    x1: x - d,
                    y1: y - d,
                },
                Rect {
                    x0: x + d,
                    y0: y + d,
                    x1: x + d + w,
                    y1: y + d + h,
                },
                Rect {
                    x0: x - d - w,
                    y0: y + d,
                    x1: x - d,
                    y1: y + d + h,
                },
            ];
            Side::ALL
                .map(|side| label_rect(anchor, g, w, h, side))
                .into_iter()
                .chain(corners)
                .find(|rect| {
                    self.inside(*rect)
                        && self.is_free(*rect)
                        && !self.crosses_segment(rect.expand(1.0, 1.0), None)
                })
        })?;
        self.reserve(chosen);
        Some(chosen)
    }

    /// Coloca un rótulo de `w`×`h` junto a un astro: prueba derecha, izquierda, arriba y
    /// abajo enteros dentro del lienzo; luego esas mismas posiciones metidas en el lienzo; y
    /// solo si nada cabe y `force`, la primera metida en el lienzo aunque pise otra. Devuelve
    /// el rectángulo reservado o `None` si el rótulo debe ocultarse.
    pub fn place_label(
        &mut self,
        anchor: (f64, f64),
        gap: f64,
        w: f64,
        h: f64,
        force: bool,
    ) -> Option<Rect> {
        let candidates = Side::ALL.map(|side| label_rect(anchor, gap, w, h, side));
        // Primero un lado que tampoco cruce ninguna arista (los rótulos del foco pueden
        // separarse un poco más de su astro para lograrlo); después, cualquiera libre.
        let reach: &[f64] = if force { &[0.0, 8.0, 16.0] } else { &[0.0] };
        let clear = |rect: &Rect| {
            self.inside(*rect) && self.is_free(*rect) && !self.crosses_segment(*rect, None)
        };
        // Los del foco también prueban las cuatro diagonales antes de cruzar una arista.
        let diagonals = |extra: f64| {
            let (x, y, d) = (anchor.0, anchor.1, (gap + extra) * 0.72);
            [
                Rect {
                    x0: x + d,
                    y0: y - d - h,
                    x1: x + d + w,
                    y1: y - d,
                },
                Rect {
                    x0: x - d - w,
                    y0: y - d - h,
                    x1: x - d,
                    y1: y - d,
                },
                Rect {
                    x0: x + d,
                    y0: y + d,
                    x1: x + d + w,
                    y1: y + d + h,
                },
                Rect {
                    x0: x - d - w,
                    y0: y + d,
                    x1: x - d,
                    y1: y + d + h,
                },
            ]
        };
        let chosen = reach
            .iter()
            .find_map(|extra| {
                let sides = Side::ALL.map(|side| label_rect(anchor, gap + extra, w, h, side));
                let corners = if force {
                    diagonals(*extra).to_vec()
                } else {
                    Vec::new()
                };
                sides.into_iter().chain(corners).find(clear)
            })
            .or_else(|| {
                candidates
                    .iter()
                    .copied()
                    .find(|rect| self.inside(*rect) && self.is_free(*rect))
            })
            .or_else(|| {
                candidates
                    .iter()
                    .map(|rect| self.clamp(*rect))
                    .find(|rect| self.is_free(*rect))
            })
            .or_else(|| force.then(|| self.clamp(candidates[0])))?;
        self.reserve(chosen);
        Some(chosen)
    }
}

/// Coloca la etiqueta de cardinalidad (`half_w`×`half_h` de semitamaño) de la arista `edge`
/// **centrada sobre su propio tramo** `start → end`: solo se desliza a lo largo de la línea
/// (`t` en [0,15, 0,85]), nunca en perpendicular. Prefiere un punto que no pise otro rótulo ni
/// cruce otra arista; luego uno que no pise rótulos; y si el tramo está lleno, el punto del
/// tramo con menos choques (mejor tocar otro rótulo que separarse de su arista). `None` solo
/// si ningún punto del tramo cae dentro del lienzo.
pub fn place_on_segment(
    grid: &mut LabelGrid,
    start: (f64, f64),
    end: (f64, f64),
    t: f64,
    half_w: f64,
    half_h: f64,
    edge: Option<usize>,
) -> Option<Rect> {
    const SLIDES: [f64; 15] = [
        0.0, -0.05, 0.05, -0.1, 0.1, -0.15, 0.15, -0.2, 0.2, -0.25, 0.25, -0.3, 0.3, -0.35, 0.35,
    ];
    let candidates: Vec<Rect> = SLIDES
        .iter()
        .map(|slide| {
            let at = (t + slide).clamp(0.15, 0.85);
            Rect::around(
                start.0 + (end.0 - start.0) * at,
                start.1 + (end.1 - start.1) * at,
                half_w,
                half_h,
            )
        })
        .filter(|rect| grid.inside(*rect))
        .collect();
    let fits = |rect: &Rect| grid.is_free(rect.expand(4.0, 4.0));
    let clear = |rect: &Rect| fits(rect) && !grid.crosses_segment(rect.expand(1.0, 1.0), edge);
    let chosen = candidates
        .iter()
        .copied()
        .find(clear)
        .or_else(|| candidates.iter().copied().find(fits))
        .or_else(|| {
            candidates
                .iter()
                .copied()
                .min_by_key(|rect| grid.overlap_count(rect.expand(2.0, 2.0)))
        })?;
    grid.reserve(chosen);
    Some(chosen)
}

/// Distancia de un punto a un segmento.
pub fn point_segment_distance(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 <= f64::EPSILON {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
    };
    (p.0 - (a.0 + dx * t)).hypot(p.1 - (a.1 + dy * t))
}

/// `true` si el segmento `a → b` toca el rectángulo (recorte de Liang–Barsky).
pub fn segment_hits_rect(a: (f64, f64), b: (f64, f64), rect: Rect) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [
        (-dx, a.0 - rect.x0),
        (dx, rect.x1 - a.0),
        (-dy, a.1 - rect.y0),
        (dy, rect.y1 - a.1),
    ] {
        if p.abs() < 1e-12 {
            if q < 0.0 {
                return false;
            }
            continue;
        }
        let r = q / p;
        if p < 0.0 {
            t0 = t0.max(r);
        } else {
            t1 = t1.min(r);
        }
        if t0 > t1 {
            return false;
        }
    }
    true
}

/// Solape estricto: dos rótulos que solo se tocan no chocan.
fn overlaps(a: Rect, b: Rect) -> bool {
    a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
}

/// Ancho estimado de un rótulo en la sans de UI a peso 600 (sin medir en el DOM).
pub fn label_width(name: &str, font_px: f64) -> f64 {
    name.chars().count() as f64 * font_px * 0.56
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_collide_exactly_not_by_coarse_cells() {
        let mut grid = LabelGrid::new(400.0, 200.0);
        assert!(grid.place(
            Rect {
                x0: 10.0,
                y0: 10.0,
                x1: 60.0,
                y1: 22.0
            },
            false
        ));
        // Mismo renglón, justo a continuación: antes la celda gruesa lo ocultaba.
        assert!(grid.place(
            Rect {
                x0: 61.0,
                y0: 10.0,
                x1: 90.0,
                y1: 22.0
            },
            false
        ));
        assert!(!grid.place(
            Rect {
                x0: 50.0,
                y0: 15.0,
                x1: 70.0,
                y1: 27.0
            },
            false
        ));
        assert!(grid.is_free(Rect {
            x0: 10.0,
            y0: 23.0,
            x1: 60.0,
            y1: 35.0
        }));
    }

    #[test]
    fn a_label_tries_right_left_above_and_below_before_hiding() {
        let mut grid = LabelGrid::new(400.0, 300.0);
        let star = (200.0, 150.0);
        let right = grid
            .place_label(star, 10.0, 80.0, 14.0, false)
            .expect("derecha");
        assert_eq!(right, label_rect(star, 10.0, 80.0, 14.0, Side::Right));
        let left = grid
            .place_label(star, 10.0, 80.0, 14.0, false)
            .expect("izquierda");
        assert_eq!(left, label_rect(star, 10.0, 80.0, 14.0, Side::Left));
        let above = grid
            .place_label(star, 10.0, 80.0, 14.0, false)
            .expect("arriba");
        assert_eq!(above, label_rect(star, 10.0, 80.0, 14.0, Side::Above));
        let below = grid
            .place_label(star, 10.0, 80.0, 14.0, false)
            .expect("abajo");
        assert_eq!(below, label_rect(star, 10.0, 80.0, 14.0, Side::Below));
        // Sin sitio: se oculta salvo que sea del foco, que se pinta igualmente.
        assert_eq!(grid.place_label(star, 10.0, 80.0, 14.0, false), None);
        assert!(grid.place_label(star, 10.0, 80.0, 14.0, true).is_some());
    }

    #[test]
    fn labels_at_the_edge_move_inside_the_viewport_instead_of_clipping() {
        let mut grid = LabelGrid::new(400.0, 300.0);
        // Astro pegado al borde derecho: el rótulo pasa a la izquierda, entero.
        let rect = grid
            .place_label((390.0, 100.0), 6.0, 120.0, 14.0, false)
            .expect("cabe a la izquierda");
        assert!(grid.inside(rect), "{rect:?}");
        assert!(rect.x1 <= 390.0);
        // Rótulo más ancho que cualquier lado: se desplaza dentro, nunca se corta.
        let mut grid = LabelGrid::new(200.0, 100.0);
        let rect = grid
            .place_label((100.0, 50.0), 6.0, 150.0, 14.0, true)
            .expect("forzado");
        assert!(rect.x0 >= 0.0 && rect.x1 <= 200.0, "{rect:?}");
        assert!(rect.y0 >= 0.0 && rect.y1 <= 100.0, "{rect:?}");
    }

    #[test]
    fn cardinality_slides_along_its_line_instead_of_covering_a_name() {
        let mut grid = LabelGrid::new(400.0, 300.0);
        let (start, end) = ((40.0, 100.0), (360.0, 100.0));
        // Un nombre ocupa el centro del tramo: la etiqueta se desliza, no se pone encima.
        let name = Rect::around(200.0, 100.0, 40.0, 8.0);
        grid.reserve(name);
        let rect =
            place_on_segment(&mut grid, start, end, 0.5, 17.0, 9.0, None).expect("se desliza");
        assert!(!rect.intersects(name), "{rect:?}");
        assert!(
            (rect.center().1 - 100.0).abs() < 1e-9,
            "sigue sobre la línea"
        );
        // Tramo totalmente ocupado: igualmente sobre su línea (mejor tocar que separarse).
        grid.reserve(Rect {
            x0: 0.0,
            y0: 40.0,
            x1: 400.0,
            y1: 160.0,
        });
        let rect = place_on_segment(&mut grid, start, end, 0.5, 17.0, 9.0, None)
            .expect("siempre sobre su arista");
        assert!(point_segment_distance(rect.center(), start, end) < 1.0);
    }

    #[test]
    fn segments_and_rectangles_intersect_exactly() {
        let rect = Rect::around(50.0, 50.0, 10.0, 10.0);
        assert!(segment_hits_rect((0.0, 50.0), (100.0, 50.0), rect));
        assert!(
            segment_hits_rect((45.0, 45.0), (48.0, 48.0), rect),
            "dentro"
        );
        assert!(!segment_hits_rect((0.0, 0.0), (100.0, 10.0), rect));
        assert!(!segment_hits_rect((0.0, 100.0), (100.0, 100.0), rect));
        assert!(segment_hits_rect((40.0, 0.0), (40.0, 100.0), rect), "borde");
    }

    /// Las demás aristas son obstáculos: la cardinalidad se desliza fuera de un cruce y, si
    /// todo su tramo está cruzado, se aparta en perpendicular sin pisar la otra línea.
    #[test]
    fn cardinality_chips_avoid_other_edges_and_each_other() {
        let mut grid = LabelGrid::new(400.0, 300.0);
        let (start, end) = ((40.0, 150.0), (360.0, 150.0));
        // Una arista vertical cruza justo el centro del tramo.
        grid.add_segment((200.0, 0.0), (200.0, 300.0), 7);
        grid.add_segment(start, end, 1);
        let rect =
            place_on_segment(&mut grid, start, end, 0.5, 17.0, 9.0, Some(1)).expect("se desliza");
        assert!(!grid.crosses_segment(rect, Some(1)), "{rect:?}");
        assert!(
            (rect.center().1 - 150.0).abs() < 1e-9,
            "sigue sobre su línea"
        );

        // Tramo cruzado a lo largo por una arista casi paralela: no se separa de su línea.
        let mut grid = LabelGrid::new(400.0, 300.0);
        grid.add_segment((40.0, 152.0), (360.0, 152.0), 8);
        let rect = place_on_segment(&mut grid, start, end, 0.5, 17.0, 9.0, Some(1))
            .expect("se queda en su arista");
        assert!((rect.center().1 - 150.0).abs() < 1e-9, "{rect:?}");

        // Dos chips del mismo punto nunca se pisan.
        let mut grid = LabelGrid::new(400.0, 300.0);
        let a = place_on_segment(&mut grid, start, end, 0.5, 17.0, 9.0, Some(1)).expect("a");
        let b = place_on_segment(&mut grid, start, end, 0.5, 17.0, 9.0, Some(2)).expect("b");
        assert!(!a.intersects(b), "{a:?} {b:?}");
    }

    /// Los nombres prefieren un lado que no cruce ninguna arista.
    #[test]
    fn names_prefer_a_side_free_of_edges() {
        let mut grid = LabelGrid::new(400.0, 300.0);
        let star = (200.0, 150.0);
        // Arista que sale del astro hacia la derecha.
        grid.add_segment((206.0, 150.0), (390.0, 150.0), 3);
        let rect = grid
            .place_label(star, 6.0, 80.0, 14.0, true)
            .expect("hay sitio");
        assert!(!grid.crosses_segment(rect, None), "{rect:?}");
        assert_eq!(rect, label_rect(star, 6.0, 80.0, 14.0, Side::Left));
    }

    /// Regla 4: el centro de un chip de cardinalidad siempre está sobre su propia arista,
    /// con cualquier obstáculo (otras aristas, rótulos, chips) y en cualquier dirección.
    #[test]
    fn cardinality_chip_center_always_lies_on_its_own_edge() {
        let mut grid = LabelGrid::new(800.0, 600.0);
        let hub = (400.0, 300.0);
        // Abanico denso de aristas desde el mismo astro, con nombres reservados cerca.
        let ends: Vec<(f64, f64)> = (0..14)
            .map(|step| {
                let angle = f64::from(step) * 0.21 - 1.2;
                (hub.0 + 260.0 * angle.cos(), hub.1 + 260.0 * angle.sin())
            })
            .collect();
        for (index, end) in ends.iter().enumerate() {
            grid.add_segment(hub, *end, index);
            grid.reserve(Rect::around(end.0 + 40.0, end.1, 36.0, 8.0));
        }
        for (index, end) in ends.iter().enumerate() {
            let rect = place_on_segment(&mut grid, hub, *end, 0.5, 17.0, 9.0, Some(index))
                .expect("dentro del lienzo");
            let distance = point_segment_distance(rect.center(), hub, *end);
            assert!(distance < 1.0, "chip {index} a {distance} px de su arista");
        }
        assert!((point_segment_distance((5.0, 5.0), (0.0, 0.0), (10.0, 0.0)) - 5.0).abs() < 1e-9);
    }

    /// Regla del ERD con selección: un nombre que no sea el de la seleccionada nunca se pinta
    /// atravesado por una línea; si no hay hueco limpio, se omite.
    #[test]
    fn clear_labels_never_cross_an_edge_and_hide_otherwise() {
        let mut grid = LabelGrid::new(400.0, 300.0);
        let star = (200.0, 150.0);
        grid.add_segment((206.0, 150.0), (390.0, 150.0), 1);
        let rect = grid
            .place_clear(star, 6.0, 80.0, 14.0, false)
            .expect("hay un lado limpio");
        assert!(!grid.crosses_segment(rect, None), "{rect:?}");

        // Estrella cercada por aristas en todas direcciones: se omite.
        let mut grid = LabelGrid::new(400.0, 300.0);
        for (index, angle) in (0..24)
            .map(|step| f64::from(step) * std::f64::consts::TAU / 24.0)
            .enumerate()
        {
            grid.add_segment(
                star,
                (star.0 + 400.0 * angle.cos(), star.1 + 400.0 * angle.sin()),
                index,
            );
        }
        assert_eq!(grid.place_clear(star, 6.0, 80.0, 14.0, true), None);
    }

    #[test]
    fn obstacles_push_labels_to_another_side() {
        let mut grid = LabelGrid::new(400.0, 300.0);
        let star = (200.0, 150.0);
        grid.reserve(label_rect(star, 6.0, 80.0, 14.0, Side::Right));
        let rect = grid
            .place_label(star, 6.0, 80.0, 14.0, false)
            .expect("otro lado");
        assert_eq!(rect, label_rect(star, 6.0, 80.0, 14.0, Side::Left));
    }
}
