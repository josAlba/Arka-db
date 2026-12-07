// SPDX-License-Identifier: GPL-3.0-or-later

use crate::assistant::domain::Settings;
use crate::shared::AppResult;

pub trait SettingsRepository: Send + Sync {
    fn load(&self) -> AppResult<Settings>;

    fn save(&self, settings: &Settings) -> AppResult<()>;
}

/// Clave del proveedor de IA. Solo vive en el llavero del sistema.
pub trait ApiKeyStore: Send + Sync {
    fn get(&self) -> AppResult<Option<String>>;

    fn set(&self, key: &str) -> AppResult<()>;

    fn delete(&self) -> AppResult<()>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatRole {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptMessage {
    pub role: ChatRole,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionRequest {
    pub model: String,
    pub system: String,
    pub messages: Vec<PromptMessage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    pub text: String,
    pub prompt_tokens: Option<u32>,
    pub completion_tokens: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiModel {
    pub id: String,
    pub name: String,
    pub context_length: Option<u32>,
}

/// Proveedor de modelos. Sin estado: la clave llega en cada llamada.
#[async_trait::async_trait]
pub trait AiProvider: Send + Sync {
    async fn complete(&self, request: CompletionRequest, api_key: &str) -> AppResult<Completion>;

    async fn models(&self, api_key: &str) -> AppResult<Vec<AiModel>>;
}
