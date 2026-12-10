// SPDX-License-Identifier: GPL-3.0-or-later

//! Iconos propios. Cada motor tiene el suyo (monograma y color), sin usar logotipos de terceros.

use arka_db_contract::connection::EngineKindDto;
use leptos::prelude::*;

/// `(clave de color, nombre, monograma)` de un motor.
pub fn engine(kind: EngineKindDto) -> (&'static str, &'static str, &'static str) {
    match kind {
        EngineKindDto::Postgres => ("postgres", "PostgreSQL", "Pg"),
        EngineKindDto::Mysql => ("mysql", "MySQL", "My"),
        EngineKindDto::Mariadb => ("mariadb", "MariaDB", "Ma"),
        EngineKindDto::Sqlite => ("sqlite", "SQLite", "Li"),
        EngineKindDto::Redis => ("redis", "Redis", "Rd"),
        EngineKindDto::Sqlserver => ("sqlserver", "SQL Server", "Ms"),
        EngineKindDto::Mongodb => ("mongodb", "MongoDB", "Mo"),
        EngineKindDto::Influxdb => ("influxdb", "InfluxDB", "In"),
    }
}

/// Color de identidad: el elegido o el del motor.
pub fn identity(kind: EngineKindDto, color: Option<&str>) -> String {
    match color {
        Some(color) => color.to_owned(),
        None => format!("var(--engine-{}, var(--accent))", engine(kind).0),
    }
}

/// Iconos que se pueden elegir para una conexión: `(clave, clave i18n del nombre, trazo)`.
pub const CUSTOM: [(&str, &str, &str); 8] = [
    (
        "server",
        "icon.server",
        "M4 4h16v6H4zM4 14h16v6H4zM7 7h.01M7 17h.01",
    ),
    (
        "shop",
        "icon.shop",
        "M4 9l1-5h14l1 5M4 9h16M5 9v11h14V9M10 20v-6h4v6",
    ),
    (
        "globe",
        "icon.web",
        "M12 3a9 9 0 100 18 9 9 0 000-18zM3 12h18M12 3c3 3 3 15 0 18M12 3c-3 3-3 15 0 18",
    ),
    (
        "flask",
        "icon.flask",
        "M9 3h6M10 3v6l-5 10h14L14 9V3M7.5 15h9",
    ),
    (
        "star",
        "icon.star",
        "M12 3l2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1-4.4-4.3 6.1-.9z",
    ),
    (
        "building",
        "icon.company",
        "M5 21V4h10v17M15 9h4v12M3 21h18M8 8h4M8 12h4M8 16h4",
    ),
    ("lock", "icon.lock", "M6 11h12v9H6zM9 11V8a3 3 0 016 0v3"),
    ("chart", "icon.chart", "M4 4v16h16M7 15l4-5 3 3 5-7"),
];

/// Icono de una conexión: el elegido o el monograma de su motor.
#[component]
pub fn ConnectionIcon(
    engine_kind: EngineKindDto,
    #[prop(optional_no_strip)] icon: Option<String>,
    #[prop(optional_no_strip)] color: Option<String>,
    #[prop(default = 18)] size: u32,
) -> impl IntoView {
    let (_, name, monogram) = engine(engine_kind);
    let fill = identity(engine_kind, color.as_deref());
    let custom = icon.and_then(|key| CUSTOM.iter().find(|(k, _, _)| *k == key));
    view! {
        <svg
            class="conn-icon"
            width=size
            height=size
            viewBox="0 0 24 24"
            role="img"
            aria-label=name
            style=format!("color:{fill}")
        >
            {match custom {
                Some((_, _, path)) => view! {
                    <path
                        d=*path
                        fill="none"
                        stroke="currentColor"
                        stroke-width="2"
                        stroke-linecap="round"
                        stroke-linejoin="round"
                    ></path>
                }
                .into_any(),
                None => view! {
                    <rect x="1" y="1" width="22" height="22" rx="6" fill="currentColor"></rect>
                    <text class="conn-icon__text" x="12" y="16.5">{monogram}</text>
                }
                .into_any(),
            }}
        </svg>
    }
}
