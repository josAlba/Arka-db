// SPDX-License-Identifier: GPL-3.0-or-later

use crate::shared::{AppResult, DomainError};

const MAX_NAME: usize = 60;

fn looks_like_email(email: &str) -> bool {
    let mut parts = email.split('@');
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    !local.is_empty() && domain.contains('.') && !email.contains(char::is_whitespace)
}

/// Perfil local: solo sirve para mostrar nombre y avatar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserProfile {
    display_name: String,
    email: String,
}

impl UserProfile {
    pub fn new(display_name: &str, email: &str) -> AppResult<Self> {
        let display_name = display_name.trim().to_owned();
        if display_name.chars().count() > MAX_NAME {
            return Err(DomainError::new(
                "settings.invalid-name",
                "El nombre admite hasta 60 caracteres",
            ));
        }
        let email = email.trim().to_lowercase();
        if !email.is_empty() && !looks_like_email(&email) {
            return Err(DomainError::new(
                "settings.invalid-email",
                "El correo no tiene un formato válido",
            ));
        }
        Ok(Self {
            display_name,
            email,
        })
    }

    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    pub fn email(&self) -> &str {
        &self.email
    }
}

/// Modelo elegido y su ventana de contexto. La clave vive en el llavero, no aquí.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AiSettings {
    model: Option<String>,
    context_length: Option<u32>,
}

impl AiSettings {
    pub fn new(model: Option<&str>, context_length: Option<u32>) -> AppResult<Self> {
        let model = model.map(str::trim).filter(|model| !model.is_empty());
        if model.is_some_and(|model| model.len() > 200 || model.contains(char::is_whitespace)) {
            return Err(DomainError::new(
                "assistant.invalid-model",
                "El identificador del modelo no es válido",
            ));
        }
        Ok(Self {
            context_length: model.and(context_length),
            model: model.map(str::to_owned),
        })
    }

    pub fn model(&self) -> Option<&str> {
        self.model.as_deref()
    }

    pub fn context_length(&self) -> Option<u32> {
        self.context_length
    }
}

/// Tema visual elegido. El color de identidad no depende de él.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    Dark,
    Light,
    System,
}

impl Theme {
    pub fn new(value: &str) -> AppResult<Self> {
        match value {
            "dark" => Ok(Self::Dark),
            "light" => Ok(Self::Light),
            "system" => Ok(Self::System),
            _ => Err(DomainError::new(
                "settings.invalid-theme",
                "El tema debe ser dark, light o system",
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
            Self::System => "system",
        }
    }
}

/// Densidad de la interfaz: más aire o más datos por pantalla.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
}

impl Density {
    pub fn new(value: &str) -> AppResult<Self> {
        match value {
            "comfortable" => Ok(Self::Comfortable),
            "compact" => Ok(Self::Compact),
            _ => Err(DomainError::new(
                "settings.invalid-density",
                "La densidad debe ser comfortable o compact",
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Comfortable => "comfortable",
            Self::Compact => "compact",
        }
    }
}

/// Idioma de la interfaz. v1 admite español e inglés.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    Spanish,
    English,
}

impl Language {
    pub fn new(value: &str) -> AppResult<Self> {
        match value {
            "es" => Ok(Self::Spanish),
            "en" => Ok(Self::English),
            _ => Err(DomainError::new(
                "settings.invalid-language",
                "El idioma debe ser es o en",
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Spanish => "es",
            Self::English => "en",
        }
    }
}

const DEFAULT_EDITOR_FONT_SIZE: u32 = 13;
const DEFAULT_ROW_LIMIT: u32 = 10_000;
const MIN_EDITOR_FONT_SIZE: u32 = 12;
const MAX_EDITOR_FONT_SIZE: u32 = 24;
const MIN_ROW_LIMIT: u32 = 100;
const MAX_ROW_LIMIT: u32 = 100_000;
const MAX_STATEMENT_TIMEOUT_MS: u32 = 3_600_000;

/// Preferencias de apariencia y del editor. No guardan secretos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preferences {
    theme: Theme,
    reduce_motion: bool,
    density: Density,
    language: Language,
    editor_font_size: u32,
    row_limit: u32,
    statement_timeout_ms: u32,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            reduce_motion: false,
            density: Density::Comfortable,
            language: Language::Spanish,
            editor_font_size: DEFAULT_EDITOR_FONT_SIZE,
            row_limit: DEFAULT_ROW_LIMIT,
            statement_timeout_ms: 0,
        }
    }
}

impl Preferences {
    pub fn new(
        theme: &str,
        reduce_motion: bool,
        density: &str,
        language: &str,
        editor_font_size: u32,
        row_limit: u32,
        statement_timeout_ms: u32,
    ) -> AppResult<Self> {
        if !(MIN_EDITOR_FONT_SIZE..=MAX_EDITOR_FONT_SIZE).contains(&editor_font_size) {
            return Err(DomainError::new(
                "settings.invalid-font",
                "El tamaño de fuente debe estar entre 12 y 24",
            ));
        }
        if !(MIN_ROW_LIMIT..=MAX_ROW_LIMIT).contains(&row_limit) {
            return Err(DomainError::new(
                "settings.invalid-row-limit",
                "El límite de filas debe estar entre 100 y 100000",
            ));
        }
        if statement_timeout_ms > MAX_STATEMENT_TIMEOUT_MS {
            return Err(DomainError::new(
                "settings.invalid-timeout",
                "El tiempo máximo de ejecución no puede superar una hora",
            ));
        }
        Ok(Self {
            theme: Theme::new(theme)?,
            reduce_motion,
            density: Density::new(density)?,
            language: Language::new(language)?,
            editor_font_size,
            row_limit,
            statement_timeout_ms,
        })
    }

    pub fn theme(&self) -> Theme {
        self.theme
    }

    pub fn reduce_motion(&self) -> bool {
        self.reduce_motion
    }

    pub fn density(&self) -> Density {
        self.density
    }

    pub fn language(&self) -> Language {
        self.language
    }

    pub fn editor_font_size(&self) -> u32 {
        self.editor_font_size
    }

    pub fn row_limit(&self) -> u32 {
        self.row_limit
    }

    pub fn statement_timeout_ms(&self) -> u32 {
        self.statement_timeout_ms
    }
}

/// Marca del asistente de primera ejecución. Nace pendiente y solo cambia por sus métodos.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OnboardingState {
    completed: bool,
}

impl OnboardingState {
    pub fn new(completed: bool) -> Self {
        Self { completed }
    }

    pub fn is_complete(&self) -> bool {
        self.completed
    }

    pub fn complete(&mut self) {
        self.completed = true;
    }

    pub fn reset(&mut self) {
        self.completed = false;
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    pub profile: UserProfile,
    pub ai: AiSettings,
    pub preferences: Preferences,
    pub onboarding: OnboardingState,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_11_profile_normalizes_the_email_and_allows_it_to_be_empty() {
        let profile = UserProfile::new("  Ada  ", " Ada@Example.COM ").expect("válido");
        assert_eq!(profile.display_name(), "Ada");
        assert_eq!(profile.email(), "ada@example.com");
        assert_eq!(UserProfile::new("", "").expect("vacío").email(), "");
    }

    #[test]
    fn f_11_profile_rejects_malformed_values() {
        for email in [
            "ada",
            "ada@",
            "@example.com",
            "a b@example.com",
            "a@b@c.com",
        ] {
            let error = UserProfile::new("Ada", email).expect_err(email);
            assert_eq!(error.code(), "settings.invalid-email");
        }
        let error = UserProfile::new(&"x".repeat(61), "").expect_err("largo");
        assert_eq!(error.code(), "settings.invalid-name");
    }

    #[test]
    fn f_11_ai_settings_treat_a_blank_model_as_not_configured() {
        let blank = AiSettings::new(Some("  "), Some(10)).expect("válido");
        assert_eq!((blank.model(), blank.context_length()), (None, None));
        let chosen = AiSettings::new(Some(" vendor/model "), Some(128_000)).expect("válido");
        assert_eq!(chosen.model(), Some("vendor/model"));
        assert_eq!(chosen.context_length(), Some(128_000));
        let error = AiSettings::new(Some("dos palabras"), None).expect_err("espacios");
        assert_eq!(error.code(), "assistant.invalid-model");
    }

    #[test]
    fn f_13_onboarding_starts_pending_and_can_be_completed_and_reset() {
        let mut onboarding = OnboardingState::default();
        assert!(!onboarding.is_complete());

        onboarding.complete();
        assert!(onboarding.is_complete());

        onboarding.reset();
        assert!(!onboarding.is_complete());
    }

    #[test]
    fn f_13_settings_default_to_a_pending_onboarding() {
        assert!(!Settings::default().onboarding.is_complete());
    }

    #[test]
    fn f_13_preferences_default_to_the_comfortable_dark_experience() {
        let preferences = Preferences::default();
        assert_eq!(preferences.theme(), Theme::Dark);
        assert!(!preferences.reduce_motion());
        assert_eq!(preferences.density(), Density::Comfortable);
        assert_eq!(preferences.language(), Language::Spanish);
        assert_eq!(preferences.editor_font_size(), 13);
        assert_eq!(preferences.row_limit(), 10_000);
        assert_eq!(preferences.statement_timeout_ms(), 0);
    }

    #[test]
    fn f_13_preferences_accept_the_supported_values() {
        let preferences =
            Preferences::new("light", true, "compact", "en", 18, 500, 30_000).expect("válidas");
        assert_eq!(preferences.theme(), Theme::Light);
        assert!(preferences.reduce_motion());
        assert_eq!(preferences.density(), Density::Compact);
        assert_eq!(preferences.language(), Language::English);
        assert_eq!(preferences.editor_font_size(), 18);
        assert_eq!(preferences.row_limit(), 500);
        assert_eq!(preferences.statement_timeout_ms(), 30_000);

        let system =
            Preferences::new("system", false, "comfortable", "es", 12, 100, 0).expect("válidas");
        assert_eq!(system.theme(), Theme::System);
        let largest =
            Preferences::new("dark", false, "comfortable", "es", 24, 100_000, 0).expect("válidas");
        assert_eq!(largest.editor_font_size(), 24);
        assert_eq!(largest.row_limit(), 100_000);
    }

    #[test]
    fn f_13_preferences_reject_values_outside_the_contract() {
        assert_eq!(
            Preferences::new("neon", false, "comfortable", "es", 13, 10_000, 0)
                .expect_err("tema")
                .code(),
            "settings.invalid-theme"
        );
        assert_eq!(
            Preferences::new("dark", false, "dense", "es", 13, 10_000, 0)
                .expect_err("densidad")
                .code(),
            "settings.invalid-density"
        );
        assert_eq!(
            Preferences::new("dark", false, "comfortable", "fr", 13, 10_000, 0)
                .expect_err("idioma")
                .code(),
            "settings.invalid-language"
        );
        for font in [11, 25] {
            assert_eq!(
                Preferences::new("dark", false, "comfortable", "es", font, 10_000, 0)
                    .expect_err("fuente")
                    .code(),
                "settings.invalid-font"
            );
        }
        for rows in [99, 100_001] {
            assert_eq!(
                Preferences::new("dark", false, "comfortable", "es", 13, rows, 0)
                    .expect_err("filas")
                    .code(),
                "settings.invalid-row-limit"
            );
        }
        assert_eq!(
            Preferences::new("dark", false, "comfortable", "es", 13, 10_000, 3_600_001)
                .expect_err("timeout")
                .code(),
            "settings.invalid-timeout"
        );
    }
}
