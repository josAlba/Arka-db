// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use arka_db_contract::assistant::{
    AiModelDto, AskAssistant, AssistantAnswerDto, ChatRoleDto, ContextPreviewDto, ContextTargetDto,
    ForgetApiKey, GetSettings, ListModels, PreviewContext, SaveAiSettings, SaveProfile,
    SettingsDto,
};

use super::{
    AiProvider, ApiKeyReader, ApiKeyWriter, ChatRole, CompletionRequest, PromptMessage,
    SettingsReader, SettingsRepository,
};
use crate::assistant::domain::{
    estimate_tokens, redact, schema_context, system_prompt, AiSettings, SchemaContext, UserProfile,
};
use crate::catalog::application::CatalogReader;
use crate::connections::application::{ConnectionReader, SecretReader};
use crate::connections::domain::ConnectionId;
use crate::shared::{AppResult, Ctx, DomainError, Handler};

/// Tope del esquema enviado (~15.000 tokens), para acotar coste en modelos grandes.
const MAX_SCHEMA_CHARS: usize = 60_000;

fn budget(context_length: Option<u32>) -> usize {
    // La mitad de la ventana (en tokens) × 4 caracteres.
    context_length.map_or(MAX_SCHEMA_CHARS, |tokens| {
        (tokens as usize * 2).min(MAX_SCHEMA_CHARS)
    })
}

fn not_configured() -> DomainError {
    DomainError::new(
        "assistant.not-configured",
        "Configura tu clave de OpenRouter y un modelo en Configuración",
    )
}

fn non_blank(key: Option<String>) -> Option<String> {
    key.map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
}

pub struct GetSettingsHandler {
    settings: Arc<dyn SettingsReader>,
    keys: Arc<dyn ApiKeyReader>,
}

impl GetSettingsHandler {
    pub fn new(settings: Arc<dyn SettingsReader>, keys: Arc<dyn ApiKeyReader>) -> Self {
        Self { settings, keys }
    }
}

#[async_trait::async_trait]
impl Handler<GetSettings> for GetSettingsHandler {
    async fn handle(&self, _message: GetSettings, _ctx: &Ctx) -> AppResult<SettingsDto> {
        let settings = self.settings.get()?;
        Ok(SettingsDto {
            display_name: settings.profile.display_name().to_owned(),
            email: settings.profile.email().to_owned(),
            ai_model: settings.ai.model().map(str::to_owned),
            context_length: settings.ai.context_length(),
            has_api_key: self.keys.exists()?,
        })
    }
}

pub struct SaveProfileHandler {
    settings: Arc<dyn SettingsRepository>,
}

impl SaveProfileHandler {
    pub fn new(settings: Arc<dyn SettingsRepository>) -> Self {
        Self { settings }
    }
}

#[async_trait::async_trait]
impl Handler<SaveProfile> for SaveProfileHandler {
    async fn handle(&self, message: SaveProfile, _ctx: &Ctx) -> AppResult<()> {
        let mut settings = self.settings.get()?;
        settings.profile = UserProfile::new(&message.display_name, &message.email)?;
        self.settings.save(&settings)
    }
}

pub struct SaveAiSettingsHandler {
    settings: Arc<dyn SettingsRepository>,
    keys: Arc<dyn ApiKeyWriter>,
}

impl SaveAiSettingsHandler {
    pub fn new(settings: Arc<dyn SettingsRepository>, keys: Arc<dyn ApiKeyWriter>) -> Self {
        Self { settings, keys }
    }
}

#[async_trait::async_trait]
impl Handler<SaveAiSettings> for SaveAiSettingsHandler {
    async fn handle(&self, message: SaveAiSettings, _ctx: &Ctx) -> AppResult<()> {
        let mut settings = self.settings.get()?;
        settings.ai = AiSettings::new(message.model.as_deref(), message.context_length)?;
        if let Some(key) = non_blank(message.api_key.map(|key| key.0)) {
            self.keys.set(&key)?;
        }
        self.settings.save(&settings)
    }
}

pub struct ForgetApiKeyHandler {
    keys: Arc<dyn ApiKeyWriter>,
}

impl ForgetApiKeyHandler {
    pub fn new(keys: Arc<dyn ApiKeyWriter>) -> Self {
        Self { keys }
    }
}

#[async_trait::async_trait]
impl Handler<ForgetApiKey> for ForgetApiKeyHandler {
    async fn handle(&self, _message: ForgetApiKey, _ctx: &Ctx) -> AppResult<()> {
        self.keys.delete()
    }
}

pub struct ListModelsHandler {
    keys: Arc<dyn ApiKeyReader>,
    provider: Arc<dyn AiProvider>,
}

impl ListModelsHandler {
    pub fn new(keys: Arc<dyn ApiKeyReader>, provider: Arc<dyn AiProvider>) -> Self {
        Self { keys, provider }
    }
}

#[async_trait::async_trait]
impl Handler<ListModels> for ListModelsHandler {
    async fn handle(&self, message: ListModels, _ctx: &Ctx) -> AppResult<Vec<AiModelDto>> {
        let key = match non_blank(message.api_key.map(|key| key.0)) {
            Some(key) => key,
            None => self.keys.get()?.ok_or_else(not_configured)?,
        };
        Ok(self
            .provider
            .models(&key)
            .await?
            .into_iter()
            .map(|model| AiModelDto {
                id: model.id,
                name: model.name,
                context_length: model.context_length,
            })
            .collect())
    }
}

/// Lee el catálogo de la base sobre la que se pregunta.
#[derive(Clone)]
pub struct SchemaSource {
    pub repository: Arc<dyn ConnectionReader>,
    pub reader: Arc<dyn CatalogReader>,
    pub secrets: Arc<dyn SecretReader>,
}

impl SchemaSource {
    async fn context(
        &self,
        target: &ContextTargetDto,
        context_length: Option<u32>,
    ) -> AppResult<SchemaContext> {
        let id = ConnectionId::new(target.connection.as_str())?;
        let profile = self.repository.find(&id)?.ok_or_else(|| {
            DomainError::new("catalog.connection-not-found", "La conexión no existe")
        })?;
        let secrets = self.secrets.resolve(&profile)?;
        let snapshot = self.reader.snapshot(&profile, &secrets).await?;
        let database = snapshot
            .databases()
            .iter()
            .find(|database| database.name() == target.database)
            .ok_or_else(|| {
                DomainError::new("assistant.database-not-found", "La base ya no existe")
            })?;
        Ok(schema_context(
            profile.engine(),
            database,
            target.table.as_deref(),
            budget(context_length),
        ))
    }
}

pub struct PreviewContextHandler {
    settings: Arc<dyn SettingsReader>,
    schema: SchemaSource,
}

impl PreviewContextHandler {
    pub fn new(settings: Arc<dyn SettingsReader>, schema: SchemaSource) -> Self {
        Self { settings, schema }
    }
}

#[async_trait::async_trait]
impl Handler<PreviewContext> for PreviewContextHandler {
    async fn handle(&self, message: PreviewContext, _ctx: &Ctx) -> AppResult<ContextPreviewDto> {
        let length = self.settings.get()?.ai.context_length();
        let context = match &message.target {
            Some(target) => Some(self.schema.context(target, length).await?),
            None => None,
        };
        let text = system_prompt(context.as_ref());
        let context = context.unwrap_or_default();
        Ok(ContextPreviewDto {
            estimated_tokens: u32::try_from(estimate_tokens(&text)).unwrap_or(u32::MAX),
            text,
            tables_included: context.tables_included as u32,
            tables_total: context.tables_total as u32,
        })
    }
}

pub struct AskAssistantHandler {
    settings: Arc<dyn SettingsReader>,
    keys: Arc<dyn ApiKeyReader>,
    provider: Arc<dyn AiProvider>,
    schema: SchemaSource,
}

impl AskAssistantHandler {
    pub fn new(
        settings: Arc<dyn SettingsReader>,
        keys: Arc<dyn ApiKeyReader>,
        provider: Arc<dyn AiProvider>,
        schema: SchemaSource,
    ) -> Self {
        Self {
            settings,
            keys,
            provider,
            schema,
        }
    }
}

#[async_trait::async_trait]
impl Handler<AskAssistant> for AskAssistantHandler {
    async fn handle(&self, message: AskAssistant, _ctx: &Ctx) -> AppResult<AssistantAnswerDto> {
        let ai = self.settings.get()?.ai;
        let (Some(model), Some(key)) = (ai.model(), self.keys.get()?) else {
            return Err(not_configured());
        };
        let asks_something = message
            .messages
            .last()
            .is_some_and(|last| last.role == ChatRoleDto::User && !last.content.trim().is_empty());
        if !asks_something {
            return Err(DomainError::new(
                "assistant.empty-question",
                "Escribe una pregunta",
            ));
        }
        let context = match &message.target {
            Some(target) => Some(self.schema.context(target, ai.context_length()).await?),
            None => None,
        };
        let request = CompletionRequest {
            model: model.to_owned(),
            system: system_prompt(context.as_ref()),
            messages: message
                .messages
                .iter()
                .map(|item| PromptMessage {
                    role: match item.role {
                        ChatRoleDto::User => ChatRole::User,
                        ChatRoleDto::Assistant => ChatRole::Assistant,
                    },
                    content: redact(&item.content),
                })
                .collect(),
        };
        let completion = self.provider.complete(request, &key).await?;
        Ok(AssistantAnswerDto {
            text: completion.text,
            prompt_tokens: completion.prompt_tokens,
            completion_tokens: completion.completion_tokens,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use arka_db_contract::assistant::ChatMessageDto;
    use arka_db_contract::connection::Secret;

    use super::*;
    use crate::assistant::application::{AiModel, Completion, SettingsWriter};
    use crate::assistant::domain::Settings;
    use crate::catalog::domain::{
        CatalogSnapshot, CatalogState, Column, Database, Schema, Table, TableKind,
    };
    use crate::connections::application::fakes::{FakeRepository, FakeSecrets};
    use crate::connections::application::ConnectionWriter;
    use crate::connections::domain::{ConnectionProfile, ConnectionSecrets};
    use crate::connections::{ConnectionName, Environment, SqlitePath};
    use crate::shared::Timestamp;

    #[derive(Default)]
    struct FakeSettings(Mutex<Settings>);

    impl SettingsReader for FakeSettings {
        fn get(&self) -> AppResult<Settings> {
            Ok(self.0.lock().expect("lock").clone())
        }
    }

    impl SettingsWriter for FakeSettings {
        fn save(&self, settings: &Settings) -> AppResult<()> {
            *self.0.lock().expect("lock") = settings.clone();
            Ok(())
        }
    }

    #[derive(Default)]
    struct FakeKeys(Mutex<Option<String>>);

    impl ApiKeyReader for FakeKeys {
        fn get(&self) -> AppResult<Option<String>> {
            Ok(self.0.lock().expect("lock").clone())
        }

        fn exists(&self) -> AppResult<bool> {
            Ok(self.0.lock().expect("lock").is_some())
        }
    }

    impl ApiKeyWriter for FakeKeys {
        fn set(&self, key: &str) -> AppResult<()> {
            *self.0.lock().expect("lock") = Some(key.to_owned());
            Ok(())
        }

        fn delete(&self) -> AppResult<()> {
            *self.0.lock().expect("lock") = None;
            Ok(())
        }
    }

    #[derive(Default)]
    struct FakeProvider {
        requests: Mutex<Vec<(CompletionRequest, String)>>,
    }

    #[async_trait::async_trait]
    impl AiProvider for FakeProvider {
        async fn complete(
            &self,
            request: CompletionRequest,
            api_key: &str,
        ) -> AppResult<Completion> {
            self.requests
                .lock()
                .expect("lock")
                .push((request, api_key.to_owned()));
            Ok(Completion {
                text: "SELECT 1".to_owned(),
                prompt_tokens: Some(10),
                completion_tokens: Some(2),
            })
        }

        async fn models(&self, api_key: &str) -> AppResult<Vec<AiModel>> {
            Ok(vec![AiModel {
                id: api_key.to_owned(),
                name: "Modelo".to_owned(),
                context_length: Some(8_000),
            }])
        }
    }

    struct FakeReader;

    #[async_trait::async_trait]
    impl CatalogReader for FakeReader {
        async fn snapshot(
            &self,
            profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
        ) -> AppResult<CatalogSnapshot> {
            let column = Column::new("id", 1, "INTEGER", false, true, None)?;
            let table = Table::new(
                "customers",
                TableKind::Table,
                vec![column],
                vec!["id".to_owned()],
                vec![],
            )?;
            let database = Database::new("main", vec![Schema::new("main", vec![table])?])?;
            CatalogSnapshot::new(
                profile.id().clone(),
                profile.engine(),
                "3",
                vec![database],
                Timestamp::from_unix_millis(1),
                CatalogState::Fresh,
            )
        }
    }

    struct World {
        settings: Arc<FakeSettings>,
        keys: Arc<FakeKeys>,
        provider: Arc<FakeProvider>,
        schema: SchemaSource,
    }

    fn world() -> World {
        let repository = Arc::new(FakeRepository::default());
        let profile = ConnectionProfile::sqlite(
            ConnectionId::new("c1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            SqlitePath::new("/tmp/tienda.db").expect("ruta"),
            Environment::Dev,
        )
        .expect("perfil");
        repository.save(&profile).expect("save");
        World {
            settings: Arc::default(),
            keys: Arc::default(),
            provider: Arc::default(),
            schema: SchemaSource {
                repository,
                reader: Arc::new(FakeReader),
                secrets: Arc::new(FakeSecrets::default()),
            },
        }
    }

    impl World {
        fn configure(&self) {
            run(
                &SaveAiSettingsHandler::new(self.settings.clone(), self.keys.clone()),
                SaveAiSettings {
                    model: Some("vendor/model".to_owned()),
                    context_length: Some(8_000),
                    api_key: Some(Secret(" clave ".to_owned())),
                },
            )
            .expect("configurar");
        }

        fn ask(&self, content: &str) -> AppResult<AssistantAnswerDto> {
            run(
                &AskAssistantHandler::new(
                    self.settings.clone(),
                    self.keys.clone(),
                    self.provider.clone(),
                    self.schema.clone(),
                ),
                AskAssistant {
                    target: Some(target()),
                    messages: vec![ChatMessageDto {
                        role: ChatRoleDto::User,
                        content: content.to_owned(),
                    }],
                },
            )
        }
    }

    fn target() -> ContextTargetDto {
        ContextTargetDto {
            connection: "c1".to_owned(),
            database: "main".to_owned(),
            table: None,
        }
    }

    fn run<M, H>(handler: &H, message: M) -> AppResult<M::Output>
    where
        M: arka_db_contract::Message,
        H: Handler<M>,
    {
        pollster::block_on(handler.handle(message, &Ctx::new()))
    }

    #[test]
    fn f_11_settings_report_whether_there_is_a_key_but_never_the_key() {
        let world = world();
        world.configure();
        run(
            &SaveProfileHandler::new(world.settings.clone()),
            SaveProfile {
                display_name: "Ada".to_owned(),
                email: "ada@example.com".to_owned(),
            },
        )
        .expect("perfil");

        let get = GetSettingsHandler::new(world.settings.clone(), world.keys.clone());
        let dto = run(&get, GetSettings).expect("ajustes");

        assert!(dto.has_api_key);
        assert_eq!(dto.display_name, "Ada");
        assert_eq!(dto.ai_model.as_deref(), Some("vendor/model"));
        assert_eq!(world.keys.get().expect("clave").as_deref(), Some("clave"));
        assert!(!format!("{dto:?}").contains("clave"));

        run(&ForgetApiKeyHandler::new(world.keys.clone()), ForgetApiKey).expect("olvidar");
        assert!(!run(&get, GetSettings).expect("ajustes").has_api_key);
    }

    #[test]
    fn f_11_saving_without_a_new_key_keeps_the_stored_one() {
        let world = world();
        world.configure();
        run(
            &SaveAiSettingsHandler::new(world.settings.clone(), world.keys.clone()),
            SaveAiSettings {
                model: Some("otro/modelo".to_owned()),
                context_length: None,
                api_key: None,
            },
        )
        .expect("guardar");

        assert_eq!(world.keys.get().expect("clave").as_deref(), Some("clave"));
    }

    #[test]
    fn f_11_nothing_leaves_the_machine_until_it_is_configured() {
        let world = world();

        let error = world.ask("hola").expect_err("sin configurar");
        assert_eq!(error.code(), "assistant.not-configured");
        assert!(world.provider.requests.lock().expect("lock").is_empty());

        let models = ListModelsHandler::new(world.keys.clone(), world.provider.clone());
        let error = run(&models, ListModels::default()).expect_err("sin clave");
        assert_eq!(error.code(), "assistant.not-configured");

        // Una clave escrita pero aún sin guardar sirve para listar.
        let typed = ListModels {
            api_key: Some(Secret("nueva".to_owned())),
        };
        assert_eq!(run(&models, typed).expect("modelos")[0].id, "nueva");
    }

    #[test]
    fn f_11_ask_sends_the_schema_and_a_redacted_question() {
        let world = world();
        world.configure();

        let answer = world
            .ask("conecta con mysql://a:hunter2@h/x")
            .expect("respuesta");

        assert_eq!(answer.text, "SELECT 1");
        assert_eq!(answer.prompt_tokens, Some(10));
        let requests = world.provider.requests.lock().expect("lock");
        let (request, key) = &requests[0];
        assert_eq!(key, "clave");
        assert_eq!(request.model, "vendor/model");
        assert!(request
            .system
            .contains("main.customers(id INTEGER PK NOT NULL)"));
        assert!(!request.system.contains("/tmp/tienda.db"));
        assert_eq!(request.messages[0].content, "conecta con mysql://***@h/x");
    }

    #[test]
    fn f_11_ask_rejects_an_empty_question() {
        let world = world();
        world.configure();

        let error = world.ask("   ").expect_err("vacía");

        assert_eq!(error.code(), "assistant.empty-question");
        assert!(world.provider.requests.lock().expect("lock").is_empty());
    }

    #[test]
    fn f_11_preview_shows_what_would_be_sent() {
        let world = world();
        let preview = PreviewContextHandler::new(world.settings.clone(), world.schema.clone());

        let dto = run(
            &preview,
            PreviewContext {
                target: Some(target()),
            },
        )
        .expect("vista previa");

        assert_eq!((dto.tables_included, dto.tables_total), (1, 1));
        assert!(dto.text.contains("main.customers"));
        assert!(dto.estimated_tokens > 0);

        let empty = run(&preview, PreviewContext { target: None }).expect("sin base");
        assert_eq!(empty.tables_total, 0);
        assert!(
            empty.estimated_tokens > 0,
            "las instrucciones también pesan"
        );

        let missing = ContextTargetDto {
            database: "otra".to_owned(),
            ..target()
        };
        let error = run(
            &preview,
            PreviewContext {
                target: Some(missing),
            },
        )
        .expect_err("base inexistente");
        assert_eq!(error.code(), "assistant.database-not-found");
    }
}
