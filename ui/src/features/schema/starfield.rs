// SPDX-License-Identifier: GPL-3.0-or-later

//! Placa estelar del ERD (F-04, #72, #75): lógica pura de cámara, layout, magnitudes,
//! culling, foco y navegación por teclado.
//!
//! Nada de DOM aquí: el lienzo (`star_canvas`) y la columna de tablas solo leen estas
//! estructuras. Todo lo que depende del tamaño del grafo se precalcula una vez
//! (`StarIndex::build`): adyacencia, rejilla espacial, orden de prioridad y nombre → índice.
//! Por selección solo se recorre el vecindario (O(grado)) y se escribe el foco de cada tabla
//! una vez (O(n)); por fotograma solo se visitan las celdas del viewport.

use std::collections::HashMap;

use arka_db_contract::catalog::TableKindDto;
use arka_db_contract::schema::{CardinalityDto, SchemaGraphDto};

use crate::features::schema::relations::Focus;
use crate::features::starmap::geometry::SpatialGrid;
pub use crate::features::starmap::geometry::{
    ease_out, grid_step, label_width, star_radius, Camera, LabelGrid, Rect, MAX_SCALE, MIN_SCALE,
};
use crate::features::tree::model::format_size;
use crate::i18n::{t, tf};

/// Umbrales de nivel de detalle (LOD).
const NAMES_FROM: f64 = 0.3;
const CARDS_FROM: f64 = 0.85;

/* Magnitudes ------------------------------------------------------------- */

/// Qué mide la magnitud. El contrato informa bytes en disco cuando el motor lo sabe; si
/// ninguna tabla trae tamaño, la magnitud se deriva del número de columnas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    Size,
    Columns,
}

impl Basis {
    pub fn of(graph: &SchemaGraphDto) -> Self {
        if graph
            .nodes
            .iter()
            .any(|node| node.table.size_bytes.is_some())
        {
            Self::Size
        } else {
            Self::Columns
        }
    }

    /// Rótulo de cada magnitud (0 = más brillante) para la leyenda.
    pub fn legend(self) -> [&'static str; 6] {
        match self {
            Self::Size => [
                "≥ 1 GB",
                "≥ 100 MB",
                "≥ 10 MB",
                "≥ 1 MB",
                "≥ 64 KB",
                "< 64 KB",
            ],
            Self::Columns => [
                t("erd.legend.col40"),
                t("erd.legend.col24"),
                t("erd.legend.col14"),
                t("erd.legend.col8"),
                t("erd.legend.col4"),
                t("erd.legend.col_less4"),
            ],
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Size => t("erd.legend.title_size"),
            Self::Columns => t("erd.legend.title_columns"),
        }
    }
}

/// Magnitud estelar 0..=5 (0 la más brillante) en rampa logarítmica fija.
pub fn magnitude(basis: Basis, size_bytes: Option<u64>, columns: usize) -> u8 {
    match basis {
        Basis::Size => {
            let Some(bytes) = size_bytes else {
                return 5;
            };
            const STEPS: [u64; 5] = [1 << 30, 100 << 20, 10 << 20, 1 << 20, 64 << 10];
            STEPS
                .iter()
                .position(|step| bytes >= *step)
                .map_or(5, |index| index as u8)
        }
        Basis::Columns => {
            const STEPS: [usize; 5] = [40, 24, 14, 8, 4];
            STEPS
                .iter()
                .position(|step| columns >= *step)
                .map_or(5, |index| index as u8)
        }
    }
}

/// Texto aproximado del volumen para la columna de tablas.
pub fn volume_label(basis: Basis, size_bytes: Option<u64>, columns: usize) -> String {
    match (basis, size_bytes) {
        (Basis::Size, Some(bytes)) => format_size(bytes),
        _ => tf("erd.columns_short", &[("count", &columns.to_string())]),
    }
}

/* LOD -------------------------------------------------------------------- */

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lod {
    /// Solo astros; nombres de los más brillantes y del foco.
    Stars,
    /// Astros con nombre.
    Names,
    /// Fichas de tabla con columnas.
    Cards,
}

pub fn lod(scale: f64) -> Lod {
    if scale >= CARDS_FROM {
        Lod::Cards
    } else if scale >= NAMES_FROM {
        Lod::Names
    } else {
        Lod::Stars
    }
}

/// Si un astro lleva nombre a este nivel de detalle.
pub fn shows_name(lod: Lod, magnitude: u8, focus: Focus) -> bool {
    match focus {
        Focus::Selected | Focus::Related => true,
        Focus::Unrelated => lod != Lod::Stars && magnitude <= 2,
        Focus::Neutral => match lod {
            Lod::Stars => magnitude <= 1,
            Lod::Names | Lod::Cards => true,
        },
    }
}

/* Layout ----------------------------------------------------------------- */

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// Posiciones del núcleo (ELK determinista).
    Chart,
    /// Rejilla por magnitud: las más grandes arriba a la izquierda.
    Grid,
    /// Anillos por grado: las tablas más conectadas en el centro.
    Radial,
}

impl Layout {
    pub const ALL: [Self; 3] = [Self::Chart, Self::Grid, Self::Radial];

    pub fn label(self) -> &'static str {
        match self {
            Self::Chart => t("erd.layout.chart"),
            Self::Grid => t("erd.layout.grid"),
            Self::Radial => t("erd.layout.radial"),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Chart => "chart",
            Self::Grid => "grid",
            Self::Radial => "radial",
        }
    }

    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|layout| layout.key() == key)
            .unwrap_or(Self::Chart)
    }
}

/// Tamaño de ficha que reserva cada celda en los layouts sintéticos.
const CELL_W: f64 = 300.0;
const CELL_H: f64 = 240.0;

/// Centro de cada tabla en el mundo para el layout pedido.
pub fn layout_positions(
    graph: &SchemaGraphDto,
    layout: Layout,
    magnitudes: &[u8],
    degrees: &[usize],
) -> Vec<(f64, f64)> {
    let count = graph.nodes.len();
    match layout {
        Layout::Chart => graph
            .nodes
            .iter()
            .map(|node| (node.x + node.width / 2.0, node.y + node.height / 2.0))
            .collect(),
        Layout::Grid => {
            let mut order: Vec<usize> = (0..count).collect();
            order.sort_by(|a, b| {
                magnitudes[*a]
                    .cmp(&magnitudes[*b])
                    .then_with(|| graph.nodes[*a].table.name.cmp(&graph.nodes[*b].table.name))
            });
            let columns = ((count as f64 * 1.6).sqrt().ceil() as usize).max(1);
            let mut out = vec![(0.0, 0.0); count];
            for (slot, index) in order.into_iter().enumerate() {
                let column = slot % columns;
                let row = slot / columns;
                out[index] = (
                    column as f64 * CELL_W + CELL_W / 2.0,
                    row as f64 * CELL_H + CELL_H / 2.0,
                );
            }
            out
        }
        Layout::Radial => {
            let mut order: Vec<usize> = (0..count).collect();
            order.sort_by(|a, b| {
                degrees[*b]
                    .cmp(&degrees[*a])
                    .then_with(|| magnitudes[*a].cmp(&magnitudes[*b]))
                    .then_with(|| graph.nodes[*a].table.name.cmp(&graph.nodes[*b].table.name))
            });
            let mut out = vec![(0.0, 0.0); count];
            let mut placed = 0;
            let mut ring = 0usize;
            while placed < count {
                if ring == 0 {
                    out[order[0]] = (0.0, 0.0);
                    placed = 1;
                    ring = 1;
                    continue;
                }
                let radius = ring as f64 * CELL_H;
                let capacity = ((std::f64::consts::TAU * radius / CELL_W).floor() as usize).max(6);
                let in_ring = capacity.min(count - placed);
                let offset = ring as f64 * 0.5;
                for slot in 0..in_ring {
                    let angle = std::f64::consts::TAU * (slot as f64 + offset) / in_ring as f64;
                    out[order[placed + slot]] = (radius * angle.cos(), radius * angle.sin());
                }
                placed += in_ring;
                ring += 1;
            }
            out
        }
    }
}

/* Índice ----------------------------------------------------------------- */

/// Un astro: posición en el mundo, ficha (para LOD alto) y magnitud.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Star {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub magnitude: u8,
    pub view: bool,
}

impl Star {
    pub fn card(self) -> Rect {
        Rect::around(self.x, self.y, self.w / 2.0, self.h / 2.0)
    }
}

/// Estructuras precalculadas una vez por grafo y layout.
#[derive(Debug, Clone)]
pub struct StarIndex {
    pub stars: Vec<Star>,
    /// Vecinos de cada tabla: `(otra tabla, índice de arista)`.
    pub adjacency: Vec<Vec<(usize, usize)>>,
    /// Orden de dibujo de nombres: brillantes primero, luego más conectadas.
    pub priority: Vec<usize>,
    /// Orden de la columna: esquema y nombre.
    pub alphabetical: Vec<usize>,
    pub bounds: Rect,
    pub basis: Basis,
    /// Media ficha más grande, para ampliar el culling cuando se dibujan fichas.
    pub max_half: (f64, f64),
    by_name: HashMap<(String, String), usize>,
    grid: SpatialGrid,
}

impl StarIndex {
    pub fn build(graph: &SchemaGraphDto, layout: Layout) -> Self {
        let count = graph.nodes.len();
        let basis = Basis::of(graph);
        let mut adjacency = vec![Vec::new(); count];
        for (edge_index, edge) in graph.edges.iter().enumerate() {
            if edge.from >= count || edge.to >= count {
                continue;
            }
            adjacency[edge.from].push((edge.to, edge_index));
            if edge.to != edge.from {
                adjacency[edge.to].push((edge.from, edge_index));
            }
        }
        let degrees: Vec<usize> = adjacency.iter().map(Vec::len).collect();
        let magnitudes: Vec<u8> = graph
            .nodes
            .iter()
            .map(|node| magnitude(basis, node.table.size_bytes, node.table.columns.len()))
            .collect();
        let positions = layout_positions(graph, layout, &magnitudes, &degrees);
        let stars: Vec<Star> = graph
            .nodes
            .iter()
            .zip(positions)
            .zip(&magnitudes)
            .map(|((node, (x, y)), magnitude)| Star {
                x,
                y,
                w: node.width.max(120.0),
                h: node.height.max(48.0),
                magnitude: *magnitude,
                view: node.table.kind == TableKindDto::View,
            })
            .collect();

        let bounds = stars
            .iter()
            .map(|star| star.card())
            .reduce(Rect::union)
            .unwrap_or(Rect::EMPTY);
        let max_half = stars.iter().fold((0.0f64, 0.0f64), |(w, h), star| {
            (w.max(star.w / 2.0), h.max(star.h / 2.0))
        });

        let mut priority: Vec<usize> = (0..count).collect();
        priority.sort_by(|a, b| {
            magnitudes[*a]
                .cmp(&magnitudes[*b])
                .then_with(|| degrees[*b].cmp(&degrees[*a]))
        });
        let mut alphabetical: Vec<usize> = (0..count).collect();
        alphabetical.sort_by(|a, b| {
            let (left, right) = (&graph.nodes[*a], &graph.nodes[*b]);
            left.schema.cmp(&right.schema).then_with(|| {
                left.table
                    .name
                    .to_lowercase()
                    .cmp(&right.table.name.to_lowercase())
            })
        });
        let by_name = graph
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| ((node.schema.clone(), node.table.name.clone()), index))
            .collect();
        let grid = SpatialGrid::build(stars.iter().map(|star| (star.x, star.y)), bounds);

        Self {
            stars,
            adjacency,
            priority,
            alphabetical,
            bounds,
            basis,
            max_half,
            by_name,
            grid,
        }
    }

    pub fn len(&self) -> usize {
        self.stars.len()
    }

    pub fn is_empty(&self) -> bool {
        self.stars.is_empty()
    }

    pub fn position(&self, schema: &str, table: &str) -> Option<usize> {
        self.by_name
            .get(&(schema.to_owned(), table.to_owned()))
            .copied()
    }

    /// Tablas cuyo centro cae en `rect` (ampliado por el llamador si dibuja fichas).
    pub fn query(&self, rect: Rect, out: &mut Vec<usize>) {
        out.clear();
        if self.is_empty() {
            return;
        }
        self.grid.query(rect, out);
        out.retain(|index| {
            let star = self.stars[*index];
            rect.contains(star.x, star.y)
        });
    }

    /// Tabla bajo el punto del mundo: la ficha que lo contiene o el astro más cercano dentro
    /// de `radius` (unidades de mundo).
    pub fn hit(&self, wx: f64, wy: f64, radius: f64, cards: bool) -> Option<usize> {
        let mut candidates = Vec::new();
        let reach = if cards {
            self.max_half
        } else {
            (radius, radius)
        };
        self.query(Rect::around(wx, wy, reach.0, reach.1), &mut candidates);
        if cards {
            return candidates
                .into_iter()
                .find(|index| self.stars[*index].card().contains(wx, wy));
        }
        candidates
            .into_iter()
            .map(|index| {
                let star = self.stars[index];
                (index, (star.x - wx).hypot(star.y - wy))
            })
            .filter(|(_, distance)| *distance <= radius)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(index, _)| index)
    }
}

/* Foco ------------------------------------------------------------------- */

/// Foco de todas las tablas para una selección; se calcula una vez por cambio.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FocusMap {
    pub selected: Option<usize>,
    /// Vecinos directos, sin repetir, en el orden de las aristas.
    pub related: Vec<usize>,
    /// Aristas del vecindario (las únicas que se dibujan con selección).
    pub edges: Vec<usize>,
    states: Vec<Focus>,
}

impl FocusMap {
    pub fn compute(index: &StarIndex, selected: Option<usize>) -> Self {
        let Some(selected) = selected.filter(|selected| *selected < index.len()) else {
            return Self::default();
        };
        let mut states = vec![Focus::Unrelated; index.len()];
        let mut related = Vec::new();
        let mut edges = Vec::new();
        for (other, edge) in &index.adjacency[selected] {
            edges.push(*edge);
            if *other != selected && states[*other] != Focus::Related {
                states[*other] = Focus::Related;
                related.push(*other);
            }
        }
        states[selected] = Focus::Selected;
        Self {
            selected: Some(selected),
            related,
            edges,
            states,
        }
    }

    pub fn of(&self, index: usize) -> Focus {
        if self.selected.is_none() {
            return Focus::Neutral;
        }
        self.states.get(index).copied().unwrap_or(Focus::Unrelated)
    }
}

/// Rectángulo que abarca la selección y su vecindario (centros de los astros).
pub fn neighbourhood_rect(index: &StarIndex, focus: &FocusMap) -> Option<Rect> {
    let selected = focus.selected?;
    let star = index.stars.get(selected)?;
    Some(
        focus
            .related
            .iter()
            .filter_map(|table| index.stars.get(*table))
            .fold(Rect::around(star.x, star.y, 0.0, 0.0), |rect, other| {
                rect.union(Rect::around(other.x, other.y, 0.0, 0.0))
            }),
    )
}

/// Cámara para enfocar el vecindario `target` de la tabla en `anchor`: `None` si ya se ve
/// entero con margen (no se mueve la vista sin necesidad). Si no cabe ni al 12 % (los nombres
/// del foco se dibujan a cualquier zoom), se centra la seleccionada: nunca queda fuera.
pub fn focus_camera(
    current: Camera,
    target: Rect,
    anchor: (f64, f64),
    width: f64,
    height: f64,
) -> Option<Camera> {
    let margin = 72.0 / current.scale;
    let view = current.view_rect(width, height).expand(-margin, -margin);
    let inside = view.contains(target.x0, target.y0) && view.contains(target.x1, target.y1);
    if inside && current.scale >= FOCUS_MIN_SCALE {
        return None;
    }
    let camera = Camera::fit(target.expand(160.0, 120.0), width, height);
    if camera.scale < FOCUS_MIN_SCALE {
        let zoomed = Camera {
            scale: FOCUS_MIN_SCALE,
            ..camera
        };
        return Some(zoomed.centered_on(anchor.0, anchor.1, width, height, FOCUS_MIN_SCALE));
    }
    Some(camera)
}

/// Cámara al abrir: toda la placa si se lee; si no, la zona más conectada con los nombres
/// legibles. «Ajustar» sigue encuadrando todas las tablas.
pub fn initial_camera(index: &StarIndex, width: f64, height: f64) -> Camera {
    let all = Camera::fit(index.bounds, width, height);
    if all.scale >= NAMES_FROM {
        return all;
    }
    // A igualdad de relaciones, la primera: el encuadre no cambia entre aperturas.
    let hub = (0..index.len())
        .max_by_key(|table| (index.adjacency[*table].len(), std::cmp::Reverse(*table)));
    let Some(star) = hub.and_then(|table| index.stars.get(table)) else {
        return all;
    };
    // Sin bandas vacías: el centro se acerca al interior de la placa cuando cabe.
    let clamp = |value: f64, low: f64, high: f64, half: f64| {
        if high - low <= 2.0 * half {
            (low + high) / 2.0
        } else {
            value.clamp(low + half, high - half)
        }
    };
    let bounds = index.bounds.expand(48.0, 48.0);
    let x = clamp(star.x, bounds.x0, bounds.x1, width / 2.0 / NAMES_FROM);
    let y = clamp(star.y, bounds.y0, bounds.y1, height / 2.0 / NAMES_FROM);
    all.centered_on(x, y, width, height, NAMES_FROM)
}

/// Zoom mínimo al enfocar una selección.
const FOCUS_MIN_SCALE: f64 = 0.12;

/* Filtros ---------------------------------------------------------------- */

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindFilter {
    All,
    Tables,
    Views,
}

impl KindFilter {
    pub const ALL: [Self; 3] = [Self::All, Self::Tables, Self::Views];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => t("erd.kind.all"),
            Self::Tables => t("erd.kind.tables"),
            Self::Views => t("erd.kind.views"),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Tables => "tables",
            Self::Views => "views",
        }
    }

    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|filter| filter.key() == key)
            .unwrap_or(Self::All)
    }

    fn accepts(self, view: bool) -> bool {
        match self {
            Self::All => true,
            Self::Tables => !view,
            Self::Views => view,
        }
    }
}

/// Qué tablas se dibujan. Aislar deja solo la selección y su vecindario.
pub fn visible_mask(
    index: &StarIndex,
    kind: KindFilter,
    isolate: bool,
    focus: &FocusMap,
) -> Vec<bool> {
    (0..index.len())
        .map(|table| {
            let isolated = !isolate
                || focus.selected.is_none()
                || matches!(focus.of(table), Focus::Selected | Focus::Related);
            // La selección siempre se ve aunque el filtro de tipo la excluya.
            isolated
                && (kind.accepts(index.stars[table].view) || focus.of(table) == Focus::Selected)
        })
        .collect()
}

/// Orden de la columna: alfabético, filtrado por máscara y búsqueda (sin distinguir
/// mayúsculas).
pub fn list_order(index: &StarIndex, names: &[&str], mask: &[bool], search: &str) -> Vec<usize> {
    let needle = search.trim().to_lowercase();
    index
        .alphabetical
        .iter()
        .copied()
        .filter(|table| mask.get(*table).copied().unwrap_or(false))
        .filter(|table| needle.is_empty() || names[*table].to_lowercase().contains(&needle))
        .collect()
}

/* Navegación por teclado -------------------------------------------------- */

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl Direction {
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "ArrowUp" => Some(Self::Up),
            "ArrowDown" => Some(Self::Down),
            "ArrowLeft" => Some(Self::Left),
            "ArrowRight" => Some(Self::Right),
            _ => None,
        }
    }

    fn vector(self) -> (f64, f64) {
        match self {
            Self::Up => (0.0, -1.0),
            Self::Down => (0.0, 1.0),
            Self::Left => (-1.0, 0.0),
            Self::Right => (1.0, 0.0),
        }
    }
}

/// Tabla visible más cercana en una dirección: dentro de un cono de ±60° y penalizando el
/// desvío lateral. O(n) por pulsación.
pub fn step(index: &StarIndex, from: usize, direction: Direction, mask: &[bool]) -> Option<usize> {
    let origin = *index.stars.get(from)?;
    let (ux, uy) = direction.vector();
    index
        .stars
        .iter()
        .enumerate()
        .filter(|(table, _)| *table != from && mask.get(*table).copied().unwrap_or(false))
        .filter_map(|(table, star)| {
            let (dx, dy) = (star.x - origin.x, star.y - origin.y);
            let along = dx * ux + dy * uy;
            let across = (dx * uy - dy * ux).abs();
            // tan(60°) ≈ 1,73: fuera del cono no cuenta.
            (along > 0.0 && across <= along * 1.73).then_some((table, along + across * 2.0))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(table, _)| table)
}

/// Siguiente (o anterior) relacionada de la selección, en ciclo.
pub fn cycle_related(focus: &FocusMap, current: Option<usize>, forward: bool) -> Option<usize> {
    if focus.related.is_empty() {
        return None;
    }
    let count = focus.related.len();
    let position = current.and_then(|current| focus.related.iter().position(|t| *t == current));
    let next = match (position, forward) {
        (None, true) => 0,
        (None, false) => count - 1,
        (Some(position), true) => (position + 1) % count,
        (Some(position), false) => (position + count - 1) % count,
    };
    Some(focus.related[next])
}

/// Paso en el orden de la lista (flechas, Inicio/Fin, Re/Av Pág), acotado a sus extremos.
pub fn list_step(order: &[usize], current: Option<usize>, delta: isize) -> Option<usize> {
    if order.is_empty() {
        return None;
    }
    let last = order.len() as isize - 1;
    let position = current
        .and_then(|current| order.iter().position(|table| *table == current))
        .map_or(if delta >= 0 { -1 } else { last + 1 }, |position| {
            position as isize
        });
    let next = (position + delta).clamp(0, last);
    Some(order[next as usize])
}

/* Texto accesible -------------------------------------------------------- */

/// Descripción de una tabla para la región viva y los tooltips.
pub fn describe(
    graph: &SchemaGraphDto,
    index: &StarIndex,
    focus: &FocusMap,
    table: usize,
) -> String {
    let Some(node) = graph.nodes.get(table) else {
        return String::new();
    };
    let star = index.stars[table];
    let kind = if star.view {
        t("erd.describe.view")
    } else {
        t("erd.describe.table")
    };
    let state = match focus.of(table) {
        Focus::Selected => t("erd.describe.selected"),
        Focus::Related => t("erd.describe.related"),
        Focus::Unrelated | Focus::Neutral => "",
    };
    let relations = index.adjacency[table].len();
    let relations = match relations {
        0 => t("erd.relations.none").to_owned(),
        1 => t("erd.relations.one").to_owned(),
        count => tf("erd.relations.many", &[("count", &count.to_string())]),
    };
    tf(
        "erd.describe",
        &[
            ("name", &node.table.name),
            ("kind", kind),
            ("state", state),
            ("magnitude", &star.magnitude.to_string()),
            (
                "volume",
                &volume_label(index.basis, node.table.size_bytes, node.table.columns.len()),
            ),
            ("relations", &relations),
        ],
    )
}

/// Resumen de la selección con la cardinalidad de cada relación.
pub fn neighbourhood_summary(graph: &SchemaGraphDto, focus: &FocusMap) -> Option<String> {
    let selected = focus.selected?;
    let name = &graph.nodes.get(selected)?.table.name;
    let relations: Vec<String> = focus
        .edges
        .iter()
        .filter_map(|edge| {
            let edge = graph.edges.get(*edge)?;
            let other = if edge.from == selected {
                edge.to
            } else {
                edge.from
            };
            let other = &graph.nodes.get(other)?.table.name;
            Some(format!("{other} {}", edge.cardinality.label()))
        })
        .collect();
    Some(if relations.is_empty() {
        format!("{name} · {}", t("erd.relations.none"))
    } else {
        format!("{name} · {}", relations.join(" · "))
    })
}

/// La cardinalidad N:M se dibuja con trazo distinto, no solo con otro rótulo.
pub fn dash_pattern(cardinality: CardinalityDto) -> [f64; 2] {
    match cardinality {
        CardinalityDto::ManyToMany => [1.5, 5.0],
        CardinalityDto::OneToOne | CardinalityDto::OneToMany => [6.0, 4.0],
    }
}

/// Recorta un segmento para que empiece y acabe en el borde de los astros. `None` si se
/// solapan.
pub fn trim_segment(
    a: (f64, f64),
    b: (f64, f64),
    radius_a: f64,
    radius_b: f64,
) -> Option<((f64, f64), (f64, f64))> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx.hypot(dy);
    if length <= radius_a + radius_b {
        return None;
    }
    let (ux, uy) = (dx / length, dy / length);
    Some((
        (a.0 + ux * radius_a, a.1 + uy * radius_a),
        (b.0 - ux * radius_b, b.1 - uy * radius_b),
    ))
}

#[cfg(test)]
mod tests {
    use arka_db_contract::schema::{GraphEdgeDto, GraphNodeDto};

    use super::*;
    use crate::features::fixtures::table;

    fn node(name: &str, x: f64, y: f64, columns: usize, size: Option<u64>) -> GraphNodeDto {
        let names: Vec<String> = (0..columns).map(|i| format!("c{i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut table = table(name, &refs, &[], &[]);
        table.size_bytes = size;
        GraphNodeDto {
            schema: "main".to_owned(),
            table,
            x,
            y,
            width: 200.0,
            height: 100.0,
        }
    }

    fn edge(from: usize, to: usize, cardinality: CardinalityDto) -> GraphEdgeDto {
        GraphEdgeDto {
            from,
            to,
            cardinality,
            label: format!("t{to}.id → t{from}.id"),
        }
    }

    /// customers(0) ─1:N→ orders(1) ─1:N→ items(2); tags(3) N:M items; lone(4) aparte.
    fn graph() -> SchemaGraphDto {
        SchemaGraphDto {
            connection: "pg".to_owned(),
            database: "shop".to_owned(),
            nodes: vec![
                node("customers", 0.0, 0.0, 6, Some(2 << 30)),
                node("orders", 400.0, 0.0, 9, Some(50 << 20)),
                node("items", 800.0, 0.0, 5, Some(2 << 20)),
                node("tags", 800.0, 400.0, 2, Some(1_000)),
                node("lone", 0.0, 800.0, 3, None),
            ],
            edges: vec![
                edge(0, 1, CardinalityDto::OneToMany),
                edge(1, 2, CardinalityDto::OneToMany),
                edge(3, 2, CardinalityDto::ManyToMany),
            ],
            width: 1000.0,
            height: 900.0,
        }
    }

    /// Grafo sintético de `n` tablas en rejilla con aristas en cadena (rendimiento).
    fn big(n: usize, edges_per_node: usize) -> SchemaGraphDto {
        let side = (n as f64).sqrt().ceil() as usize;
        let nodes = (0..n)
            .map(|i| {
                node(
                    &format!("t{i}"),
                    (i % side) as f64 * 300.0,
                    (i / side) as f64 * 200.0,
                    1 + i % 30,
                    Some((i as u64 + 1) * 4096),
                )
            })
            .collect();
        let edges = (0..n)
            .flat_map(|i| {
                (1..=edges_per_node)
                    .map(move |k| edge(i, (i * 7 + k * 13) % n, CardinalityDto::OneToMany))
            })
            .collect();
        SchemaGraphDto {
            connection: "pg".to_owned(),
            database: "big".to_owned(),
            nodes,
            edges,
            width: side as f64 * 300.0,
            height: side as f64 * 200.0,
        }
    }

    #[test]
    fn f_04_magnitude_follows_a_fixed_log_ramp() {
        assert_eq!(magnitude(Basis::Size, Some(2 << 30), 1), 0);
        assert_eq!(magnitude(Basis::Size, Some(100 << 20), 1), 1);
        assert_eq!(magnitude(Basis::Size, Some(10 << 20), 1), 2);
        assert_eq!(magnitude(Basis::Size, Some(1 << 20), 1), 3);
        assert_eq!(magnitude(Basis::Size, Some(64 << 10), 1), 4);
        assert_eq!(magnitude(Basis::Size, Some(10), 1), 5);
        // Sin tamaño conocido: la magnitud más tenue, nunca oculta.
        assert_eq!(magnitude(Basis::Size, None, 90), 5);
        assert_eq!(magnitude(Basis::Columns, None, 45), 0);
        assert_eq!(magnitude(Basis::Columns, None, 3), 5);
        assert_eq!(Basis::of(&graph()), Basis::Size);
        let mut columns_only = graph();
        columns_only
            .nodes
            .iter_mut()
            .for_each(|node| node.table.size_bytes = None);
        assert_eq!(Basis::of(&columns_only), Basis::Columns);
        assert_eq!(Basis::Size.legend().len(), 6);
    }

    #[test]
    fn f_04_star_radius_grows_with_zoom_but_keeps_the_ramp() {
        let small = star_radius(3.0, 0.5);
        let big = star_radius(14.0, 0.5);
        assert!(big > small);
        assert!(star_radius(14.0, 2.0) > star_radius(14.0, 0.5));
        assert!(star_radius(14.0, 0.02) >= 14.0 * 0.75 / 2.0 - 1e-9);
    }

    #[test]
    fn f_04_camera_round_trips_and_zooms_around_the_pointer() {
        let camera = Camera {
            x: 30.0,
            y: -20.0,
            scale: 0.5,
        };
        let (sx, sy) = camera.to_screen(100.0, 60.0);
        let (wx, wy) = camera.to_world(sx, sy);
        assert!((wx - 100.0).abs() < 1e-9 && (wy - 60.0).abs() < 1e-9);

        let zoomed = camera.zoom_at(sx, sy, 2.0);
        let (zx, zy) = zoomed.to_screen(100.0, 60.0);
        assert!((zx - sx).abs() < 1e-9 && (zy - sy).abs() < 1e-9);
        assert_eq!(camera.zoom_at(0.0, 0.0, 1e9).scale, MAX_SCALE);
        assert_eq!(camera.zoom_at(0.0, 0.0, 1e-9).scale, MIN_SCALE);
    }

    #[test]
    fn f_04_fit_frames_the_whole_plate() {
        let index = StarIndex::build(&graph(), Layout::Chart);
        let camera = Camera::fit(index.bounds, 800.0, 600.0);
        let view = camera.view_rect(800.0, 600.0);
        assert!(view.x0 <= index.bounds.x0 && view.x1 >= index.bounds.x1);
        assert!(view.y0 <= index.bounds.y0 && view.y1 >= index.bounds.y1);
        assert!(camera.scale <= 1.0);
    }

    #[test]
    fn f_04_a_plate_too_big_to_read_opens_on_its_most_connected_table() {
        let index = StarIndex::build(&graph(), Layout::Chart);
        // Con sitio de sobra se ve entera.
        assert_eq!(
            initial_camera(&index, 8_000.0, 6_000.0),
            Camera::fit(index.bounds, 8_000.0, 6_000.0)
        );
        // En un hueco mínimo no se encoge por debajo de lo legible y la más conectada se ve.
        let camera = initial_camera(&index, 100.0, 80.0);
        assert!(camera.scale >= NAMES_FROM);
        let hub = (0..index.len())
            .max_by_key(|table| (index.adjacency[*table].len(), std::cmp::Reverse(*table)))
            .unwrap();
        let star = index.stars[hub];
        assert!(camera.view_rect(100.0, 80.0).contains(star.x, star.y));
    }

    #[test]
    fn f_04_camera_lerp_ends_on_target() {
        let from = Camera {
            x: 0.0,
            y: 0.0,
            scale: 0.1,
        };
        let to = Camera {
            x: 100.0,
            y: 50.0,
            scale: 1.0,
        };
        assert_eq!(from.lerp(to, 1.0), to);
        assert_eq!(from.lerp(to, 0.0), from);
        let middle = from.lerp(to, 0.5);
        assert!(middle.scale > 0.1 && middle.scale < 1.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert!(ease_out(0.2) > 0.2);
    }

    #[test]
    fn f_04_lod_switches_from_stars_to_names_to_cards() {
        assert_eq!(lod(0.1), Lod::Stars);
        assert_eq!(lod(0.5), Lod::Names);
        assert_eq!(lod(1.0), Lod::Cards);
        // A zoom bajo solo los más brillantes y el foco llevan nombre.
        assert!(shows_name(Lod::Stars, 0, Focus::Neutral));
        assert!(!shows_name(Lod::Stars, 4, Focus::Neutral));
        assert!(shows_name(Lod::Stars, 5, Focus::Selected));
        assert!(shows_name(Lod::Stars, 5, Focus::Related));
        assert!(!shows_name(Lod::Stars, 0, Focus::Unrelated));
        assert!(shows_name(Lod::Names, 5, Focus::Neutral));
    }

    #[test]
    fn f_04_grid_step_keeps_the_reticle_readable() {
        for scale in [0.02, 0.1, 0.33, 1.0, 2.5] {
            let screen = grid_step(scale) * scale;
            assert!((80.0..160.0).contains(&screen), "{scale} → {screen}");
        }
    }

    #[test]
    fn f_04_layouts_place_every_table_without_collisions() {
        let graph = big(300, 2);
        for layout in Layout::ALL {
            let index = StarIndex::build(&graph, layout);
            let mut seen: Vec<(i64, i64)> = index
                .stars
                .iter()
                .map(|star| (star.x.round() as i64, star.y.round() as i64))
                .collect();
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len(), 300, "{layout:?} solapa tablas");
            assert_eq!(Layout::from_key(layout.key()), layout);
        }
        // La carta respeta las posiciones del núcleo.
        let chart = StarIndex::build(&super::tests::graph(), Layout::Chart);
        assert_eq!((chart.stars[1].x, chart.stars[1].y), (500.0, 50.0));
        // En radial la tabla más conectada ocupa el centro.
        let radial = StarIndex::build(&super::tests::graph(), Layout::Radial);
        let hub = (0..5).find(|i| radial.stars[*i].x == 0.0 && radial.stars[*i].y == 0.0);
        assert!(matches!(hub, Some(1) | Some(2)), "{hub:?}");
    }

    #[test]
    fn issue_72_culling_only_returns_tables_in_the_viewport() {
        let graph = big(10_000, 1);
        let index = StarIndex::build(&graph, Layout::Chart);
        let camera = Camera {
            x: 0.0,
            y: 0.0,
            scale: 1.0,
        };
        let view = camera.view_rect(1200.0, 800.0);
        let mut visible = Vec::new();
        index.query(view, &mut visible);
        assert!(!visible.is_empty());
        assert!(visible.len() < 100, "{} visibles", visible.len());
        for table in &visible {
            let star = index.stars[*table];
            assert!(view.contains(star.x, star.y));
        }
        // Lo que no devuelve la rejilla está realmente fuera.
        let outside = (0..index.len())
            .filter(|t| !visible.contains(t))
            .filter(|t| view.contains(index.stars[*t].x, index.stars[*t].y))
            .count();
        assert_eq!(outside, 0);
    }

    #[test]
    fn issue_72_hit_test_finds_the_star_or_card_under_the_pointer() {
        let index = StarIndex::build(&graph(), Layout::Chart);
        assert_eq!(index.hit(503.0, 52.0, 8.0, false), Some(1));
        assert_eq!(index.hit(560.0, 90.0, 8.0, false), None);
        assert_eq!(index.hit(560.0, 90.0, 8.0, true), Some(1));
        assert_eq!(index.position("main", "items"), Some(2));
        assert_eq!(index.position("main", "nope"), None);
    }

    #[test]
    fn issue_72_focus_is_computed_once_from_the_neighbourhood() {
        let index = StarIndex::build(&graph(), Layout::Chart);
        let focus = FocusMap::compute(&index, Some(1));
        assert_eq!(focus.of(1), Focus::Selected);
        assert_eq!(focus.of(0), Focus::Related);
        assert_eq!(focus.of(2), Focus::Related);
        assert_eq!(focus.of(3), Focus::Unrelated);
        assert_eq!(focus.of(4), Focus::Unrelated);
        assert_eq!(focus.related, vec![0, 2]);
        // Con selección solo se dibujan las aristas del vecindario.
        assert_eq!(focus.edges, vec![0, 1]);

        let none = FocusMap::compute(&index, None);
        assert_eq!(none.of(3), Focus::Neutral);
        assert!(none.edges.is_empty());
    }

    #[test]
    fn issue_72_focus_on_10k_tables_touches_only_the_neighbourhood() {
        let graph = big(10_000, 5);
        let index = StarIndex::build(&graph, Layout::Chart);
        let focus = FocusMap::compute(&index, Some(42));
        assert_eq!(focus.edges.len(), index.adjacency[42].len());
        assert!(focus.edges.len() < 50);
        let related = (0..index.len())
            .filter(|t| focus.of(*t) == Focus::Related)
            .count();
        assert_eq!(related, focus.related.len());
    }

    #[test]
    fn f_04_selection_frames_its_neighbourhood_only_when_needed() {
        let index = StarIndex::build(&graph(), Layout::Chart);
        let focus = FocusMap::compute(&index, Some(1));
        let rect = neighbourhood_rect(&index, &focus).unwrap();
        assert_eq!((rect.x0, rect.x1), (100.0, 900.0));
        // Ya visible y legible: la cámara no se mueve.
        let wide = Camera {
            x: 100.0,
            y: 200.0,
            scale: 0.5,
        };
        let anchor = (500.0, 50.0);
        assert_eq!(focus_camera(wide, rect, anchor, 1400.0, 900.0), None);
        // Fuera de la vista: se encuadra el vecindario.
        let away = wide.pan(-5_000.0, 0.0);
        let moved = focus_camera(away, rect, anchor, 1400.0, 900.0).unwrap();
        let view = moved.view_rect(1400.0, 900.0);
        assert!(view.contains(rect.x0, rect.y0) && view.contains(rect.x1, rect.y1));
        assert!(moved.scale >= 0.12 && moved.scale <= 1.0);
        // En un escenario estrecho donde no cabe, la seleccionada queda en el centro.
        let wide_rect = Rect {
            x0: -20_000.0,
            y0: 0.0,
            x1: 20_000.0,
            y1: 100.0,
        };
        let narrow = focus_camera(away, wide_rect, anchor, 330.0, 500.0).unwrap();
        let (sx, sy) = narrow.to_screen(anchor.0, anchor.1);
        assert!((sx - 165.0).abs() < 1e-6 && (sy - 250.0).abs() < 1e-6);
        assert_eq!(neighbourhood_rect(&index, &FocusMap::default()), None);
    }

    #[test]
    fn f_04_filters_and_isolate_keep_the_selection_visible() {
        let mut graph = graph();
        graph.nodes[3].table.kind = TableKindDto::View;
        let index = StarIndex::build(&graph, Layout::Chart);
        let none = FocusMap::default();
        assert_eq!(
            visible_mask(&index, KindFilter::Views, false, &none),
            vec![false, false, false, true, false]
        );
        let focus = FocusMap::compute(&index, Some(3));
        // Aislar: solo la vista seleccionada y su vecina.
        assert_eq!(
            visible_mask(&index, KindFilter::All, true, &focus),
            vec![false, false, true, true, false]
        );
        // El filtro de tipo nunca esconde la selección.
        assert!(visible_mask(&index, KindFilter::Tables, false, &focus)[3]);
        assert_eq!(KindFilter::from_key("views"), KindFilter::Views);
    }

    #[test]
    fn f_04_list_is_alphabetical_and_searchable() {
        let graph = graph();
        let index = StarIndex::build(&graph, Layout::Chart);
        let names: Vec<&str> = graph.nodes.iter().map(|n| n.table.name.as_str()).collect();
        let mask = vec![true; 5];
        assert_eq!(list_order(&index, &names, &mask, ""), vec![0, 2, 4, 1, 3]);
        assert_eq!(list_order(&index, &names, &mask, "OR"), vec![1]);
        let mut hidden = mask.clone();
        hidden[0] = false;
        assert_eq!(list_order(&index, &names, &hidden, "s"), vec![2, 1, 3]);
    }

    #[test]
    fn issue_75_arrows_move_to_the_nearest_table_in_that_direction() {
        let index = StarIndex::build(&graph(), Layout::Chart);
        let mask = vec![true; 5];
        assert_eq!(step(&index, 0, Direction::Right, &mask), Some(1));
        assert_eq!(step(&index, 1, Direction::Right, &mask), Some(2));
        assert_eq!(step(&index, 2, Direction::Down, &mask), Some(3));
        assert_eq!(step(&index, 0, Direction::Down, &mask), Some(4));
        assert_eq!(step(&index, 0, Direction::Left, &mask), None);
        // Las tablas filtradas no reciben el foco.
        let mut hidden = mask.clone();
        hidden[1] = false;
        assert_eq!(step(&index, 0, Direction::Right, &hidden), Some(2));
        assert_eq!(Direction::from_key("ArrowUp"), Some(Direction::Up));
        assert_eq!(Direction::from_key("a"), None);
    }

    #[test]
    fn issue_75_brackets_cycle_through_related_tables() {
        let index = StarIndex::build(&graph(), Layout::Chart);
        let focus = FocusMap::compute(&index, Some(1));
        assert_eq!(cycle_related(&focus, Some(1), true), Some(0));
        assert_eq!(cycle_related(&focus, Some(0), true), Some(2));
        assert_eq!(cycle_related(&focus, Some(2), true), Some(0));
        assert_eq!(cycle_related(&focus, Some(0), false), Some(2));
        let lone = FocusMap::compute(&index, Some(4));
        assert_eq!(cycle_related(&lone, Some(4), true), None);
    }

    #[test]
    fn issue_75_list_steps_are_clamped() {
        let order = [4, 2, 7];
        assert_eq!(list_step(&order, None, 1), Some(4));
        assert_eq!(list_step(&order, None, -1), Some(7));
        assert_eq!(list_step(&order, Some(2), 1), Some(7));
        assert_eq!(list_step(&order, Some(7), 10), Some(7));
        assert_eq!(list_step(&order, Some(2), -10), Some(4));
        assert_eq!(list_step(&[], Some(2), 1), None);
    }

    #[test]
    fn issue_75_descriptions_name_state_magnitude_and_cardinality() {
        let graph = graph();
        let index = StarIndex::build(&graph, Layout::Chart);
        let focus = FocusMap::compute(&index, Some(1));
        let text = describe(&graph, &index, &focus, 1);
        assert!(
            text.starts_with("orders, tabla, seleccionada, magnitud 2"),
            "{text}"
        );
        assert!(text.ends_with("2 relaciones"), "{text}");
        assert!(describe(&graph, &index, &focus, 0).contains("relacionada"));
        assert_eq!(
            neighbourhood_summary(&graph, &focus).as_deref(),
            Some("orders · customers 1:N · items 1:N")
        );
        assert_eq!(neighbourhood_summary(&graph, &FocusMap::default()), None);
    }

    #[test]
    fn f_04_constellation_lines_start_at_the_star_edges() {
        let ((x0, _), (x1, _)) = trim_segment((0.0, 0.0), (100.0, 0.0), 10.0, 5.0).unwrap();
        assert_eq!((x0, x1), (10.0, 95.0));
        assert!(trim_segment((0.0, 0.0), (10.0, 0.0), 6.0, 6.0).is_none());
        assert_ne!(
            dash_pattern(CardinalityDto::ManyToMany),
            dash_pattern(CardinalityDto::OneToMany)
        );
    }

    #[test]
    fn f_04_labels_do_not_overlap_unless_forced() {
        let mut grid = LabelGrid::new(400.0, 200.0);
        let rect = Rect::around(100.0, 50.0, 40.0, 7.0);
        assert!(grid.place(rect, false));
        assert!(!grid.place(rect.expand(-2.0, -2.0), false));
        assert!(grid.place(rect, true));
        assert!(grid.place(Rect::around(300.0, 150.0, 30.0, 7.0), false));
        assert!(label_width("customers", 14.0) > label_width("tags", 14.0));
    }
}
