// SPDX-License-Identifier: GPL-3.0-or-later

//! Paleta de las cartas estelares en canvas: colores y fuentes del tema activo leídos de las
//! custom properties de `tokens.css` (ningún color escrito en Rust).

/// Claves de motor con token `--engine-<clave>`.
pub const ENGINE_KEYS: [&str; 7] = [
    "postgres",
    "mysql",
    "mariadb",
    "sqlite",
    "redis",
    "sqlserver",
    "mongodb",
];

/// Colores y fuentes del tema activo, leídos de `tokens.css`.
#[derive(Debug, Clone, PartialEq)]
pub struct Palette {
    pub bg: String,
    pub grid: String,
    pub line: String,
    pub line_strong: String,
    pub plate: String,
    pub fg1: String,
    pub fg2: String,
    pub fg3: String,
    pub brand: String,
    pub accent: String,
    pub related: String,
    /// Texto en ámbar de relación (más oscuro en el tema claro para AA).
    pub related_ink: String,
    pub rest: String,
    pub font_ui: String,
    pub font_mono: String,
    pub hairline: String,
    pub ok: String,
    pub warn: String,
    pub danger: String,
    pub running: String,
    /// Colores de identidad por motor (`--engine-<clave>`), en el orden de `ENGINE_KEYS`.
    pub engines: Vec<(&'static str, String)>,
    /// Diámetros `--mag-0` … `--mag-5` en px.
    pub magnitudes: [f64; 6],
    /// Diámetros `--sky-mag-0` … `--sky-mag-5` en px (mapa de inicio).
    pub sky_magnitudes: [f64; 6],
}

impl Palette {
    pub fn read(element: &web_sys::Element) -> Self {
        let style =
            web_sys::window().and_then(|window| window.get_computed_style(element).ok().flatten());
        let token = |name: &str| -> String {
            style
                .as_ref()
                .and_then(|style| style.get_property_value(name).ok())
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
                // Sin estilo calculado (no debería ocurrir) se usa el color del texto.
                .unwrap_or_else(|| "currentColor".to_owned())
        };
        let ramp = |prefix: &str, mut out: [f64; 6]| {
            for (level, slot) in out.iter_mut().enumerate() {
                if let Ok(value) = token(&format!("--{prefix}-{level}"))
                    .trim_end_matches("px")
                    .parse::<f64>()
                {
                    *slot = value;
                }
            }
            out
        };
        let magnitudes = ramp("mag", [14.0, 11.0, 9.0, 7.0, 5.0, 3.0]);
        let sky_magnitudes = ramp("sky-mag", [30.0, 21.0, 14.0, 9.0, 5.5, 3.0]);
        Self {
            bg: token("--bg-0"),
            grid: token("--grid-dot"),
            line: token("--line"),
            line_strong: token("--line-strong"),
            plate: token("--bg-1"),
            fg1: token("--fg-1"),
            fg2: token("--fg-2"),
            fg3: token("--fg-3"),
            // La seleccionada es el naranja intenso del tema (en el claro, más profundo).
            brand: token("--accent"),
            accent: token("--accent"),
            related: token("--related"),
            related_ink: token("--related-ink"),
            rest: token("--rest"),
            font_ui: token("--font-ui"),
            font_mono: token("--font-mono"),
            hairline: token("--hairline"),
            ok: token("--ok"),
            warn: token("--warn"),
            danger: token("--danger"),
            running: token("--running"),
            engines: ENGINE_KEYS
                .iter()
                .map(|key| (*key, token(&format!("--engine-{key}"))))
                .collect(),
            magnitudes,
            sky_magnitudes,
        }
    }

    /// Color de identidad de un motor por su clave (`postgres`, `mysql`…); el acento si no
    /// hay token para él.
    pub fn engine(&self, key: &str) -> &str {
        self.engines
            .iter()
            .find(|(candidate, _)| *candidate == key)
            .map_or(self.accent.as_str(), |(_, color)| color.as_str())
    }
}
