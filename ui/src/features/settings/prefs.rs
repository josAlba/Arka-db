// SPDX-License-Identifier: GPL-3.0-or-later

//! Preferencias de apariencia y editor: normalización, validación y aplicación al DOM.
//!
//! La UI no guarda nada por su cuenta: lee `SettingsDto` y escribe `SavePreferences`; el
//! backend valida y persiste. Este módulo solo decide cómo se ve la preferencia ya cargada.

use arka_db_contract::assistant::{SavePreferences, SettingsDto};
use wasm_bindgen::JsCast;

use crate::i18n::Language;

pub const FONT_MIN: u32 = 12;
pub const FONT_MAX: u32 = 24;
pub const ROW_LIMIT_MIN: u32 = 100;
pub const ROW_LIMIT_MAX: u32 = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Dark,
    Light,
    System,
}

impl Theme {
    pub fn from_code(code: &str) -> Self {
        match code.trim().to_ascii_lowercase().as_str() {
            "light" => Self::Light,
            "system" => Self::System,
            _ => Self::Dark,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
            Self::System => "system",
        }
    }

    /// Tema efectivo que se escribe en `data-theme`. `system` consulta al sistema operativo;
    /// si no se puede saber, se prefiere oscuro, el tema de marca por defecto.
    pub fn resolved(self, prefers_light: bool) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
            Self::System if prefers_light => "light",
            Self::System => "dark",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Density {
    Comfortable,
    Compact,
}

impl Density {
    pub fn from_code(code: &str) -> Self {
        match code.trim().to_ascii_lowercase().as_str() {
            "compact" => Self::Compact,
            _ => Self::Comfortable,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Comfortable => "comfortable",
            Self::Compact => "compact",
        }
    }
}

/// Preferencias ya normalizadas. Nunca contiene secretos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preferences {
    pub theme: Theme,
    pub reduce_motion: bool,
    pub density: Density,
    pub language: Language,
    pub editor_font_size: u32,
    pub row_limit: u32,
    pub statement_timeout_ms: u32,
}

impl Preferences {
    /// Normaliza lo que llega del backend. Un payload antiguo o con valores fuera de rango
    /// no rompe la UI: se usan los límites seguros del contrato.
    pub fn from_settings(settings: &SettingsDto) -> Self {
        Self {
            theme: Theme::from_code(&settings.theme),
            reduce_motion: settings.reduce_motion,
            density: Density::from_code(&settings.density),
            language: Language::from_code(&settings.language),
            editor_font_size: settings.editor_font_size.clamp(FONT_MIN, FONT_MAX),
            row_limit: settings.row_limit.clamp(ROW_LIMIT_MIN, ROW_LIMIT_MAX),
            statement_timeout_ms: settings.statement_timeout_ms,
        }
    }

    /// `(max_rows, statement_timeout_ms)` para `query.execute` (#46). El núcleo vuelve a acotar.
    pub fn execution_limits(self) -> (Option<u32>, Option<u32>) {
        (
            Some(self.row_limit),
            (self.statement_timeout_ms > 0).then_some(self.statement_timeout_ms),
        )
    }

    /// Mensaje listo para el comando. El backend vuelve a validar.
    pub fn command(self) -> SavePreferences {
        SavePreferences {
            theme: self.theme.code().to_owned(),
            reduce_motion: self.reduce_motion,
            density: self.density.code().to_owned(),
            language: self.language.code().to_owned(),
            editor_font_size: self.editor_font_size,
            row_limit: self.row_limit,
            statement_timeout_ms: self.statement_timeout_ms,
        }
    }
}

impl Default for Preferences {
    fn default() -> Self {
        Self::from_settings(&SettingsDto::default())
    }
}

/// Estado exacto que se escribe en `<html>`. Separado del DOM para poder probarlo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DomState {
    pub theme: &'static str,
    pub density: &'static str,
    pub reduce_motion: bool,
    pub editor_font_size: u32,
    pub language: &'static str,
}

impl DomState {
    pub fn from_preferences(preferences: &Preferences, prefers_light: bool) -> Self {
        Self {
            theme: preferences.theme.resolved(prefers_light),
            density: preferences.density.code(),
            reduce_motion: preferences.reduce_motion,
            editor_font_size: preferences.editor_font_size,
            language: preferences.language.code(),
        }
    }
}

/// Valida el tamaño de fuente del editor (12..=24).
pub fn font_error(size: u32) -> Option<&'static str> {
    (!(FONT_MIN..=FONT_MAX).contains(&size)).then_some("settings.error.font")
}

/// Valida el límite de filas (100..=100000).
pub fn row_limit_error(limit: u32) -> Option<&'static str> {
    (!(ROW_LIMIT_MIN..=ROW_LIMIT_MAX).contains(&limit)).then_some("settings.error.row_limit")
}

/// Parsea un entero obligatorio; distingue «vacío/no numérico» de «fuera de rango».
pub fn parse_required(text: &str) -> Result<u32, &'static str> {
    text.trim()
        .parse::<u32>()
        .map_err(|_| "settings.error.number")
}

/// Aplica la preferencia a `<html>`: tema, densidad, movimiento, idioma y tamaño de fuente.
pub fn apply(preferences: &Preferences) {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    let Some(root) = document.document_element() else {
        return;
    };

    let state = DomState::from_preferences(preferences, prefers_light());
    let _ = root.set_attribute("data-theme", state.theme);
    let _ = root.set_attribute("data-density", state.density);
    let _ = root.set_attribute("data-reduce-motion", &state.reduce_motion.to_string());
    // Reutiliza los presets de tokens.css, que ya neutralizan las curvas de movimiento.
    let _ = root.set_attribute(
        "data-motion",
        if state.reduce_motion {
            "reduced"
        } else {
            "full"
        },
    );
    let _ = root.set_attribute("lang", state.language);

    if let Ok(root) = root.dyn_into::<web_sys::HtmlElement>() {
        let _ = root.style().set_property(
            "--editor-font-size",
            &format!("{}px", state.editor_font_size),
        );
    }
}

/// `true` si el sistema operativo prefiere un fondo claro. Sin API, se queda en oscuro.
pub fn prefers_light() -> bool {
    web_sys::window()
        .and_then(|window| {
            window
                .match_media("(prefers-color-scheme: light)")
                .ok()
                .flatten()
        })
        .is_some_and(|query| query.matches())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(theme: &str, density: &str, language: &str, font: u32, rows: u32) -> SettingsDto {
        SettingsDto {
            theme: theme.to_owned(),
            density: density.to_owned(),
            language: language.to_owned(),
            editor_font_size: font,
            row_limit: rows,
            ..SettingsDto::default()
        }
    }

    #[test]
    fn f_13_default_preferences_are_the_safe_contract_defaults() {
        let preferences = Preferences::default();
        assert_eq!(preferences.theme, Theme::Dark);
        assert!(!preferences.reduce_motion);
        assert_eq!(preferences.density, Density::Comfortable);
        assert_eq!(preferences.language, Language::Es);
        assert_eq!(preferences.editor_font_size, 13);
        assert_eq!(preferences.row_limit, 10_000);
        assert_eq!(preferences.statement_timeout_ms, 0);
    }

    /// #46 · «Límite de filas» y «Timeout de sentencia» viajan en cada ejecución; 0 = sin timeout.
    #[test]
    fn f_07_2_execution_limits_come_from_the_saved_preferences() {
        let mut preferences = Preferences::default();
        assert_eq!(preferences.execution_limits(), (Some(10_000), None));

        preferences.row_limit = 250;
        preferences.statement_timeout_ms = 30_000;
        assert_eq!(preferences.execution_limits(), (Some(250), Some(30_000)));
    }

    #[test]
    fn f_13_an_old_payload_without_preferences_still_loads_safe_defaults() {
        let old: SettingsDto =
            serde_json::from_str(r#"{"displayName":"Ada"}"#).expect("deserializa payload antiguo");
        let preferences = Preferences::from_settings(&old);
        assert_eq!(preferences, Preferences::default());
        assert_eq!(preferences.theme, Theme::Dark);
        assert_eq!(preferences.density, Density::Comfortable);
        assert_eq!(preferences.language, Language::Es);
        assert_eq!(preferences.editor_font_size, 13);
        assert_eq!(preferences.row_limit, 10_000);
        assert_eq!(preferences.statement_timeout_ms, 0);
    }

    #[test]
    fn f_13_unknown_or_old_values_are_normalized_without_panicking() {
        let old = settings("", "wide", "fr", 0, 0);
        let preferences = Preferences::from_settings(&old);
        assert_eq!(preferences.theme, Theme::Dark);
        assert_eq!(preferences.density, Density::Comfortable);
        assert_eq!(preferences.language, Language::Es);
        assert_eq!(preferences.editor_font_size, FONT_MIN);
        assert_eq!(preferences.row_limit, ROW_LIMIT_MIN);

        let huge = settings("light", "compact", "en", 99, u32::MAX);
        let preferences = Preferences::from_settings(&huge);
        assert_eq!(preferences.theme, Theme::Light);
        assert_eq!(preferences.density, Density::Compact);
        assert_eq!(preferences.language, Language::En);
        assert_eq!(preferences.editor_font_size, FONT_MAX);
        assert_eq!(preferences.row_limit, ROW_LIMIT_MAX);
    }

    #[test]
    fn f_13_system_theme_resolves_with_the_system_preference() {
        assert_eq!(Theme::Dark.resolved(true), "dark");
        assert_eq!(Theme::Light.resolved(false), "light");
        assert_eq!(Theme::System.resolved(true), "light");
        assert_eq!(Theme::System.resolved(false), "dark");
        assert_eq!(Theme::from_code("system"), Theme::System);
        assert_eq!(Theme::from_code("LIGHT"), Theme::Light);
    }

    #[test]
    fn f_13_dom_state_carries_theme_density_motion_and_font() {
        let preferences = Preferences {
            theme: Theme::System,
            reduce_motion: true,
            density: Density::Compact,
            language: Language::En,
            editor_font_size: 18,
            row_limit: 500,
            statement_timeout_ms: 1_000,
        };
        let state = DomState::from_preferences(&preferences, true);
        assert_eq!(state.theme, "light");
        assert_eq!(state.density, "compact");
        assert!(state.reduce_motion);
        assert_eq!(state.editor_font_size, 18);
        assert_eq!(state.language, "en");
    }

    #[test]
    fn f_13_font_row_and_timeout_validation_uses_the_contract_ranges() {
        assert_eq!(font_error(FONT_MIN), None);
        assert_eq!(font_error(FONT_MAX), None);
        assert_eq!(font_error(FONT_MIN - 1), Some("settings.error.font"));
        assert_eq!(font_error(FONT_MAX + 1), Some("settings.error.font"));

        assert_eq!(row_limit_error(ROW_LIMIT_MIN), None);
        assert_eq!(row_limit_error(ROW_LIMIT_MAX), None);
        assert_eq!(
            row_limit_error(ROW_LIMIT_MIN - 1),
            Some("settings.error.row_limit")
        );
        assert_eq!(
            row_limit_error(ROW_LIMIT_MAX + 1),
            Some("settings.error.row_limit")
        );

        // 0 es válido: significa «sin timeout».
        assert_eq!(parse_required("0"), Ok(0));
        assert_eq!(parse_required(" 30000 "), Ok(30_000));
        assert_eq!(parse_required(""), Err("settings.error.number"));
        assert_eq!(parse_required("treinta"), Err("settings.error.number"));
    }

    #[test]
    fn f_13_command_keeps_every_preference_and_serializes_in_camel_case() {
        let preferences = Preferences {
            theme: Theme::Light,
            reduce_motion: true,
            density: Density::Compact,
            language: Language::En,
            editor_font_size: 16,
            row_limit: 2_000,
            statement_timeout_ms: 30_000,
        };
        let command = preferences.command();
        assert_eq!(command.theme, "light");
        assert!(command.reduce_motion);
        assert_eq!(command.density, "compact");
        assert_eq!(command.language, "en");
        assert_eq!(command.editor_font_size, 16);
        assert_eq!(command.row_limit, 2_000);
        assert_eq!(command.statement_timeout_ms, 30_000);
    }
}
