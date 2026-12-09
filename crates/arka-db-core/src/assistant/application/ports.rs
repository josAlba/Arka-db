// SPDX-License-Identifier: GPL-3.0-or-later

use crate::assistant::domain::Settings;
use crate::shared::AppResult;

/// Lectura de ajustes. Puerto de las queries: no muta.
pub trait SettingsReader: Send + Sync {
    fn get(&self) -> AppResult<Settings>;
}

/// Escritura de ajustes. Puerto de los comandos.
pub trait SettingsWriter: Send + Sync {
    fn save(&self, settings: &Settings) -> AppResult<()>;
}

/// Vista combinada para comandos que leen y escriben ajustes.
pub trait SettingsRepository: SettingsReader + SettingsWriter {}

impl<T: SettingsReader + SettingsWriter + ?Sized> SettingsRepository for T {}

/// Lectura de la clave del proveedor de IA. Puerto de las queries.
pub trait ApiKeyReader: Send + Sync {
    fn get(&self) -> AppResult<Option<String>>;

    /// Indica si hay clave sin exponer su valor.
    fn exists(&self) -> AppResult<bool> {
        Ok(self.get()?.is_some())
    }
}

/// Escritura de la clave del proveedor de IA. Puerto de los comandos.
pub trait ApiKeyWriter: Send + Sync {
    fn set(&self, key: &str) -> AppResult<()>;

    fn delete(&self) -> AppResult<()>;
}

/// Vista combinada de la clave para comandos que leen y escriben.
pub trait ApiKeyStore: ApiKeyReader + ApiKeyWriter {}

impl<T: ApiKeyReader + ApiKeyWriter + ?Sized> ApiKeyStore for T {}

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
