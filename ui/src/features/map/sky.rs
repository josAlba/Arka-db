// SPDX-License-Identifier: GPL-3.0-or-later

//! Cielo del mapa de inicio (F-03): lógica pura de la carta de servidores.
//!
//! Cada servidor es un **cúmulo** de astros (sus bases) agrupados por proximidad, sin una sola
//! línea entre astros ni entre cúmulos: la pertenencia es contención espacial (ADR-0004). Todo
//! lo que depende del tamaño del mapa se precalcula aquí una vez (`Sky::build`): posiciones,
//! rejilla espacial para culling y hit-test, orden de prioridad de rótulos y nombre → índice.

use std::collections::HashMap;

use arka_db_contract::connection::EngineKindDto;
use arka_db_contract::map::{DatabaseStatusDto, ServerNodeDto, ServerStatusDto};

use crate::features::map::plate::{database_code, magnitude, server_code, short_count};
use crate::features::starmap::geometry::{label_width, Rect, SpatialGrid};
use crate::i18n::{t, tf};

/// Separación base entre astros de un cúmulo (unidades de mundo).
const SPACING: f64 = 52.0;
/// Escala de los cúmulos de la primera fila: el foco de la carta, no una rejilla uniforme.
pub const HERO: f64 = 1.22;
/// Margen entre el astro más exterior y el contorno del cúmulo.
const REGION_PAD: f64 = 40.0;
const MIN_RADIUS: f64 = 60.0;
/// Alto reservado sobre el cúmulo para su rótulo (dos líneas).
pub const LABEL_H: f64 = 46.0;
const GAP_X: f64 = 72.0;
const GAP_Y: f64 = 56.0;
/// Ángulo áureo: reparte los astros en espiral (filotaxis) sin alinearlos.
const GOLDEN: f64 = 2.399_963_229_728_653;

/// Lo que la columna sabe de una conexión y el mapa no: color, entorno visible y política.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Look {
    pub color: Option<String>,
    pub environment: String,
    pub read_only: bool,
}

/// Un cúmulo: un servidor y su región en el mundo.
#[derive(Debug, Clone, PartialEq)]
pub struct Cluster {
    pub id: String,
    pub name: String,
    pub code: String,
    pub engine: EngineKindDto,
    pub engine_key: &'static str,
    pub engine_name: &'static str,
    pub color: Option<String>,
    pub environment: String,
    pub production: bool,
    pub read_only: bool,
    pub status: ServerStatusDto,
    pub latency_ms: Option<u32>,
    pub error: Option<String>,
    /// Conexión recién creada cuyo catálogo aún se está leyendo.
    pub pending: bool,
    pub cx: f64,
    pub cy: f64,
    pub radius: f64,
    /// Rango de astros de este cúmulo en `Sky::stars`.
    pub first: usize,
    pub count: usize,
    pub objects: u64,
    /// Ancho (mundo) de la celda disponible para el rótulo: no invade a los vecinos.
    pub label_room: f64,
}

impl Cluster {
    pub fn online(&self) -> bool {
        self.status == ServerStatusDto::Online
    }

    /// Región en el mundo (contorno + rótulo encima).
    pub fn region(&self) -> Rect {
        Rect {
            x0: self.cx - self.radius,
            y0: self.cy - self.radius - LABEL_H,
            x1: self.cx + self.radius,
            y1: self.cy + self.radius,
        }
    }

    pub fn status_label(&self) -> &'static str {
        if self.pending {
            return t("map.status.checking");
        }
        match self.status {
            ServerStatusDto::Online => t("map.status.online"),
            ServerStatusDto::Error => t("map.status.error"),
            ServerStatusDto::Offline => t("map.status.offline"),
        }
    }

    pub fn stars(&self) -> std::ops::Range<usize> {
        self.first..self.first + self.count
    }
}

/// Un astro: una base dentro de su cúmulo.
#[derive(Debug, Clone, PartialEq)]
pub struct SkyStar {
    pub cluster: usize,
    pub name: String,
    pub code: String,
    pub tables: u64,
    pub views: u64,
    pub magnitude: u8,
    pub failed: bool,
    pub x: f64,
    pub y: f64,
}

impl SkyStar {
    pub fn objects(&self) -> u64 {
        self.tables + self.views
    }
}

/// Mapa precalculado.
#[derive(Debug, Clone)]
pub struct Sky {
    pub clusters: Vec<Cluster>,
    pub stars: Vec<SkyStar>,
    pub bounds: Rect,
    /// Astros por prioridad de rótulo: brillantes primero.
    pub priority: Vec<usize>,
    by_name: HashMap<(String, String), usize>,
    grid: SpatialGrid,
}

/// Radio del contorno de un cúmulo con `count` astros.
pub fn cluster_radius(count: usize) -> f64 {
    scaled_radius(count, 1.0)
}

fn scaled_radius(count: usize, scale: f64) -> f64 {
    let outer = SPACING * scale * (count.saturating_sub(1) as f64).sqrt();
    (outer + REGION_PAD * scale).max(MIN_RADIUS * scale)
}

/// Posiciones relativas de `count` astros en espiral áurea: el primero en el centro.
pub fn cluster_offsets(count: usize) -> Vec<(f64, f64)> {
    scaled_offsets(count, 1.0)
}

fn scaled_offsets(count: usize, scale: f64) -> Vec<(f64, f64)> {
    (0..count)
        .map(|index| {
            let radius = SPACING * scale * (index as f64).sqrt();
            let angle = index as f64 * GOLDEN;
            (radius * angle.cos(), radius * angle.sin())
        })
        .collect()
}

/// Ancho que ocupa el rótulo de un cúmulo (logo + nombre + código) en el mundo a escala 1.
pub fn label_extent(name: &str) -> f64 {
    22.0 + label_width(name, 14.0) + 48.0
}

/// Empaquetado en estantes: cúmulos en orden del mapa, filas de ancho objetivo
/// proporcional al área total (un poco más anchas que altas, como la pantalla).
/// Devuelve el centro de cada cúmulo.
pub fn pack(cells: &[(f64, f64)]) -> Vec<(f64, f64)> {
    pack_rows(cells)
        .into_iter()
        .map(|(x, y, _)| (x, y))
        .collect()
}

/// Como [`pack`], con la fila de cada celda.
pub fn pack_rows(cells: &[(f64, f64)]) -> Vec<(f64, f64, usize)> {
    let area: f64 = cells.iter().map(|(w, h)| w * h).sum();
    let widest = cells.iter().map(|(w, _)| *w).fold(0.0, f64::max);
    let target = (area.sqrt() * 1.5).max(widest);
    let mut centers = Vec::with_capacity(cells.len());
    let (mut x, mut y, mut row_h, mut row) = (0.0f64, 0.0f64, 0.0f64, 0usize);
    for (w, h) in cells {
        if x > 0.0 && x + w > target {
            x = 0.0;
            y += row_h;
            row_h = 0.0;
            row += 1;
        }
        centers.push((x + w / 2.0, y + h / 2.0, row));
        x += w;
        row_h = row_h.max(*h);
    }
    centers
}

/// Orden de colocación en la carta (no cambia los códigos S-xx, que siguen el orden del
/// mapa): primero los servidores en línea con más objetos, los caídos al final. Así la primera
/// fila reúne lo grande y es el foco de la lectura.
pub fn placement_order(servers: &[ServerNodeDto]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..servers.len()).collect();
    let objects = |server: &ServerNodeDto| -> u64 {
        server
            .databases
            .iter()
            .map(|database| database.tables + database.views)
            .sum()
    };
    order.sort_by(|a, b| {
        let (left, right) = (&servers[*a], &servers[*b]);
        let down = |server: &ServerNodeDto| server.status != ServerStatusDto::Online;
        down(left)
            .cmp(&down(right))
            .then_with(|| objects(right).cmp(&objects(left)))
            .then_with(|| a.cmp(b))
    });
    order
}

/* Campo estelar de fondo ---------------------------------------------------- */

/// Celda del campo estelar en unidades de mundo a esta escala: potencia de dos de 24 tal que
/// en pantalla mida entre 56 y 112 px (densidad constante con cualquier zoom).
pub fn field_cell(scale: f64) -> f64 {
    let mut cell = 24.0;
    while cell * scale < 56.0 {
        cell *= 2.0;
    }
    while cell * scale >= 112.0 && cell > 3.0 {
        cell /= 2.0;
    }
    cell
}

fn mix(mut value: u64) -> u64 {
    value ^= value >> 33;
    value = value.wrapping_mul(0xff51_afd7_ed55_8ccd);
    value ^= value >> 33;
    value = value.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    value ^ (value >> 33)
}

/// Puntos tenues del fondo dentro de `view` (mundo): `(x, y, brillo 0..=2)`. Deterministas
/// (hash de la celda), sin aleatoriedad ni animación; como mucho uno por celda.
pub fn field_points(view: Rect, scale: f64, out: &mut Vec<(f64, f64, u8)>) {
    out.clear();
    let cell = field_cell(scale);
    let level = cell.log2().round() as i64;
    let (c0, c1) = (
        (view.x0 / cell).floor() as i64,
        (view.x1 / cell).ceil() as i64,
    );
    let (r0, r1) = (
        (view.y0 / cell).floor() as i64,
        (view.y1 / cell).ceil() as i64,
    );
    for row in r0..r1 {
        for column in c0..c1 {
            let hash = mix((column as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                ^ (row as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
                ^ (level as u64).wrapping_mul(0x1656_67b1_9e37_79f9));
            // Cuatro de cada diez celdas tienen un punto.
            if hash % 10 >= 4 {
                continue;
            }
            let fx = ((hash >> 8) & 0xffff) as f64 / 65_535.0;
            let fy = ((hash >> 24) & 0xffff) as f64 / 65_535.0;
            let x = (column as f64 + fx) * cell;
            let y = (row as f64 + fy) * cell;
            if view.contains(x, y) {
                out.push((x, y, ((hash >> 40) % 7).min(2) as u8));
            }
        }
    }
}

impl Sky {
    pub fn build(servers: &[ServerNodeDto], look: impl Fn(&ServerNodeDto) -> Look) -> Self {
        // Celdas: ancho = máx(contorno, rótulo) + hueco; alto = rótulo + contorno + hueco.
        let cell = |server: &ServerNodeDto, radius: f64| {
            (
                (2.0 * radius).max(label_extent(&server.name)) + GAP_X,
                2.0 * radius + LABEL_H + GAP_Y,
            )
        };
        let order = placement_order(servers);
        let base: Vec<(f64, f64)> = order
            .iter()
            .map(|index| {
                let server = &servers[*index];
                cell(server, cluster_radius(server.databases.len()))
            })
            .collect();
        // La primera fila (los mayores) crece: es el foco de la carta.
        let mut scales = vec![1.0; servers.len()];
        for (slot, (_, _, row)) in pack_rows(&base).into_iter().enumerate() {
            if row == 0 && servers.len() > 1 {
                scales[order[slot]] = HERO;
            }
        }
        let radii: Vec<f64> = servers
            .iter()
            .zip(&scales)
            .map(|(server, scale)| scaled_radius(server.databases.len(), *scale))
            .collect();
        let cells: Vec<(f64, f64)> = order
            .iter()
            .map(|index| cell(&servers[*index], radii[*index]))
            .collect();
        let mut centers = vec![(0.0, 0.0); servers.len()];
        for (slot, center) in pack(&cells).into_iter().enumerate() {
            centers[order[slot]] = center;
        }

        let mut clusters = Vec::with_capacity(servers.len());
        let mut stars = Vec::new();
        for (index, ((server, radius), (cx, cell_cy))) in
            servers.iter().zip(&radii).zip(centers).enumerate()
        {
            let code = server_code(index);
            // El centro del contorno baja medio rótulo dentro de la celda.
            let cy = cell_cy + LABEL_H / 2.0;
            let mut order: Vec<usize> = (0..server.databases.len()).collect();
            order.sort_by(|a, b| {
                let (left, right) = (&server.databases[*a], &server.databases[*b]);
                magnitude(left.tables + left.views)
                    .cmp(&magnitude(right.tables + right.views))
                    .then_with(|| left.name.cmp(&right.name))
            });
            let offsets = scaled_offsets(order.len(), scales[index]);
            let first = stars.len();
            for (slot, database_index) in order.into_iter().enumerate() {
                let database = &server.databases[database_index];
                let (dx, dy) = offsets[slot];
                stars.push(SkyStar {
                    cluster: index,
                    name: database.name.clone(),
                    code: database_code(&code, database_index),
                    tables: database.tables,
                    views: database.views,
                    magnitude: magnitude(database.tables + database.views),
                    failed: database.status == DatabaseStatusDto::Error,
                    x: cx + dx,
                    y: cy + dy,
                });
            }
            let look = look(server);
            let (engine_key, engine_name, _) = crate::features::icons::engine(server.engine);
            let error = server.last_error.clone();
            clusters.push(Cluster {
                id: server.id.clone(),
                name: server.name.clone(),
                code,
                engine: server.engine,
                engine_key,
                engine_name,
                color: look.color,
                environment: look.environment,
                production: server.environment
                    == arka_db_contract::connection::EnvironmentDto::Prod,
                read_only: look.read_only,
                status: server.status,
                latency_ms: server.latency_ms,
                pending: error.as_deref() == Some(READING_CATALOG),
                error,
                cx,
                cy,
                radius: *radius,
                first,
                count: server.databases.len(),
                // Toda la celda: los rótulos vecinos están centrados en las suyas.
                label_room: (2.0 * radius).max(label_extent(&server.name)) + GAP_X,
                objects: server
                    .databases
                    .iter()
                    .map(|database| database.tables + database.views)
                    .sum(),
            });
        }

        let bounds = clusters
            .iter()
            .map(|cluster| cluster.region().expand(16.0, 16.0))
            .reduce(Rect::union)
            .unwrap_or(Rect::around(0.0, 0.0, 200.0, 120.0));
        let grid = SpatialGrid::build(stars.iter().map(|star| (star.x, star.y)), bounds);
        let mut priority: Vec<usize> = (0..stars.len()).collect();
        priority.sort_by_key(|star| (stars[*star].magnitude, *star));
        let by_name = stars
            .iter()
            .enumerate()
            .map(|(index, star)| {
                (
                    (clusters[star.cluster].id.clone(), star.name.clone()),
                    index,
                )
            })
            .collect();
        Self {
            clusters,
            stars,
            bounds,
            priority,
            by_name,
            grid,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.clusters.is_empty()
    }

    /// Astro de una base por conexión y nombre.
    pub fn position(&self, connection: &str, database: &str) -> Option<usize> {
        self.by_name
            .get(&(connection.to_owned(), database.to_owned()))
            .copied()
    }

    pub fn cluster_of(&self, connection: &str) -> Option<usize> {
        self.clusters
            .iter()
            .position(|cluster| cluster.id == connection)
    }

    /// Astros cuyo centro cae en `rect` (culling por rejilla espacial).
    pub fn query(&self, rect: Rect, out: &mut Vec<usize>) {
        out.clear();
        if self.stars.is_empty() {
            return;
        }
        self.grid.query(rect, out);
        out.retain(|index| {
            let star = &self.stars[*index];
            rect.contains(star.x, star.y)
        });
    }

    /// Astro más cercano al punto del mundo dentro de `radius`.
    pub fn hit(&self, wx: f64, wy: f64, radius: f64) -> Option<usize> {
        let mut candidates = Vec::new();
        self.query(Rect::around(wx, wy, radius, radius), &mut candidates);
        candidates
            .into_iter()
            .map(|index| {
                let star = &self.stars[index];
                (index, (star.x - wx).hypot(star.y - wy))
            })
            .filter(|(_, distance)| *distance <= radius)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(index, _)| index)
    }

    /// Cúmulo bajo el punto del mundo (contorno o rótulo).
    pub fn hit_cluster(&self, wx: f64, wy: f64) -> Option<usize> {
        self.clusters
            .iter()
            .position(|cluster| cluster.region().contains(wx, wy))
    }

    /// Astro más brillante de un cúmulo (el central).
    pub fn anchor(&self, cluster: usize) -> Option<usize> {
        let cluster = self.clusters.get(cluster)?;
        (cluster.count > 0).then_some(cluster.first)
    }
}

/// Nota que deja una conexión recién creada mientras se lee su catálogo. Es un centinela
/// de datos (lo escribe el estado del mapa); para pintarlo se usa [`reading_catalog`].
pub const READING_CATALOG: &str = "Leyendo catálogo…"; // i18n-ignore: centinela de datos

/// Texto visible de la nota «leyendo catálogo» en el idioma activo.
pub fn reading_catalog() -> &'static str {
    t("map.reading_catalog")
}

/// Error visible de un cúmulo: el centinela de lectura se traduce; el resto son datos.
pub fn display_error(error: &str) -> String {
    if error == READING_CATALOG {
        reading_catalog().to_owned()
    } else {
        error.to_owned()
    }
}

/* Navegación por teclado ---------------------------------------------------- */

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

/// Astro más cercano en una dirección (cono de ±60°, penalizando el desvío lateral).
pub fn step(sky: &Sky, from: usize, direction: Direction) -> Option<usize> {
    let origin = sky.stars.get(from)?;
    let (ux, uy) = direction.vector();
    sky.stars
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != from)
        .filter_map(|(index, star)| {
            let (dx, dy) = (star.x - origin.x, star.y - origin.y);
            let along = dx * ux + dy * uy;
            let across = (dx * uy - dy * ux).abs();
            (along > 0.0 && across <= along * 1.73).then_some((index, along + across * 2.0))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _)| index)
}

/// Siguiente cúmulo (Tab) o anterior (Mayús+Tab) en orden del mapa. `None` al salir por un
/// extremo: el foco abandona el lienzo con normalidad.
pub fn next_cluster(sky: &Sky, current: Option<usize>, forward: bool) -> Option<usize> {
    let count = sky.clusters.len();
    if count == 0 {
        return None;
    }
    match (current, forward) {
        (None, true) => Some(0),
        (None, false) => Some(count - 1),
        (Some(index), true) => (index + 1 < count).then_some(index + 1),
        (Some(index), false) => index.checked_sub(1),
    }
}

/* Texto accesible ---------------------------------------------------------- */

fn plural(count: u64, one: &'static str, many: &'static str) -> String {
    if count == 1 {
        t(one).to_owned()
    } else {
        tf(many, &[("count", &short_count(count))])
    }
}

/// Rótulo secundario de un cúmulo: entorno (y solo lectura), estado si no está en línea y
/// latencia.
pub fn cluster_meta(cluster: &Cluster) -> String {
    cluster_meta_parts(cluster)
        .into_iter()
        .map(|(text, _)| text)
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Piezas del rótulo secundario, siempre en el mismo orden (entorno · solo lectura · estado ·
/// latencia), con su peso: con poco sitio cede primero la latencia, luego «solo lectura» (ya
/// lo dice el candado), luego el entorno; el estado es lo último.
pub fn cluster_meta_parts(cluster: &Cluster) -> Vec<(String, u8)> {
    let mut parts = vec![(cluster.environment.clone(), 2)];
    if cluster.read_only {
        parts.push((t("map.meta.read_only").to_owned(), 1));
    }
    if !cluster.online() || cluster.pending {
        parts.push((cluster.status_label().to_owned(), 3));
    }
    if let Some(latency) = cluster.latency_ms.filter(|_| cluster.online()) {
        parts.push((format!("{latency} ms"), 0));
    }
    parts
}

pub fn describe_cluster(sky: &Sky, cluster: usize) -> String {
    let Some(cluster) = sky.clusters.get(cluster) else {
        return String::new();
    };
    let mut text = tf(
        "map.describe.cluster",
        &[
            ("name", &cluster.name),
            ("code", &cluster.code),
            ("engine", cluster.engine_name),
            ("status", cluster.status_label()),
            (
                "bases",
                &plural(
                    cluster.count as u64,
                    "map.count.base_one",
                    "map.count.base_many",
                ),
            ),
            ("meta", &cluster_meta(cluster)),
        ],
    );
    if let Some(error) = cluster
        .error
        .as_ref()
        .filter(|_| !cluster.online() && !cluster.pending)
    {
        text.push_str(&format!(". {}", display_error(error)));
    }
    text
}

pub fn describe_star(sky: &Sky, star: usize) -> String {
    let Some(item) = sky.stars.get(star) else {
        return String::new();
    };
    let cluster = &sky.clusters[item.cluster];
    tf(
        "map.describe.star",
        &[
            ("name", &item.name),
            ("code", &item.code),
            ("server", &cluster.name),
            ("status", cluster.status_label()),
            (
                "tables",
                &plural(item.tables, "map.count.table_one", "map.count.table_many"),
            ),
            (
                "views",
                &plural(item.views, "map.count.view_one", "map.count.view_many"),
            ),
            ("magnitude", &item.magnitude.to_string()),
            (
                "failed",
                if item.failed {
                    t("map.describe.failed")
                } else {
                    ""
                },
            ),
        ],
    )
}

#[cfg(test)]
mod tests {
    use arka_db_contract::connection::EnvironmentDto;
    use arka_db_contract::map::DatabaseNodeDto;

    use super::*;

    pub fn server(id: &str, databases: &[(&str, u64)], status: ServerStatusDto) -> ServerNodeDto {
        ServerNodeDto {
            id: id.to_owned(),
            name: format!("srv-{id}"),
            engine: EngineKindDto::Postgres,
            environment: EnvironmentDto::Dev,
            status,
            read_only: false,
            latency_ms: Some(12),
            databases: databases
                .iter()
                .map(|(name, tables)| DatabaseNodeDto {
                    name: (*name).to_owned(),
                    tables: *tables,
                    views: 0,
                    status: DatabaseStatusDto::Online,
                })
                .collect(),
            last_error: None,
        }
    }

    pub fn many(servers: usize, per: usize) -> Vec<ServerNodeDto> {
        (0..servers)
            .map(|s| {
                let names: Vec<String> = (0..per).map(|d| format!("db{d}")).collect();
                let databases: Vec<(&str, u64)> = names
                    .iter()
                    .enumerate()
                    .map(|(d, name)| (name.as_str(), (d * 37 % 250) as u64))
                    .collect();
                server(&format!("c{s}"), &databases, ServerStatusDto::Online)
            })
            .collect()
    }

    fn sky(servers: &[ServerNodeDto]) -> Sky {
        Sky::build(servers, |_| Look {
            environment: "DEVELOPMENT".to_owned(),
            ..Look::default()
        })
    }

    #[test]
    fn f_03_1_clusters_never_overlap_and_contain_their_stars() {
        let sky = sky(&many(40, 12));
        for (a, left) in sky.clusters.iter().enumerate() {
            for star in left.stars() {
                let star = &sky.stars[star];
                assert_eq!(star.cluster, a);
                let distance = (star.x - left.cx).hypot(star.y - left.cy);
                assert!(distance < left.radius, "astro fuera de su cúmulo");
            }
            for right in &sky.clusters[a + 1..] {
                assert!(
                    !left.region().intersects(right.region()),
                    "cúmulos solapados"
                );
            }
        }
    }

    #[test]
    fn f_03_1_brightest_star_sits_at_the_center_of_its_cluster() {
        let servers = vec![server(
            "c1",
            &[("small", 1), ("huge", 900), ("mid", 40)],
            ServerStatusDto::Online,
        )];
        let sky = sky(&servers);
        let cluster = &sky.clusters[0];
        let center = &sky.stars[cluster.first];
        assert_eq!(center.name, "huge");
        assert_eq!((center.x, center.y), (cluster.cx, cluster.cy));
        assert_eq!(center.code, "S-01·2");
        assert_eq!(sky.position("c1", "mid"), Some(cluster.first + 1));
    }

    #[test]
    fn f_03_1_stars_inside_a_cluster_keep_their_distance() {
        let offsets = cluster_offsets(60);
        for (i, a) in offsets.iter().enumerate() {
            for b in &offsets[i + 1..] {
                assert!((a.0 - b.0).hypot(a.1 - b.1) > SPACING * 0.5);
            }
        }
        assert!(cluster_radius(60) > cluster_radius(4));
        assert_eq!(cluster_radius(0), MIN_RADIUS);
    }

    /// La primera fila es el foco: reúne los servidores con más objetos (los caídos van al
    /// final), sus cúmulos son mayores y los códigos S-xx no cambian con la colocación.
    #[test]
    fn f_03_1_first_row_holds_the_largest_servers_and_is_larger() {
        let mut servers = vec![
            server("small", &[("a", 2)], ServerStatusDto::Online),
            server("big", &[("a", 300), ("b", 90)], ServerStatusDto::Online),
            server("down", &[("a", 900)], ServerStatusDto::Offline),
        ];
        servers.extend(many(9, 3));
        assert_eq!(placement_order(&servers)[0], 1);
        assert_eq!(*placement_order(&servers).last().expect("hay"), 2);
        let sky = sky(&servers);
        assert_eq!(sky.clusters[0].code, "S-01");
        assert_eq!(sky.clusters[1].code, "S-02");
        let big = &sky.clusters[1];
        let top = sky
            .clusters
            .iter()
            .map(|cluster| cluster.cy - cluster.radius)
            .fold(f64::INFINITY, f64::min);
        assert!(
            big.cy - big.radius - top < 1.0,
            "el mayor va en la primera fila"
        );
        let down = &sky.clusters[2];
        assert!(down.cy > big.cy, "los caídos, abajo");
        assert!(big.radius > cluster_radius(2), "la primera fila crece");
        assert!((big.radius - cluster_radius(2) * HERO).abs() < 1e-9);
    }

    /// Campo estelar: determinista, de densidad acotada en pantalla con cualquier zoom.
    #[test]
    fn f_03_1_background_field_is_deterministic_and_sparse() {
        for scale in [0.05, 0.3, 0.77, 1.6] {
            let view = Rect {
                x0: -100.0,
                y0: -50.0,
                x1: -100.0 + 1440.0 / scale,
                y1: -50.0 + 900.0 / scale,
            };
            let (mut a, mut b) = (Vec::new(), Vec::new());
            field_points(view, scale, &mut a);
            field_points(view, scale, &mut b);
            assert_eq!(a, b, "determinista");
            // Entre 56 y 112 px por celda y como mucho un punto por celda: < 420 puntos.
            assert!(a.len() > 20 && a.len() < 420, "{scale}: {}", a.len());
            assert!(a
                .iter()
                .all(|(x, y, level)| view.contains(*x, *y) && *level <= 2));
        }
        // Al desplazar la vista los puntos comunes no se mueven (anclados al mundo).
        let scale = 0.77;
        let one = Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 800.0,
            y1: 800.0,
        };
        let two = Rect {
            x0: 400.0,
            y0: 0.0,
            x1: 1200.0,
            y1: 800.0,
        };
        let (mut a, mut b) = (Vec::new(), Vec::new());
        field_points(one, scale, &mut a);
        field_points(two, scale, &mut b);
        let shared: Vec<_> = a.iter().filter(|(x, _, _)| *x >= 400.0).collect();
        assert!(!shared.is_empty());
        assert!(shared.iter().all(|point| b.contains(point)));
    }

    #[test]
    fn f_03_1_down_servers_are_kept_with_their_error() {
        let mut down = server("c2", &[], ServerStatusDto::Offline);
        down.last_error = Some("conexión rechazada".to_owned());
        let sky = sky(&[server("c1", &[("a", 3)], ServerStatusDto::Online), down]);
        assert_eq!(sky.clusters.len(), 2);
        assert!(!sky.clusters[1].online());
        assert!(describe_cluster(&sky, 1).contains("conexión rechazada"));
        assert!(describe_cluster(&sky, 1).contains("Sin conexión"));
    }

    #[test]
    fn f_03_5_scale_200_servers_and_2000_bases_cull_to_the_viewport() {
        let sky = sky(&many(200, 10));
        assert_eq!(sky.stars.len(), 2_000);
        let view = Rect::around(sky.clusters[0].cx, sky.clusters[0].cy, 200.0, 200.0);
        let mut visible = Vec::new();
        sky.query(view, &mut visible);
        assert!(!visible.is_empty() && visible.len() < 100);
        let first = sky.clusters[0].first;
        let star = &sky.stars[first];
        assert_eq!(sky.hit(star.x + 3.0, star.y, 10.0), Some(first));
        assert_eq!(sky.hit_cluster(star.x, star.y), Some(0));
    }

    #[test]
    fn f_03_6_arrows_move_to_the_nearest_star_and_tab_walks_clusters() {
        let sky = sky(&many(6, 5));
        let from = sky.clusters[0].first;
        let right = step(&sky, from, Direction::Right).expect("hay astros a la derecha");
        assert!(sky.stars[right].x > sky.stars[from].x);
        assert_eq!(next_cluster(&sky, None, true), Some(0));
        assert_eq!(next_cluster(&sky, Some(0), true), Some(1));
        assert_eq!(next_cluster(&sky, Some(5), true), None);
        assert_eq!(next_cluster(&sky, Some(0), false), None);
        assert_eq!(next_cluster(&sky, None, false), Some(5));
    }

    #[test]
    fn f_03_6_descriptions_name_base_server_and_volume() {
        let sky = sky(&[server("c1", &[("shop", 44)], ServerStatusDto::Online)]);
        let text = describe_star(&sky, 0);
        assert!(text.starts_with("shop, S-01·1, en srv-c1 (En línea), 44 tablas"));
        assert_eq!(cluster_meta(&sky.clusters[0]), "DEVELOPMENT · 12 ms");
    }
}
