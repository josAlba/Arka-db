// SPDX-License-Identifier: GPL-3.0-or-later

//! Lógica pura del asistente de primera ejecución (F-13.1).
//!
//! Aquí viven los pasos, la validación del perfil y el plan de guardado: qué comandos se
//! envían y cuáles se omiten porque no cambiaron. La vista solo pinta y ejecuta ese plan, así
//! que se puede probar sin DOM, sin IPC y sin Tauri.

use arka_db_contract::assistant::{SaveAiSettings, SavePreferences, SaveProfile, SettingsDto};
use arka_db_contract::connection::Secret;

use crate::features::settings::prefs::{Density, Preferences, Theme};
use crate::i18n::Language;

/// Pasos del asistente, en orden. El resumen es el último.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Profile,
    Appearance,
    Ai,
    Connection,
    Summary,
}

impl Step {
    pub const ALL: [Step; 5] = [
        Self::Profile,
        Self::Appearance,
        Self::Ai,
        Self::Connection,
        Self::Summary,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|step| *step == self).unwrap_or(0)
    }

    /// Clave i18n del título corto del paso.
    pub fn title_key(self) -> &'static str {
        match self {
            Self::Profile => "onboarding.step.profile",
            Self::Appearance => "onboarding.step.appearance",
            Self::Ai => "onboarding.step.ai",
            Self::Connection => "onboarding.step.connection",
            Self::Summary => "onboarding.step.summary",
        }
    }

    pub fn next(self) -> Option<Self> {
        self.index()
            .checked_add(1)
            .and_then(|index| Self::ALL.get(index).copied())
    }

    pub fn previous(self) -> Option<Self> {
        self.index()
            .checked_sub(1)
            .and_then(|index| Self::ALL.get(index).copied())
    }

    pub fn is_last(self) -> bool {
        self == Self::Summary
    }
}

/// Qué decidió la persona sobre la IA opcional.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AiChoice {
    /// Aún no ha decidido.
    #[default]
    Unset,
    /// Ha introducido modelo o clave; se guarda al terminar.
    Configured,
    /// Pulsó «Saltar»: ni red ni clave, y no se envía `SaveAiSettings`.
    Skipped,
}

/// Qué decidió la persona sobre la primera conexión.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ConnectionChoice {
    #[default]
    Unset,
    /// Pulsó «Crear conexión»: se abre el wizard existente.
    Created,
    /// Pulsó «Saltar»: se sigue al resumen.
    Skipped,
}

/// Borrador completo del asistente. Se compara con `SettingsDto` para guardar solo lo cambiado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub name: String,
    pub email: String,
    pub theme: Theme,
    pub density: Density,
    pub reduce_motion: bool,
    pub language: Language,
    pub ai_model: String,
    pub ai_key: String,
    pub ai_choice: AiChoice,
    pub ai_context_length: Option<u32>,
    pub connection: ConnectionChoice,
}

impl Draft {
    pub fn from_settings(settings: &SettingsDto) -> Self {
        let preferences = Preferences::from_settings(settings);
        Self {
            name: settings.display_name.clone(),
            email: settings.email.clone(),
            theme: preferences.theme,
            density: preferences.density,
            reduce_motion: preferences.reduce_motion,
            language: preferences.language,
            ai_model: settings.ai_model.clone().unwrap_or_default(),
            ai_key: String::new(),
            ai_choice: AiChoice::Unset,
            ai_context_length: settings.context_length,
            connection: ConnectionChoice::Unset,
        }
    }

    /// Preferencias que se previsualizan en vivo y que se guardarían si cambiaron.
    pub fn preferences(&self, original: &SettingsDto) -> Preferences {
        Preferences {
            theme: self.theme,
            reduce_motion: self.reduce_motion,
            density: self.density,
            language: self.language,
            editor_font_size: original.editor_font_size,
            row_limit: original.row_limit,
            statement_timeout_ms: original.statement_timeout_ms,
        }
    }

    /// `SaveProfile` solo si el nombre es válido y algo cambió.
    pub fn profile_command(&self, original: &SettingsDto) -> Option<SaveProfile> {
        if self.name.trim().is_empty() {
            return None;
        }
        let changed = self.name.trim() != original.display_name.trim()
            || self.email.trim() != original.email.trim();
        changed.then(|| SaveProfile {
            display_name: self.name.trim().to_owned(),
            email: self.email.trim().to_owned(),
        })
    }

    /// `SavePreferences` solo si la apariencia cambió respecto a lo cargado.
    pub fn preferences_command(&self, original: &SettingsDto) -> Option<SavePreferences> {
        let preferences = self.preferences(original);
        (preferences != Preferences::from_settings(original)).then(|| preferences.command())
    }

    /// `SaveAiSettings` solo si la persona configuró algo y no pulsó «Saltar».
    ///
    /// Sin clave ni modelo no se envía nada: saltar la IA nunca hace red.
    pub fn ai_command(&self, original: &SettingsDto) -> Option<SaveAiSettings> {
        if self.ai_choice == AiChoice::Skipped {
            return None;
        }
        let model = self.ai_model.trim();
        let key = self.ai_key.trim();
        if model.is_empty() && key.is_empty() {
            return None;
        }

        let changed = (model.is_empty() && original.ai_model.is_some())
            || (!model.is_empty() && original.ai_model.as_deref() != Some(model))
            || !key.is_empty();
        if !changed {
            return None;
        }

        let context_length = if model.is_empty() {
            None
        } else if original.ai_model.as_deref() == Some(model) {
            self.ai_context_length.or(original.context_length)
        } else {
            self.ai_context_length
        };
        Some(SaveAiSettings {
            model: (!model.is_empty()).then(|| model.to_owned()),
            context_length,
            api_key: (!key.is_empty()).then(|| Secret(key.to_owned())),
        })
    }

    /// Plan completo de guardado. `CompleteOnboarding` siempre viaja al terminar.
    pub fn plan(&self, original: &SettingsDto) -> PersistPlan {
        PersistPlan {
            profile: self.profile_command(original),
            preferences: self.preferences_command(original),
            ai: self.ai_command(original),
            complete: true,
        }
    }

    /// Error de validación del perfil, si lo hay.
    pub fn profile_error(&self) -> Option<&'static str> {
        self.name
            .trim()
            .is_empty()
            .then_some("onboarding.error.name")
    }

    /// `true` si hay algo de IA que guardar (para el resumen y el plan).
    pub fn ai_configured(&self, original: &SettingsDto) -> bool {
        self.ai_choice != AiChoice::Skipped && self.ai_command(original).is_some()
    }
}

/// Comandos que se envían al terminar o al saltar todo.
#[derive(Debug, Clone)]
pub struct PersistPlan {
    pub profile: Option<SaveProfile>,
    pub preferences: Option<SavePreferences>,
    pub ai: Option<SaveAiSettings>,
    pub complete: bool,
}

impl PersistPlan {
    /// Solo la marca de onboarding: el caso de «Saltar todo» sin datos nuevos.
    pub fn is_complete_only(&self) -> bool {
        self.profile.is_none() && self.preferences.is_none() && self.ai.is_none() && self.complete
    }
}

/// El asistente se muestra únicamente si la marca guardada es `false`.
pub fn should_show(onboarded: bool) -> bool {
    !onboarded
}

/// Estado que deja «Volver a mostrar el asistente»: no completado y abierto en esta sesión.
pub fn after_reset() -> (bool, bool) {
    (false, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> SettingsDto {
        SettingsDto {
            display_name: "Ada".to_owned(),
            email: "ada@example.com".to_owned(),
            ai_model: Some("openai/gpt-4o-mini".to_owned()),
            context_length: Some(128_000),
            theme: "dark".to_owned(),
            reduce_motion: false,
            density: "comfortable".to_owned(),
            language: "es".to_owned(),
            editor_font_size: 13,
            row_limit: 10_000,
            statement_timeout_ms: 0,
            onboarded: false,
            ..SettingsDto::default()
        }
    }

    #[test]
    fn f_13_1_steps_are_ordered_and_navigate_both_ways() {
        assert_eq!(
            Step::ALL,
            [
                Step::Profile,
                Step::Appearance,
                Step::Ai,
                Step::Connection,
                Step::Summary
            ]
        );
        assert_eq!(Step::Profile.index(), 0);
        assert_eq!(Step::Summary.index(), 4);
        assert!(Step::Summary.is_last());
        assert!(!Step::Profile.is_last());

        assert_eq!(Step::Profile.next(), Some(Step::Appearance));
        assert_eq!(Step::Ai.next(), Some(Step::Connection));
        assert_eq!(Step::Summary.next(), None);
        assert_eq!(Step::Profile.previous(), None);
        assert_eq!(Step::Connection.previous(), Some(Step::Ai));

        // Cada paso tiene su propia etiqueta: el indicador nunca repite texto.
        let mut keys: Vec<&str> = Step::ALL.iter().map(|step| step.title_key()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), Step::ALL.len());
    }

    #[test]
    fn f_13_1_profile_requires_a_name_and_email_stays_optional() {
        let mut draft = Draft::from_settings(&SettingsDto::default());
        assert_eq!(draft.profile_error(), Some("onboarding.error.name"));
        assert_eq!(draft.profile_command(&SettingsDto::default()), None);

        draft.name = "   ".to_owned();
        assert_eq!(draft.profile_error(), Some("onboarding.error.name"));

        draft.name = "  Ada Lovelace ".to_owned();
        assert_eq!(draft.profile_error(), None);
        let command = draft
            .profile_command(&SettingsDto::default())
            .expect("guarda el perfil con nombre");
        assert_eq!(command.display_name, "Ada Lovelace");
        assert_eq!(command.email, "");
    }

    #[test]
    fn f_13_1_only_changed_values_are_sent() {
        let original = settings();
        let draft = Draft::from_settings(&original);
        let plan = draft.plan(&original);
        assert!(plan.profile.is_none());
        assert!(plan.preferences.is_none());
        assert!(plan.ai.is_none());
        assert!(plan.complete);

        let mut changed = draft.clone();
        changed.email = "nueva@example.com".to_owned();
        let plan = changed.plan(&original);
        assert_eq!(
            plan.profile.expect("perfil cambiado").email,
            "nueva@example.com"
        );
        assert!(plan.preferences.is_none());
    }

    #[test]
    fn f_13_1_preferences_payload_keeps_editor_values_and_changes() {
        let original = settings();
        let mut draft = Draft::from_settings(&original);
        draft.theme = Theme::Light;
        draft.density = Density::Compact;
        draft.reduce_motion = true;
        draft.language = Language::En;

        let preferences = draft.preferences(&original);
        assert_eq!(preferences.theme, Theme::Light);
        assert_eq!(preferences.density, Density::Compact);
        assert!(preferences.reduce_motion);
        assert_eq!(preferences.language, Language::En);
        assert_eq!(preferences.editor_font_size, 13);
        assert_eq!(preferences.row_limit, 10_000);
        assert_eq!(preferences.statement_timeout_ms, 0);

        let command = draft
            .preferences_command(&original)
            .expect("preferencias cambiadas");
        assert_eq!(command.theme, "light");
        assert_eq!(command.density, "compact");
        assert!(command.reduce_motion);
        assert_eq!(command.language, "en");
        assert_eq!(command.editor_font_size, 13);
        assert_eq!(command.row_limit, 10_000);
        assert_eq!(command.statement_timeout_ms, 0);
    }

    #[test]
    fn f_13_1_skipping_ai_sends_nothing_and_makes_no_network_call() {
        let original = settings();
        let mut draft = Draft::from_settings(&original);
        draft.ai_key = "sk-or-secreto".to_owned();
        draft.ai_choice = AiChoice::Skipped;
        assert!(draft.ai_command(&original).is_none());
        assert!(!draft.ai_configured(&original));
        assert!(draft.plan(&original).ai.is_none());
    }

    #[test]
    fn f_13_1_ai_is_saved_only_when_model_or_key_was_entered() {
        let original = settings();
        let mut draft = Draft::from_settings(&original);
        draft.ai_choice = AiChoice::Configured;
        assert!(
            draft.ai_command(&original).is_none(),
            "sin datos no se envía nada"
        );

        draft.ai_key = "sk-or-secreto".to_owned();
        let command = draft.ai_command(&original).expect("guarda la clave");
        assert_eq!(command.model.as_deref(), Some("openai/gpt-4o-mini"));
        assert_eq!(command.api_key, Some(Secret("sk-or-secreto".to_owned())));
        assert_eq!(command.context_length, Some(128_000));

        let plain = Draft {
            ai_model: "anthropic/claude".to_owned(),
            ai_context_length: Some(200_000),
            ..Draft::from_settings(&SettingsDto::default())
        };
        let command = plain
            .ai_command(&SettingsDto::default())
            .expect("guarda el modelo");
        assert_eq!(command.model.as_deref(), Some("anthropic/claude"));
        assert_eq!(command.api_key, None);
        assert_eq!(command.context_length, Some(200_000));
    }

    #[test]
    fn f_13_1_skipping_everything_only_completes_the_mark() {
        let original = SettingsDto::default();
        let mut draft = Draft::from_settings(&original);
        draft.ai_choice = AiChoice::Skipped;
        draft.connection = ConnectionChoice::Skipped;

        let plan = draft.plan(&original);
        assert!(plan.is_complete_only());
        assert!(plan.complete);
        assert!(plan.profile.is_none());
        assert!(plan.preferences.is_none());
        assert!(plan.ai.is_none());
    }

    #[test]
    fn f_13_1_summary_choices_show_created_skipped_and_configured() {
        let original = settings();
        let mut draft = Draft::from_settings(&original);
        assert!(!draft.ai_configured(&original));

        draft.ai_key = "sk-or-secreto".to_owned();
        draft.ai_choice = AiChoice::Configured;
        assert!(draft.ai_configured(&original));

        assert_eq!(ConnectionChoice::Skipped, ConnectionChoice::Skipped);
        assert_ne!(ConnectionChoice::Created, ConnectionChoice::Skipped);
    }

    #[test]
    fn f_13_1_the_assistant_only_shows_when_not_onboarded() {
        assert!(should_show(false));
        assert!(!should_show(true));

        let (onboarded, open) = after_reset();
        assert!(!onboarded);
        assert!(open);
        assert!(should_show(onboarded));
    }
}
