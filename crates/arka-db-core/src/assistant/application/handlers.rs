// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use arka_db_contract::assistant::{
    AiModelDto, AskAssistant, AssistantAnswerDto, ChatRoleDto, CompleteOnboarding,
    ContextPreviewDto, ContextTargetDto, ForgetApiKey, GetSettings, ListModels, PreviewContext,
    ResetOnboarding, RewriteSql, SaveAiSettings, SavePreferences, SaveProfile, SettingsDto,
    SqlRewriteSuggestionDto,
};

use super::{
    AiProvider, ApiKeyReader, ApiKeyWriter, ChatRole, CompletionRequest, PromptMessage,
    SettingsReader, SettingsRepository,
};
use crate::assistant::domain::{
    estimate_tokens, extract_proposal, redact, rewrite_system_prompt, rewrite_user_prompt,
    schema_context, system_prompt, AiSettings, Preferences, SchemaContext, UserProfile,
};
use crate::catalog::application::CatalogReader;
use crate::connections::application::{ConnectionReader, SecretReader};
use crate::connections::domain::ConnectionId;
use crate::query::domain::SqlScript;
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
        let preferences = &settings.preferences;
        Ok(SettingsDto {
            display_name: settings.profile.display_name().to_owned(),
            email: settings.profile.email().to_owned(),
            ai_model: settings.ai.model().map(str::to_owned),
            context_length: settings.ai.context_length(),
            has_api_key: self.keys.exists()?,
            theme: preferences.theme().as_str().to_owned(),
            reduce_motion: preferences.reduce_motion(),
            density: preferences.density().as_str().to_owned(),
            language: preferences.language().as_str().to_owned(),
            editor_font_size: preferences.editor_font_size(),
            row_limit: preferences.row_limit(),
            statement_timeout_ms: preferences.statement_timeout_ms(),
            onboarded: settings.onboarding.is_complete(),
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

pub struct SavePreferencesHandler {
    settings: Arc<dyn SettingsRepository>,
}

impl SavePreferencesHandler {
    pub fn new(settings: Arc<dyn SettingsRepository>) -> Self {
        Self { settings }
    }
}

#[async_trait::async_trait]
impl Handler<SavePreferences> for SavePreferencesHandler {
    async fn handle(&self, message: SavePreferences, _ctx: &Ctx) -> AppResult<()> {
        let preferences = Preferences::new(
            &message.theme,
            message.reduce_motion,
            &message.density,
            &message.language,
            message.editor_font_size,
            message.row_limit,
            message.statement_timeout_ms,
        )?;
        let mut settings = self.settings.get()?;
        settings.preferences = preferences;
        self.settings.save(&settings)
    }
}

pub struct CompleteOnboardingHandler {
    settings: Arc<dyn SettingsRepository>,
}

impl CompleteOnboardingHandler {
    pub fn new(settings: Arc<dyn SettingsRepository>) -> Self {
        Self { settings }
    }
}

#[async_trait::async_trait]
impl Handler<CompleteOnboarding> for CompleteOnboardingHandler {
    async fn handle(&self, _message: CompleteOnboarding, _ctx: &Ctx) -> AppResult<()> {
        let mut settings = self.settings.get()?;
        settings.onboarding.complete();
        self.settings.save(&settings)
    }
}

pub struct ResetOnboardingHandler {
    settings: Arc<dyn SettingsRepository>,
}

impl ResetOnboardingHandler {
    pub fn new(settings: Arc<dyn SettingsRepository>) -> Self {
        Self { settings }
    }
}

#[async_trait::async_trait]
impl Handler<ResetOnboarding> for ResetOnboardingHandler {
    async fn handle(&self, _message: ResetOnboarding, _ctx: &Ctx) -> AppResult<()> {
        let mut settings = self.settings.get()?;
        settings.onboarding.reset();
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
        ctx: &Ctx,
    ) -> AppResult<SchemaContext> {
        let id = ConnectionId::new(target.connection.as_str())?;
        let profile = self.repository.find(&id)?.ok_or_else(|| {
            DomainError::new("catalog.connection-not-found", "La conexión no existe")
        })?;
        let secrets = self.secrets.resolve(&profile)?;
        let snapshot = self.reader.snapshot(&profile, &secrets, ctx).await?;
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
    async fn handle(&self, message: PreviewContext, ctx: &Ctx) -> AppResult<ContextPreviewDto> {
        let length = self.settings.get()?.ai.context_length();
        let context = match &message.target {
            Some(target) => Some(self.schema.context(target, length, ctx).await?),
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
    async fn handle(&self, message: AskAssistant, ctx: &Ctx) -> AppResult<AssistantAnswerDto> {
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
            Some(target) => Some(
                self.schema
                    .context(target, ai.context_length(), ctx)
                    .await?,
            ),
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

/// Reescribe el SQL actual a partir de una instrucción. Solo propone: nunca ejecuta ni aplica.
pub struct RewriteSqlHandler {
    settings: Arc<dyn SettingsReader>,
    keys: Arc<dyn ApiKeyReader>,
    provider: Arc<dyn AiProvider>,
    schema: SchemaSource,
}

impl RewriteSqlHandler {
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

fn empty_instruction() -> DomainError {
    DomainError::new(
        "assistant.empty-instruction",
        "Escribe qué quieres cambiar de la consulta",
    )
}

#[async_trait::async_trait]
impl Handler<RewriteSql> for RewriteSqlHandler {
    async fn handle(&self, message: RewriteSql, ctx: &Ctx) -> AppResult<SqlRewriteSuggestionDto> {
        let ai = self.settings.get()?.ai;
        let (Some(model), Some(key)) = (ai.model(), self.keys.get()?) else {
            return Err(not_configured());
        };
        let instruction = message.instruction.trim();
        if instruction.is_empty() {
            return Err(empty_instruction());
        }
        let context = self
            .schema
            .context(&message.target, ai.context_length(), ctx)
            .await?;
        let system = rewrite_system_prompt(&message.dialect, Some(&context));
        let user = rewrite_user_prompt(
            &message.current_sql,
            message.selection.as_deref(),
            instruction,
        );
        let estimated = estimate_tokens(&system) + estimate_tokens(&user);
        let request = CompletionRequest {
            model: model.to_owned(),
            system,
            messages: vec![PromptMessage {
                role: ChatRole::User,
                content: user,
            }],
        };
        // La IA solo propone: no hay ningún ejecutor en este handler.
        let completion = self.provider.complete(request, &key).await?;
        let proposal = extract_proposal(&completion.text).ok_or_else(|| {
            DomainError::new(
                "assistant.empty-sql",
                "La respuesta no contiene una consulta SQL utilizable",
            )
        })?;

        let mut warnings = Vec::new();
        let destructive = match SqlScript::parse(proposal.sql.clone()) {
            Ok(script) => {
                let destructive = script.is_destructive();
                if destructive {
                    warnings.push(
                        "La propuesta contiene operaciones destructivas: revísala y confirma antes \
                         de aplicarla"
                            .to_owned(),
                    );
                }
                destructive
            }
            Err(_) => {
                warnings.push(
                    "No se ha podido analizar la propuesta como SQL; revísala antes de aplicarla"
                        .to_owned(),
                );
                false
            }
        };
        if context.tables_included < context.tables_total {
            warnings.push(format!(
                "El esquema se recortó por tokens: {} de {} tablas enviadas",
                context.tables_included, context.tables_total
            ));
        }

        Ok(SqlRewriteSuggestionDto {
            sql: proposal.sql,
            explanation: proposal.explanation,
            warnings,
            destructive,
            estimated_prompt_tokens: Some(
                completion
                    .prompt_tokens
                    .unwrap_or_else(|| u32::try_from(estimated).unwrap_or(u32::MAX)),
            ),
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

    /// Proveedor con una respuesta fija; registra lo que se le envía.
    struct FakeRewriteProvider {
        response: Mutex<String>,
        requests: Mutex<Vec<(CompletionRequest, String)>>,
    }

    impl FakeRewriteProvider {
        fn new(response: &str) -> Self {
            Self {
                response: Mutex::new(response.to_owned()),
                requests: Mutex::default(),
            }
        }
    }

    #[async_trait::async_trait]
    impl AiProvider for FakeRewriteProvider {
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
                text: self.response.lock().expect("lock").clone(),
                prompt_tokens: None,
                completion_tokens: Some(7),
            })
        }

        async fn models(&self, _api_key: &str) -> AppResult<Vec<AiModel>> {
            Ok(Vec::new())
        }
    }

    struct FakeReader;

    #[async_trait::async_trait]
    impl CatalogReader for FakeReader {
        async fn snapshot(
            &self,
            profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            _ctx: &Ctx,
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
            self.configure_with(Some(8_000));
        }

        fn configure_with(&self, context_length: Option<u32>) {
            run(
                &SaveAiSettingsHandler::new(self.settings.clone(), self.keys.clone()),
                SaveAiSettings {
                    model: Some("vendor/model".to_owned()),
                    context_length,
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

        fn rewrite(
            &self,
            provider: &Arc<FakeRewriteProvider>,
            message: RewriteSql,
        ) -> AppResult<SqlRewriteSuggestionDto> {
            run(
                &RewriteSqlHandler::new(
                    self.settings.clone(),
                    self.keys.clone(),
                    provider.clone(),
                    self.schema.clone(),
                ),
                message,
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
    fn f_13_settings_without_saved_preferences_report_the_defaults() {
        let world = world();

        let get = GetSettingsHandler::new(world.settings.clone(), world.keys.clone());
        let dto = run(&get, GetSettings).expect("ajustes");

        assert_eq!(dto.theme, "dark");
        assert!(!dto.reduce_motion);
        assert_eq!(dto.density, "comfortable");
        assert_eq!(dto.language, "es");
        assert_eq!(dto.editor_font_size, 13);
        assert_eq!(dto.row_limit, 10_000);
        assert_eq!(dto.statement_timeout_ms, 0);
    }

    #[test]
    fn f_13_saved_preferences_come_back_and_keep_the_profile_and_the_assistant() {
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
        run(
            &SavePreferencesHandler::new(world.settings.clone()),
            SavePreferences {
                theme: "light".to_owned(),
                reduce_motion: true,
                density: "compact".to_owned(),
                language: "en".to_owned(),
                editor_font_size: 18,
                row_limit: 500,
                statement_timeout_ms: 30_000,
            },
        )
        .expect("preferencias");

        let get = GetSettingsHandler::new(world.settings.clone(), world.keys.clone());
        let dto = run(&get, GetSettings).expect("ajustes");
        assert_eq!(dto.theme, "light");
        assert!(dto.reduce_motion);
        assert_eq!(dto.density, "compact");
        assert_eq!(dto.language, "en");
        assert_eq!(dto.editor_font_size, 18);
        assert_eq!(dto.row_limit, 500);
        assert_eq!(dto.statement_timeout_ms, 30_000);
        assert_eq!(dto.display_name, "Ada");
        assert_eq!(dto.ai_model.as_deref(), Some("vendor/model"));
        assert_eq!(world.keys.get().expect("clave").as_deref(), Some("clave"));
    }

    #[test]
    fn f_13_onboarding_is_pending_until_it_is_completed_and_can_be_reset() {
        let world = world();
        let get = GetSettingsHandler::new(world.settings.clone(), world.keys.clone());

        assert!(!run(&get, GetSettings).expect("ajustes").onboarded);

        run(
            &CompleteOnboardingHandler::new(world.settings.clone()),
            CompleteOnboarding,
        )
        .expect("completar");
        assert!(run(&get, GetSettings).expect("ajustes").onboarded);

        run(
            &ResetOnboardingHandler::new(world.settings.clone()),
            ResetOnboarding,
        )
        .expect("resetear");
        assert!(!run(&get, GetSettings).expect("ajustes").onboarded);
    }

    #[test]
    fn f_13_completing_onboarding_keeps_profile_ai_and_preferences() {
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
        run(
            &SavePreferencesHandler::new(world.settings.clone()),
            SavePreferences {
                theme: "light".to_owned(),
                reduce_motion: true,
                density: "compact".to_owned(),
                language: "en".to_owned(),
                editor_font_size: 18,
                row_limit: 500,
                statement_timeout_ms: 30_000,
            },
        )
        .expect("preferencias");

        run(
            &CompleteOnboardingHandler::new(world.settings.clone()),
            CompleteOnboarding,
        )
        .expect("completar");

        let get = GetSettingsHandler::new(world.settings.clone(), world.keys.clone());
        let dto = run(&get, GetSettings).expect("ajustes");
        assert!(dto.onboarded);
        assert_eq!(dto.display_name, "Ada");
        assert_eq!(dto.email, "ada@example.com");
        assert_eq!(dto.ai_model.as_deref(), Some("vendor/model"));
        assert_eq!(dto.theme, "light");
        assert_eq!(dto.density, "compact");
        assert_eq!(dto.language, "en");
        assert_eq!(dto.editor_font_size, 18);
        assert_eq!(dto.row_limit, 500);
        assert_eq!(dto.statement_timeout_ms, 30_000);
    }

    #[test]
    fn f_13_resetting_onboarding_only_flips_the_flag() {
        let world = world();
        world.configure();
        run(
            &SaveProfileHandler::new(world.settings.clone()),
            SaveProfile {
                display_name: "Ada".to_owned(),
                email: String::new(),
            },
        )
        .expect("perfil");
        run(
            &CompleteOnboardingHandler::new(world.settings.clone()),
            CompleteOnboarding,
        )
        .expect("completar");

        run(
            &ResetOnboardingHandler::new(world.settings.clone()),
            ResetOnboarding,
        )
        .expect("resetear");

        let get = GetSettingsHandler::new(world.settings.clone(), world.keys.clone());
        let dto = run(&get, GetSettings).expect("ajustes");
        assert!(!dto.onboarded);
        assert_eq!(dto.display_name, "Ada");
        assert_eq!(dto.ai_model.as_deref(), Some("vendor/model"));
        assert_eq!(dto.theme, "dark");
    }

    #[test]
    fn f_13_invalid_preferences_are_rejected_without_touching_the_store() {
        let world = world();

        let error = run(
            &SavePreferencesHandler::new(world.settings.clone()),
            SavePreferences {
                theme: "neon".to_owned(),
                reduce_motion: false,
                density: "comfortable".to_owned(),
                language: "es".to_owned(),
                editor_font_size: 13,
                row_limit: 10_000,
                statement_timeout_ms: 0,
            },
        )
        .expect_err("tema inválido");
        assert_eq!(error.code(), "settings.invalid-theme");
        assert_eq!(world.settings.get().expect("leer"), Settings::default());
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

    fn rewrite_message() -> RewriteSql {
        RewriteSql {
            target: target(),
            current_sql: "SELECT id FROM customers".to_owned(),
            selection: None,
            instruction: "añade un filtro por fecha".to_owned(),
            dialect: "postgresql".to_owned(),
        }
    }

    #[test]
    fn f_20_rewrite_sends_schema_current_sql_selection_and_a_redacted_instruction() {
        let world = world();
        world.configure();
        let provider = Arc::new(FakeRewriteProvider::new(
            "```sql\nSELECT id FROM customers WHERE created_at >= now()\n```\nAñade el filtro.",
        ));

        let suggestion = world
            .rewrite(
                &provider,
                RewriteSql {
                    current_sql: "ALTER USER app PASSWORD 'hunter2'".to_owned(),
                    selection: Some("WHERE id = 1".to_owned()),
                    instruction: "conecta con postgres://ana:hunter2@db/x".to_owned(),
                    ..rewrite_message()
                },
            )
            .expect("propuesta");

        assert_eq!(
            suggestion.sql,
            "SELECT id FROM customers WHERE created_at >= now()"
        );
        assert!(suggestion.explanation.contains("Añade el filtro"));
        assert!(!suggestion.destructive);
        assert!(suggestion.warnings.is_empty(), "{:?}", suggestion.warnings);
        assert!(suggestion
            .estimated_prompt_tokens
            .is_some_and(|tokens| tokens > 0));

        let requests = provider.requests.lock().expect("lock");
        assert_eq!(requests.len(), 1);
        let (request, key) = &requests[0];
        assert_eq!(key, "clave");
        assert_eq!(request.model, "vendor/model");
        assert!(request.system.contains("postgresql"));
        assert!(request
            .system
            .contains("main.customers(id INTEGER PK NOT NULL)"));
        assert!(request.system.contains("no ejecutas"));
        let user = &request.messages[0].content;
        assert!(user.contains("Consulta actual"));
        assert!(user.contains("ALTER USER app PASSWORD '***'"), "{user}");
        assert!(user.contains("Selección"));
        assert!(user.contains("WHERE id = 1"));
        assert!(user.contains("Instrucción: conecta con postgres://***@db/x"));
        assert!(!user.contains("hunter2"), "{user}");
    }

    #[test]
    fn f_20_rewrite_accepts_plain_sql_and_reports_no_explanation() {
        let world = world();
        world.configure();
        let provider = Arc::new(FakeRewriteProvider::new("SELECT 1"));

        let suggestion = world
            .rewrite(&provider, rewrite_message())
            .expect("propuesta");

        assert_eq!(suggestion.sql, "SELECT 1");
        assert_eq!(suggestion.explanation, "");
        assert!(!suggestion.destructive);
    }

    #[test]
    fn f_20_rewrite_flags_destructive_sql_but_returns_it() {
        let world = world();
        world.configure();
        let provider = Arc::new(FakeRewriteProvider::new(
            "```sql\nDELETE FROM customers\n```\nBorra todo.",
        ));

        let suggestion = world
            .rewrite(&provider, rewrite_message())
            .expect("propuesta");

        assert_eq!(suggestion.sql, "DELETE FROM customers");
        assert!(suggestion.destructive);
        assert!(suggestion
            .warnings
            .iter()
            .any(|warning| warning.contains("destructiv")));
    }

    #[test]
    fn f_20_rewrite_warns_when_the_proposal_cannot_be_parsed() {
        let world = world();
        world.configure();
        let provider = Arc::new(FakeRewriteProvider::new(
            "```sql\n-- solo un comentario\n```",
        ));

        let suggestion = world
            .rewrite(&provider, rewrite_message())
            .expect("se devuelve igualmente");

        assert_eq!(suggestion.sql, "-- solo un comentario");
        assert!(!suggestion.destructive);
        assert!(suggestion
            .warnings
            .iter()
            .any(|warning| warning.contains("analizar")));
    }

    #[test]
    fn f_20_rewrite_returns_an_empty_sql_error_when_the_answer_has_no_sql() {
        let world = world();
        world.configure();
        let provider = Arc::new(FakeRewriteProvider::new("No sé qué cambiar"));

        let error = world
            .rewrite(&provider, rewrite_message())
            .expect_err("sin SQL");

        assert_eq!(error.code(), "assistant.empty-sql");
    }

    #[test]
    fn f_20_rewrite_never_leaves_the_machine_without_a_key() {
        let world = world();
        let provider = Arc::new(FakeRewriteProvider::new("SELECT 1"));

        let error = world
            .rewrite(&provider, rewrite_message())
            .expect_err("sin configurar");

        assert_eq!(error.code(), "assistant.not-configured");
        assert!(provider.requests.lock().expect("lock").is_empty());
    }

    #[test]
    fn f_20_rewrite_warns_when_the_schema_was_trimmed() {
        let world = world();
        world.configure_with(Some(3));
        let provider = Arc::new(FakeRewriteProvider::new("SELECT 1"));

        let suggestion = world
            .rewrite(&provider, rewrite_message())
            .expect("propuesta");

        assert!(suggestion
            .warnings
            .iter()
            .any(|warning| warning.contains("recort")));
    }

    /// Este handler solo recibe puertos de lectura y el proveedor: no existe ejecutor que pueda
    /// aplicar la propuesta. El test fija que la llamada únicamente produce la sugerencia.
    #[test]
    fn f_20_rewrite_only_proposes_and_never_executes_or_applies() {
        let world = world();
        world.configure();
        let provider = Arc::new(FakeRewriteProvider::new(
            "```sql\nDROP TABLE customers\n```",
        ));

        let suggestion = world
            .rewrite(&provider, rewrite_message())
            .expect("propuesta");

        assert_eq!(suggestion.sql, "DROP TABLE customers");
        assert_eq!(provider.requests.lock().expect("lock").len(), 1);
        // `suggestion.sql` es solo texto: no se ha enviado a ningún motor.
        assert!(suggestion.destructive);
    }
}
