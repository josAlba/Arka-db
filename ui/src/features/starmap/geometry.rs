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
    used: Vec<bool>,
}

impl LabelGrid {
    pub fn new(width: f64, height: f64) -> Self {
        let (cell_w, cell_h) = (24.0, 14.0);
        let columns = (width / cell_w).ceil().max(1.0) as usize;
        let rows = (height / cell_h).ceil().max(1.0) as usize;
        Self {
            cell_w,
            cell_h,
            columns,
            rows,
            used: vec![false; columns * rows],
        }
    }

    fn span(&self, rect: Rect) -> Option<(usize, usize, usize, usize)> {
        if rect.x1 < 0.0 || rect.y1 < 0.0 {
            return None;
        }
        let c0 = (rect.x0.max(0.0) / self.cell_w) as usize;
        let r0 = (rect.y0.max(0.0) / self.cell_h) as usize;
        if c0 >= self.columns || r0 >= self.rows {
            return None;
        }
        let c1 = ((rect.x1 / self.cell_w) as usize).min(self.columns - 1);
        let r1 = ((rect.y1 / self.cell_h) as usize).min(self.rows - 1);
        Some((c0, r0, c1, r1))
    }

    /// Reserva el rectángulo si está libre. `force` lo reserva siempre (foco).
    pub fn place(&mut self, rect: Rect, force: bool) -> bool {
        let Some((c0, r0, c1, r1)) = self.span(rect) else {
            return force;
        };
        if !force {
            for row in r0..=r1 {
                for column in c0..=c1 {
                    if self.used[row * self.columns + column] {
                        return false;
                    }
                }
            }
        }
        for row in r0..=r1 {
            for column in c0..=c1 {
                self.used[row * self.columns + column] = true;
            }
        }
        true
    }
}

/// Ancho estimado de un rótulo en la sans de UI a peso 600 (sin medir en el DOM).
pub fn label_width(name: &str, font_px: f64) -> f64 {
    name.chars().count() as f64 * font_px * 0.56
}
