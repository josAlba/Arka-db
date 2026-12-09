// SPDX-License-Identifier: GPL-3.0-or-later

//! DTOs y mensajes de ajustes (perfil) y del asistente IA opcional.

use serde::{Deserialize, Serialize};

use crate::connection::Secret;
use crate::{CommandMessage, Message, MessageKind, QueryMessage};

/// Ajustes visibles para la UI. De la clave de API solo se sabe si existe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SettingsDto {
    pub display_name: String,
    pub email: String,
    pub ai_model: Option<String>,
    pub context_length: Option<u32>,
    pub has_api_key: bool,
    /// `dark`, `light` o `system`.
    pub theme: String,
    pub reduce_motion: bool,
    /// `comfortable` o `compact`.
    pub density: String,
    /// `es` o `en`.
    pub language: String,
    /// 12..=24.
    pub editor_font_size: u32,
    /// 100..=100000.
    pub row_limit: u32,
    /// `0` significa sin timeout.
    pub statement_timeout_ms: u32,
    /// `true` cuando el asistente de primera ejecución ya se completó.
    #[serde(default)]
    pub onboarded: bool,
}

impl Default for SettingsDto {
    fn default() -> Self {
        Self {
            display_name: String::new(),
            email: String::new(),
            ai_model: None,
            context_length: None,
            has_api_key: false,
            theme: "dark".to_owned(),
            reduce_motion: false,
            density: "comfortable".to_owned(),
            language: "es".to_owned(),
            editor_font_size: 13,
            row_limit: 10_000,
            statement_timeout_ms: 0,
            onboarded: false,
        }
    }
}

/// Preferencias de apariencia y del editor. No contienen secretos.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavePreferences {
    pub theme: String,
    pub reduce_motion: bool,
    pub density: String,
    pub language: String,
    pub editor_font_size: u32,
    pub row_limit: u32,
    pub statement_timeout_ms: u32,
}

impl Message for SavePreferences {
    const TYPE: &'static str = "settings.save_preferences";
    const KIND: MessageKind = MessageKind::Command;
    type Output = ();
}
impl CommandMessage for SavePreferences {}

/// Marca el asistente de primera ejecución como completado. No toca perfil, IA ni preferencias.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompleteOnboarding;

impl Message for CompleteOnboarding {
    const TYPE: &'static str = "settings.complete_onboarding";
    const KIND: MessageKind = MessageKind::Command;
    type Output = ();
}
impl CommandMessage for CompleteOnboarding {}

/// Vuelve a mostrar el asistente de primera ejecución en el siguiente arranque.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResetOnboarding;

impl Message for ResetOnboarding {
    const TYPE: &'static str = "settings.reset_onboarding";
    const KIND: MessageKind = MessageKind::Command;
    type Output = ();
}
impl CommandMessage for ResetOnboarding {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetSettings;

impl Message for GetSettings {
    const TYPE: &'static str = "settings.get";
    const KIND: MessageKind = MessageKind::Query;
    type Output = SettingsDto;
}
impl QueryMessage for GetSettings {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveProfile {
    pub display_name: String,
    pub email: String,
}

impl Message for SaveProfile {
    const TYPE: &'static str = "settings.save_profile";
    const KIND: MessageKind = MessageKind::Command;
    type Output = ();
}
impl CommandMessage for SaveProfile {}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveAiSettings {
    pub model: Option<String>,
    pub context_length: Option<u32>,
    /// `None` conserva la clave guardada.
    #[serde(default)]
    pub api_key: Option<Secret>,
}

impl Message for SaveAiSettings {
    const TYPE: &'static str = "assistant.save_settings";
    const KIND: MessageKind = MessageKind::Command;
    type Output = ();
}
impl CommandMessage for SaveAiSettings {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgetApiKey;

impl Message for ForgetApiKey {
    const TYPE: &'static str = "assistant.forget_key";
    const KIND: MessageKind = MessageKind::Command;
    type Output = ();
}
impl CommandMessage for ForgetApiKey {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiModelDto {
    pub id: String,
    pub name: String,
    pub context_length: Option<u32>,
}

/// Modelos disponibles. Sin `api_key` usa la guardada; sin ninguna no sale a la red.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListModels {
    #[serde(default)]
    pub api_key: Option<Secret>,
}

impl Message for ListModels {
    const TYPE: &'static str = "assistant.models";
    const KIND: MessageKind = MessageKind::Query;
    type Output = Vec<AiModelDto>;
}
impl QueryMessage for ListModels {}

/// Sobre qué esquema se pregunta.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextTargetDto {
    pub connection: String,
    pub database: String,
    pub table: Option<String>,
}

/// Exactamente lo que se enviará como contexto del esquema.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextPreviewDto {
    pub text: String,
    pub estimated_tokens: u32,
    pub tables_included: u32,
    pub tables_total: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewContext {
    pub target: Option<ContextTargetDto>,
}

impl Message for PreviewContext {
    const TYPE: &'static str = "assistant.context";
    const KIND: MessageKind = MessageKind::Query;
    type Output = ContextPreviewDto;
}
impl QueryMessage for PreviewContext {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRoleDto {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessageDto {
    pub role: ChatRoleDto,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantAnswerDto {
    /// Sugerencia en texto. Nunca se ejecuta.
    pub text: String,
    pub prompt_tokens: Option<u32>,
    pub completion_tokens: Option<u32>,
}

/// Pregunta al asistente. Es una consulta: no muta nada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskAssistant {
    pub target: Option<ContextTargetDto>,
    pub messages: Vec<ChatMessageDto>,
}

impl Message for AskAssistant {
    const TYPE: &'static str = "assistant.ask";
    const KIND: MessageKind = MessageKind::Query;
    type Output = AssistantAnswerDto;
}
impl QueryMessage for AskAssistant {}

/// Propuesta de reescritura del SQL actual (F-20). Nunca se ejecuta ni se aplica sola.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SqlRewriteSuggestionDto {
    /// Consulta completa propuesta. La UI la muestra como diff antes de aplicarla.
    pub sql: String,
    /// Explicación breve del cambio, fuera del bloque SQL.
    pub explanation: String,
    /// Destructivo, no analizable o esquema recortado.
    pub warnings: Vec<String>,
    /// `true` si la propuesta contiene operaciones destructivas: exige confirmación tipada.
    pub destructive: bool,
    /// Estimación de tokens del prompt enviado, si el proveedor no la informa.
    pub estimated_prompt_tokens: Option<u32>,
}

/// Pide reescribir el SQL actual con una instrucción en lenguaje natural.
///
/// Es una consulta: solo produce una sugerencia, no muta el editor ni la base de datos.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RewriteSql {
    pub target: ContextTargetDto,
    pub current_sql: String,
    /// Fragmento seleccionado sobre el que aplicar el cambio, si lo hay.
    pub selection: Option<String>,
    pub instruction: String,
    /// Dialecto del motor, p. ej. `postgresql`, `mysql`, `sqlite`.
    pub dialect: String,
}

impl Message for RewriteSql {
    const TYPE: &'static str = "assistant.rewrite_sql";
    const KIND: MessageKind = MessageKind::Query;
    type Output = SqlRewriteSuggestionDto;
}
impl QueryMessage for RewriteSql {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_13_settings_dto_fills_the_preference_defaults_when_they_are_absent() {
        let dto: SettingsDto =
            serde_json::from_str(r#"{"displayName":"Ada"}"#).expect("deserializa");
        assert_eq!(dto.display_name, "Ada");
        assert_eq!(dto.theme, "dark");
        assert!(!dto.reduce_motion);
        assert_eq!(dto.density, "comfortable");
        assert_eq!(dto.language, "es");
        assert_eq!(dto.editor_font_size, 13);
        assert_eq!(dto.row_limit, 10_000);
        assert_eq!(dto.statement_timeout_ms, 0);
    }

    #[test]
    fn f_13_settings_dto_defaults_onboarded_to_false_when_it_is_absent() {
        let dto: SettingsDto =
            serde_json::from_str(r#"{"displayName":"Ada"}"#).expect("deserializa");
        assert!(!dto.onboarded);

        let payload = serde_json::to_value(SettingsDto::default()).expect("serializa");
        assert_eq!(payload["onboarded"].as_bool(), Some(false));
    }

    #[test]
    fn f_13_onboarding_commands_are_commands_with_stable_types() {
        assert_eq!(CompleteOnboarding::TYPE, "settings.complete_onboarding");
        assert_eq!(CompleteOnboarding::KIND, MessageKind::Command);
        assert_eq!(ResetOnboarding::TYPE, "settings.reset_onboarding");
        assert_eq!(ResetOnboarding::KIND, MessageKind::Command);
    }

    #[test]
    fn f_13_save_preferences_is_a_command_with_camel_case_fields() {
        assert_eq!(SavePreferences::TYPE, "settings.save_preferences");
        assert_eq!(SavePreferences::KIND, MessageKind::Command);

        let payload = serde_json::to_value(SavePreferences {
            theme: "light".to_owned(),
            reduce_motion: true,
            density: "compact".to_owned(),
            language: "en".to_owned(),
            editor_font_size: 18,
            row_limit: 500,
            statement_timeout_ms: 30_000,
        })
        .expect("serializa");
        assert_eq!(payload["editorFontSize"], 18);
        assert_eq!(payload["statementTimeoutMs"], 30_000);
        assert_eq!(payload["reduceMotion"].as_bool(), Some(true));
    }
}
