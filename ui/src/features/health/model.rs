// SPDX-License-Identifier: GPL-3.0-or-later

//! Lógica pura del panel de salud (F-15.1/F-15.2): formato, huecos de métricas,
//! sparklines e histórico de muestras. No conoce Tauri, la red ni el motor.

use arka_db_contract::health::{
    HealthSnapshotDto, MetricGapDto, MetricGapReasonDto, QueryStatDto, QueryStatOrderDto,
    QueryStatSourceDto, SizeScopeDto, SizeStatDto,
};

use crate::i18n::{t, tf};

/// Clave de una métrica que el motor puede declarar no disponible.
pub const METRIC_CONNECTIONS: &str = "connections";
pub const METRIC_ACTIVITY: &str = "activity";
pub const METRIC_SIZES: &str = "sizes";
pub const METRIC_LOCKS: &str = "locks";
pub const METRIC_CACHE: &str = "cache";
pub const METRIC_UPTIME: &str = "uptime";

/// Texto de relleno: nunca se sustituye una métrica ausente por un cero.
pub const GAP: &str = "—";

/// Motivo legible de un hueco de métrica.
pub fn gap_reason_label(reason: MetricGapReasonDto) -> &'static str {
    match reason {
        MetricGapReasonDto::Permission => t("health.gap.permission"),
        MetricGapReasonDto::Unsupported => t("health.gap.unsupported"),
        MetricGapReasonDto::Timeout => t("health.gap.timeout"),
    }
}

/// Hueco declarado para una métrica concreta, si el motor lo reportó.
pub fn gap_for<'a>(gaps: &'a [MetricGapDto], metric: &str) -> Option<&'a MetricGapDto> {
    gaps.iter().find(|gap| gap.metric == metric)
}

/// Tooltip de un hueco: motivo + mensaje del motor.
pub fn gap_tooltip(gap: &MetricGapDto) -> String {
    format!(
        "{GAP} {} · {}: {}",
        gap.metric,
        gap_reason_label(gap.reason),
        gap.message
    )
}

/// Valor de una métrica: `—` cuando hay hueco, aunque la cifra parezca válida.
pub fn metric_or_gap(value: Option<String>, gap: Option<&MetricGapDto>) -> String {
    match gap {
        Some(_) => GAP.to_owned(),
        None => value.unwrap_or_else(|| GAP.to_owned()),
    }
}

/// Título accesible de una métrica con hueco.
pub fn metric_title(value: &str, gap: Option<&MetricGapDto>) -> String {
    match gap {
        Some(gap) => gap_tooltip(gap),
        None => value.to_owned(),
    }
}

fn decimal(value: f64) -> String {
    let text = format!("{value:.1}");
    if let Some(integer) = text.strip_suffix(".0") {
        integer.to_owned()
    } else {
        crate::i18n::decimal_separator(&text)
    }
}

/// Bytes en unidades binarias con coma decimal: `900 B`, `1,5 KB`, `2,4 GB`.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{} {}", decimal(value), UNITS[unit])
    }
}

/// Milisegundos con unidad adecuada: `<1 ms`, `42 ms`, `1,2 s`, `1,5 min`.
pub fn format_millis(ms: f64) -> String {
    if !ms.is_finite() || ms < 0.0 {
        return GAP.to_owned();
    }
    if ms < 1.0 {
        return "<1 ms".to_owned();
    }
    if ms < 1_000.0 {
        return format!("{ms:.0} ms");
    }
    let seconds = ms / 1_000.0;
    if seconds < 60.0 {
        return format!("{} s", decimal(seconds));
    }
    format!("{} min", decimal(seconds / 60.0))
}

/// Uptime compacto: `45 s`, `3 min`, `4d 12h`. Un hueco siempre es `—`.
pub fn format_uptime(seconds: Option<u64>) -> String {
    let Some(total) = seconds else {
        return GAP.to_owned();
    };
    let days = total / 86_400;
    let hours = (total % 86_400) / 3_600;
    let minutes = (total % 3_600) / 60;
    if days > 0 {
        if hours > 0 {
            format!("{days}d {hours}h")
        } else {
            format!("{days}d")
        }
    } else if hours > 0 {
        if minutes > 0 {
            format!("{hours}h {minutes}m")
        } else {
            format!("{hours}h")
        }
    } else if minutes > 0 {
        format!("{minutes} min")
    } else {
        format!("{total} s")
    }
}

/// Porcentaje con coma decimal: `98,7 %`; los enteros no muestran decimales.
pub fn format_percent(ratio: f64) -> String {
    if !ratio.is_finite() {
        return GAP.to_owned();
    }
    let percent = (ratio * 100.0).clamp(0.0, 100.0);
    format!("{} %", decimal(percent))
}

/// Entero con separador de miles: `12.400`.
pub fn format_count(value: u64) -> String {
    let digits = value.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(ch);
    }
    grouped
}

/// Cifra compacta para tarjetas estrechas: hasta `99.999` exacta; después `150 k`, `1,8 M`,
/// `9,4 G` (con una cifra decimal solo por debajo de 100). La cifra exacta va en el `title`.
pub fn format_compact(value: u64) -> String {
    if value < 100_000 {
        return format_count(value);
    }
    const UNITS: [&str; 6] = ["k", "M", "G", "T", "P", "E"];
    let mut scaled = value as f64 / 1_000.0;
    let mut unit = 0;
    // Redondeo primero: 999.950 es «1 M», no «1000 k».
    while unit < UNITS.len() - 1 && scaled.round() >= 1_000.0 {
        scaled /= 1_000.0;
        unit += 1;
    }
    if scaled >= 100.0 {
        format!("{scaled:.0} {}", UNITS[unit])
    } else {
        format!("{} {}", decimal(scaled), UNITS[unit])
    }
}

/// Texto de «última vez» relativo a `now_ms`; `—` si no hay dato.
pub fn last_seen_text(last_seen: Option<i64>, now_ms: i64) -> String {
    let Some(last_seen) = last_seen else {
        return GAP.to_owned();
    };
    let delta = now_ms.saturating_sub(last_seen);
    if delta <= 0 {
        return t("health.ago.now").to_owned();
    }
    let seconds = delta / 1_000;
    let (key, value) = if seconds < 60 {
        ("health.ago.seconds", seconds)
    } else if seconds < 3_600 {
        ("health.ago.minutes", seconds / 60)
    } else if seconds < 86_400 {
        ("health.ago.hours", seconds / 3_600)
    } else {
        ("health.ago.days", seconds / 86_400)
    };
    tf(key, &[("value", &value.to_string())])
}

/// SQL truncado por caracteres con elipsis; el título conserva el texto completo.
pub fn truncate_chars(text: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let mut chars = text.chars();
    let mut out: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

/// Título completo de una consulta: el SQL redactado, sin truncar.
pub fn query_title(stat: &QueryStatDto) -> String {
    stat.sql_redacted.clone()
}

/// Contexto de una consulta para el tooltip: usuario, base y fuente.
pub fn query_meta(stat: &QueryStatDto) -> String {
    let mut parts = Vec::new();
    if let Some(user) = &stat.user {
        parts.push(user.clone());
    }
    if let Some(database) = &stat.database {
        parts.push(database.clone());
    }
    parts.push(source_label(stat.source).to_owned());
    parts.join(" · ")
}

/// Etiqueta visible de la fuente de estadísticas.
pub fn source_label(source: QueryStatSourceDto) -> &'static str {
    match source {
        QueryStatSourceDto::Activity => t("health.source.activity"),
        QueryStatSourceDto::Statements => t("health.source.statements"),
        QueryStatSourceDto::Slowlog => "Slowlog",
        QueryStatSourceDto::Local => "Local",
    }
}

/// Estado del snapshot con icono y texto (nunca solo color).
pub fn status_symbol(status: arka_db_contract::health::HealthStatusDto) -> &'static str {
    match status {
        arka_db_contract::health::HealthStatusDto::Online => "●",
        arka_db_contract::health::HealthStatusDto::Error => "✕",
    }
}

pub fn status_label(status: arka_db_contract::health::HealthStatusDto) -> &'static str {
    match status {
        arka_db_contract::health::HealthStatusDto::Online => t("map.status.online"),
        arka_db_contract::health::HealthStatusDto::Error => "Error",
    }
}

pub fn status_class(status: arka_db_contract::health::HealthStatusDto) -> &'static str {
    match status {
        arka_db_contract::health::HealthStatusDto::Online => "health-dot--online",
        arka_db_contract::health::HealthStatusDto::Error => "health-dot--error",
    }
}

/// Ventana temporal del listado de consultas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Window {
    Hour,
    Day,
    Week,
}

impl Window {
    pub const ALL: [Window; 3] = [Window::Hour, Window::Day, Window::Week];

    pub fn minutes(self) -> u32 {
        match self {
            Window::Hour => 60,
            Window::Day => 24 * 60,
            Window::Week => 7 * 24 * 60,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Window::Hour => "1 h",
            Window::Day => "24 h",
            Window::Week => "7 d",
        }
    }

    pub fn from_minutes(minutes: u32) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|window| window.minutes() == minutes)
    }
}

/// Criterios de orden del listado, en el orden de las pestañas.
pub const ORDERS: [QueryStatOrderDto; 4] = [
    QueryStatOrderDto::Recent,
    QueryStatOrderDto::Slowest,
    QueryStatOrderDto::Frequent,
    QueryStatOrderDto::Rows,
];

pub fn order_label(order: QueryStatOrderDto) -> &'static str {
    match order {
        QueryStatOrderDto::Recent => t("health.order.recent"),
        QueryStatOrderDto::Slowest => t("health.order.slowest"),
        QueryStatOrderDto::Frequent => t("health.order.frequent"),
        QueryStatOrderDto::Rows => t("health.order.rows"),
    }
}

/// Tamaño de la base de datos, si el motor lo reporta.
pub fn database_size(sizes: &[SizeStatDto]) -> Option<&SizeStatDto> {
    sizes
        .iter()
        .find(|size| size.scope == SizeScopeDto::Database)
}

/// Tablas más grandes, de mayor a menor, acotadas a `limit`.
pub fn top_tables(sizes: &[SizeStatDto], limit: usize) -> Vec<&SizeStatDto> {
    let mut tables: Vec<&SizeStatDto> = sizes
        .iter()
        .filter(|size| size.scope == SizeScopeDto::Table)
        .collect();
    tables.sort_by_key(|size| std::cmp::Reverse(size.bytes));
    tables.truncate(limit);
    tables
}

/// Muestra del histórico para una sparkline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    pub latency_ms: u32,
    pub connections: u64,
    pub active: u64,
}

/// Histórico acotado de muestras de salud (últimas 20).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    samples: Vec<Sample>,
}

impl History {
    pub const CAPACITY: usize = 20;

    pub fn push(&mut self, sample: Sample) {
        if self.samples.len() == Self::CAPACITY {
            self.samples.remove(0);
        }
        self.samples.push(sample);
    }

    pub fn from_snapshot(snapshot: &HealthSnapshotDto) -> Sample {
        Sample {
            latency_ms: snapshot.latency_ms,
            connections: snapshot.connections.current,
            active: snapshot.activity.active,
        }
    }

    pub fn samples(&self) -> &[Sample] {
        &self.samples
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn latency(&self) -> Vec<f64> {
        self.samples
            .iter()
            .map(|sample| f64::from(sample.latency_ms))
            .collect()
    }

    pub fn connections(&self) -> Vec<f64> {
        self.samples
            .iter()
            .map(|sample| sample.connections as f64)
            .collect()
    }

    pub fn active(&self) -> Vec<f64> {
        self.samples
            .iter()
            .map(|sample| sample.active as f64)
            .collect()
    }
}

/// Ruta SVG de una sparkline, sin ejes ni relleno.
///
/// Los valores se normalizan entre el mínimo y el máximo; una serie constante queda centrada
/// y una muestra única se coloca en el centro. Una serie vacía o un tamaño inválido no pinta.
pub fn sparkline_path(samples: &[f64], width: f64, height: f64) -> String {
    if width <= 0.0 || height <= 0.0 || !width.is_finite() || !height.is_finite() {
        return String::new();
    }
    let values: Vec<f64> = samples
        .iter()
        .copied()
        .filter(|value| value.is_finite())
        .collect();
    if values.is_empty() {
        return String::new();
    }

    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let range = max - min;
    let last = (values.len() - 1).max(1) as f64;

    values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let x = if values.len() == 1 {
                width / 2.0
            } else {
                index as f64 / last * width
            };
            let y = if range.abs() <= f64::EPSILON {
                height / 2.0
            } else {
                height - (value - min) / range * height
            };
            let command = if index == 0 { "M" } else { "L" };
            format!("{command}{x:.1},{y:.1}")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parte un texto en tramos numéricos y de texto para pintar solo las cifras en mono
/// (`7 activas` → `7` en mono + ` activas` en la sans). Un tramo numérico empieza por un
/// dígito y admite separadores de miles/decimales entre dígitos (`1.244`, `19,6`).
pub fn numeric_runs(text: &str) -> Vec<(String, bool)> {
    let chars: Vec<char> = text.chars().collect();
    let mut runs: Vec<(String, bool)> = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let numeric = chars[index].is_ascii_digit();
        let mut run = String::new();
        while index < chars.len() {
            let c = chars[index];
            let joins = numeric
                && matches!(c, '.' | ',')
                && chars.get(index + 1).is_some_and(char::is_ascii_digit)
                && !run.is_empty();
            if (c.is_ascii_digit() || joins) == numeric {
                run.push(c);
                index += 1;
            } else {
                break;
            }
        }
        runs.push((run, numeric));
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lectura operativa: solo las cifras van en mono, el texto en la sans.
    #[test]
    fn f_15_1_only_numbers_are_monospaced() {
        let runs = |text: &str| numeric_runs(text);
        assert_eq!(
            runs("7 activas"),
            vec![("7".to_owned(), true), (" activas".to_owned(), false)]
        );
        assert_eq!(
            runs("19,6 GB"),
            vec![("19,6".to_owned(), true), (" GB".to_owned(), false)]
        );
        assert_eq!(
            runs("39 / 200"),
            vec![
                ("39".to_owned(), true),
                (" / ".to_owned(), false),
                ("200".to_owned(), true)
            ]
        );
        assert_eq!(runs("1.244"), vec![("1.244".to_owned(), true)]);
        assert_eq!(runs("—"), vec![("—".to_owned(), false)]);
        assert_eq!(
            runs("v1."),
            vec![
                ("v".to_owned(), false),
                ("1".to_owned(), true),
                (".".to_owned(), false)
            ]
        );
        assert!(runs("").is_empty());
    }
    use arka_db_contract::health::{
        CacheStatsDto, ConnectionStatsDto, HealthStatusDto, QueryActivityDto,
    };

    fn gap(metric: &str) -> MetricGapDto {
        MetricGapDto {
            metric: metric.to_owned(),
            reason: MetricGapReasonDto::Permission,
            message: "falta el rol pg_monitor".to_owned(),
        }
    }

    fn stat(sql: &str) -> QueryStatDto {
        QueryStatDto {
            fingerprint: "fp".to_owned(),
            sql_redacted: sql.to_owned(),
            calls: 3,
            total_ms: 30.0,
            mean_ms: 10.0,
            max_ms: 12.0,
            rows: 8,
            user: Some("app".to_owned()),
            database: Some("shop".to_owned()),
            first_seen: Some(0),
            last_seen: Some(1_000),
            source: QueryStatSourceDto::Statements,
        }
    }

    #[test]
    fn f_15_1_big_counts_are_compact_and_never_truncated() {
        assert_eq!(format_compact(0), "0");
        assert_eq!(format_compact(48_220), "48.220");
        assert_eq!(format_compact(99_999), "99.999");
        assert_eq!(format_compact(150_000), "150 k");
        assert_eq!(format_compact(1_804_221), "1,8 M");
        assert_eq!(format_compact(48_220_337), "48,2 M");
        assert_eq!(format_compact(412_004_118), "412 M");
        assert_eq!(format_compact(9_412_004_118), "9,4 G");
        // Nunca más de cinco caracteres de cifra: cabe en la tarjeta sin «…».
        for value in [123_456_789_012u64, 999_999, 999_949_999, u64::MAX] {
            let text = format_compact(value);
            let digits = text.split(' ').next().unwrap_or_default();
            assert!(digits.chars().count() <= 5, "{value} → {text}");
        }
    }

    #[test]
    fn f_15_1_bytes_use_binary_units_and_spanish_decimal_comma() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(900), "900 B");
        assert_eq!(format_bytes(1_024), "1 KB");
        assert_eq!(format_bytes(1_536), "1,5 KB");
        assert_eq!(format_bytes(1_782_579), "1,7 MB");
        assert_eq!(format_bytes(2_576_980_378), "2,4 GB");
    }

    #[test]
    fn f_15_1_millis_uptime_and_percent_are_human_readable() {
        assert_eq!(format_millis(0.4), "<1 ms");
        assert_eq!(format_millis(42.0), "42 ms");
        assert_eq!(format_millis(1_200.0), "1,2 s");
        assert_eq!(format_millis(90_000.0), "1,5 min");
        assert_eq!(format_millis(f64::NAN), GAP);

        assert_eq!(format_uptime(Some(45)), "45 s");
        assert_eq!(format_uptime(Some(180)), "3 min");
        assert_eq!(format_uptime(Some(388_800)), "4d 12h");
        assert_eq!(format_uptime(None), GAP);

        assert_eq!(format_percent(0.987), "98,7 %");
        assert_eq!(format_percent(1.0), "100 %");
        assert_eq!(format_percent(0.5), "50 %");
        assert_eq!(format_percent(f64::INFINITY), GAP);
    }

    #[test]
    fn f_15_1_counts_and_relative_times_do_not_invent_data() {
        assert_eq!(format_count(12_400), "12.400");
        assert_eq!(format_count(42), "42");

        assert_eq!(last_seen_text(Some(95_000), 100_000), "hace 5 s");
        assert_eq!(last_seen_text(Some(0), 120_000), "hace 2 min");
        assert_eq!(last_seen_text(Some(0), 7_200_000), "hace 2 h");
        assert_eq!(last_seen_text(Some(0), 172_800_000), "hace 2 d");
        assert_eq!(last_seen_text(None, 100_000), GAP);
        assert_eq!(last_seen_text(Some(200_000), 100_000), "ahora");
    }

    #[test]
    fn f_15_1_metric_gaps_render_a_dash_with_the_reason_never_a_zero() {
        let gaps = [gap(METRIC_CONNECTIONS)];

        let found = gap_for(&gaps, METRIC_CONNECTIONS);
        assert_eq!(metric_or_gap(Some("18".to_owned()), found), GAP);
        assert_eq!(metric_or_gap(None, found), GAP);
        assert_eq!(metric_or_gap(None, None), GAP);
        assert_eq!(metric_or_gap(Some("0".to_owned()), None), "0");
        assert!(metric_title("18", found).contains("sin permiso"));
        assert!(metric_title("18", found).contains("pg_monitor"));
        assert_eq!(metric_title("18", None), "18");

        assert!(gap_for(&gaps, METRIC_LOCKS).is_none());
        assert_eq!(
            gap_reason_label(MetricGapReasonDto::Unsupported),
            "no soportado"
        );
        assert_eq!(
            gap_reason_label(MetricGapReasonDto::Timeout),
            "tiempo agotado"
        );
    }

    #[test]
    fn f_15_1_history_keeps_the_last_twenty_samples() {
        let mut history = History::default();
        for index in 0..25 {
            history.push(Sample {
                latency_ms: index,
                connections: u64::from(index) + 10,
                active: 3,
            });
        }
        assert_eq!(history.len(), History::CAPACITY);
        assert_eq!(history.samples()[0].latency_ms, 5);
        assert_eq!(history.latency().len(), History::CAPACITY);
        assert_eq!(history.connections().last(), Some(&34.0));
        assert_eq!(history.active(), vec![3.0; History::CAPACITY]);
    }

    #[test]
    fn f_15_1_sparkline_path_normalizes_samples_safely() {
        assert!(sparkline_path(&[], 100.0, 40.0).is_empty());
        assert!(sparkline_path(&[1.0], 0.0, 40.0).is_empty());
        assert_eq!(sparkline_path(&[5.0], 100.0, 40.0), "M50.0,20.0");
        assert_eq!(
            sparkline_path(&[0.0, 10.0], 100.0, 40.0),
            "M0.0,40.0 L100.0,0.0"
        );
        assert_eq!(
            sparkline_path(&[2.0, 2.0, 2.0], 100.0, 40.0),
            "M0.0,20.0 L50.0,20.0 L100.0,20.0"
        );
        // Los valores no finitos se ignoran y no rompen la ruta.
        assert_eq!(
            sparkline_path(&[0.0, f64::NAN, 10.0], 100.0, 40.0),
            "M0.0,40.0 L100.0,0.0"
        );
    }

    #[test]
    fn f_15_2_query_titles_keep_the_full_sql_while_rows_truncate() {
        let long = "SELECT id, email, created_at FROM customers WHERE id = $1";
        let query = stat(long);

        assert_eq!(query_title(&query), long);
        assert_eq!(truncate_chars(long, 10), "SELECT id,…");
        assert_eq!(truncate_chars("short", 10), "short");
        assert_eq!(truncate_chars("short", 0), "");
        assert_eq!(query_meta(&query), "app · shop · Estadísticas");
        assert_eq!(source_label(QueryStatSourceDto::Local), "Local");
        assert_eq!(order_label(QueryStatOrderDto::Slowest), "Lentas");
    }

    #[test]
    fn f_15_2_windows_and_orders_map_to_contract_values() {
        assert_eq!(Window::Hour.minutes(), 60);
        assert_eq!(Window::Day.minutes(), 1_440);
        assert_eq!(Window::Week.minutes(), 10_080);
        assert_eq!(Window::from_minutes(1_440), Some(Window::Day));
        assert_eq!(Window::from_minutes(5), None);
        assert_eq!(ORDERS.len(), 4);
        assert_eq!(ORDERS[0], QueryStatOrderDto::Recent);
    }

    #[test]
    fn f_15_1_status_and_sizes_have_text_and_a_fallback() {
        assert_eq!(status_symbol(HealthStatusDto::Online), "●");
        assert_eq!(status_label(HealthStatusDto::Error), "Error");
        assert_eq!(status_class(HealthStatusDto::Online), "health-dot--online");

        let sizes = vec![
            SizeStatDto {
                scope: SizeScopeDto::Database,
                name: "shop".to_owned(),
                bytes: 2_400,
                growth_bytes: None,
            },
            SizeStatDto {
                scope: SizeScopeDto::Table,
                name: "small".to_owned(),
                bytes: 10,
                growth_bytes: None,
            },
            SizeStatDto {
                scope: SizeScopeDto::Table,
                name: "orders".to_owned(),
                bytes: 900,
                growth_bytes: None,
            },
        ];
        assert_eq!(
            database_size(&sizes).map(|size| size.name.as_str()),
            Some("shop")
        );
        assert_eq!(top_tables(&sizes, 1)[0].name, "orders");
        assert!(top_tables(&sizes, 0).is_empty());
    }

    #[test]
    fn f_15_1_snapshot_sample_maps_connection_and_activity_metrics() {
        let snapshot = HealthSnapshotDto {
            connection: "c1".to_owned(),
            engine: arka_db_contract::connection::EngineKindDto::Postgres,
            captured_at_unix_ms: 0,
            status: HealthStatusDto::Online,
            latency_ms: 12,
            server_version: "16.1".to_owned(),
            uptime_seconds: None,
            connections: ConnectionStatsDto {
                current: 18,
                ..ConnectionStatsDto::default()
            },
            activity: QueryActivityDto {
                active: 4,
                ..QueryActivityDto::default()
            },
            sizes: Vec::new(),
            locks: Vec::new(),
            cache: Some(CacheStatsDto {
                hit_ratio: 0.99,
                blocks_hit: 1,
                blocks_read: 0,
            }),
            table_usage: Vec::new(),
            unavailable: Vec::new(),
        };
        let sample = History::from_snapshot(&snapshot);
        assert_eq!(sample.latency_ms, 12);
        assert_eq!(sample.connections, 18);
        assert_eq!(sample.active, 4);
    }
}
