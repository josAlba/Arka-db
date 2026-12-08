// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::Path;
use std::sync::Arc;

use arka_db_contract::assistant::{
    AskAssistant, ForgetApiKey, GetSettings, ListModels, PreviewContext, SaveAiSettings,
    SaveProfile,
};
use arka_db_contract::catalog::{ReadCatalog, RefreshCatalog};
use arka_db_contract::connection::{
    CreateConnection, CreateSqliteConnection, DeleteConnection, DuplicateConnection,
    ListConnections, ReadConnection, SetConnectionGroup, SetFavorite, TestConnection,
    UnlockConnection, UpdateAppearance, UpdateConnection,
};
use arka_db_contract::map::ServerMapQuery;
use arka_db_contract::query::{ExecuteQuery, PreviewQuery};
use arka_db_core::assistant::application::{
    AiProvider, ApiKeyStore, AskAssistantHandler, ForgetApiKeyHandler, GetSettingsHandler,
    ListModelsHandler, PreviewContextHandler, SaveAiSettingsHandler, SaveProfileHandler,
    SchemaSource, SettingsRepository,
};
use arka_db_core::catalog::application::{CatalogReader, ReadCatalogHandler};
use arka_db_core::connections::application::ConnectionRepository;
use arka_db_core::connections::application::{
    CreateConnectionHandler, CreateSqliteConnectionHandler, DeleteConnectionHandler,
    DuplicateConnectionHandler, ListConnectionsHandler, ReadConnectionHandler, SecretStore,
    SessionUnlocks, SetConnectionGroupHandler, SetFavoriteHandler, TestConnectionHandler,
    UnlockConnectionHandler, UpdateAppearanceHandler, UpdateConnectionHandler,
};
use arka_db_core::map::application::ServerMapHandler;
use arka_db_core::query::{
    ConfirmationSigner, ConnectionReader, ExecuteQueryHandler, PreviewQueryHandler, QueryExecutor,
};
use arka_db_core::shared::{AppResult, Bus, Clock, IdGenerator};
use arka_db_core::system::{PingHandler, PingQuery};
use arka_db_engines::{CatalogReaderRouter, QueryExecutorRouter};
use arka_db_infra::{
    KeyringSecretStore, OpenRouterProvider, SqliteProfileRepository, SqliteSettingsRepository,
    SystemClock, UuidIdGenerator,
};

use crate::confirmation::{HmacConfirmationSigner, RepositoryConnectionReader};
use crate::session_unlocks::InMemorySessionUnlocks;

/// Construye el bus CQRS y registra los handlers disponibles.
///
/// Este es el único punto de composición: aquí se inyectan los adaptadores de infraestructura
/// cuando existan (SQLite, llavero, repositorios).
pub fn build_bus(store: &Path) -> AppResult<Bus> {
    let mut bus = Bus::new();

    let ids = UuidIdGenerator::new();
    let instance_id = ids.next_id();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let repository: Arc<dyn ConnectionRepository> = Arc::new(SqliteProfileRepository::open(store)?);
    let catalog_reader: Arc<dyn CatalogReader> =
        Arc::new(CatalogReaderRouter::new(Arc::clone(&clock)));
    let query_executor: Arc<dyn QueryExecutor> = Arc::new(QueryExecutorRouter::new());
    let signer: Arc<dyn ConfirmationSigner> =
        Arc::new(HmacConfirmationSigner::new(Arc::clone(&clock))?);
    let connection_reader: Arc<dyn ConnectionReader> =
        Arc::new(RepositoryConnectionReader::new(Arc::clone(&repository)));
    let secrets: Arc<dyn SecretStore> = Arc::new(KeyringSecretStore);
    let session: Arc<dyn SessionUnlocks> = Arc::new(InMemorySessionUnlocks::default());
    let implemented_engines = arka_db_engines::IMPLEMENTED_ENGINES.len();

    bus.register_command::<CreateSqliteConnection, _>(CreateSqliteConnectionHandler::new(
        Arc::clone(&repository),
        Arc::new(UuidIdGenerator::new()),
    ))?;
    bus.register_command::<CreateConnection, _>(CreateConnectionHandler::new(
        Arc::clone(&repository),
        Arc::clone(&secrets),
        Arc::new(UuidIdGenerator::new()),
    ))?;
    bus.register_command::<UpdateAppearance, _>(UpdateAppearanceHandler::new(Arc::clone(
        &repository,
    )))?;
    bus.register_query::<ReadConnection, _>(ReadConnectionHandler::new(
        Arc::clone(&repository),
        Arc::clone(&secrets),
    ))?;
    bus.register_command::<UpdateConnection, _>(UpdateConnectionHandler::new(
        Arc::clone(&repository),
        Arc::clone(&secrets),
        Arc::clone(&session),
    ))?;
    bus.register_command::<DeleteConnection, _>(DeleteConnectionHandler::new(
        Arc::clone(&repository),
        Arc::clone(&secrets),
        Arc::clone(&session),
    ))?;
    bus.register_command::<DuplicateConnection, _>(DuplicateConnectionHandler::new(
        Arc::clone(&repository),
        Arc::clone(&secrets),
        Arc::new(UuidIdGenerator::new()),
    ))?;
    bus.register_command::<SetFavorite, _>(SetFavoriteHandler::new(Arc::clone(&repository)))?;
    bus.register_command::<SetConnectionGroup, _>(SetConnectionGroupHandler::new(Arc::clone(
        &repository,
    )))?;
    bus.register_command::<UnlockConnection, _>(UnlockConnectionHandler::new(
        Arc::clone(&repository),
        Arc::clone(&session),
    ))?;
    bus.register_query::<TestConnection, _>(TestConnectionHandler::new(
        Arc::clone(&catalog_reader),
        Arc::clone(&clock),
    ))?;
    bus.register_query::<ListConnections, _>(ListConnectionsHandler::new(Arc::clone(&repository)))?;
    bus.register_query::<ReadCatalog, _>(ReadCatalogHandler::new(
        Arc::clone(&repository),
        Arc::clone(&catalog_reader),
        Arc::clone(&secrets),
    ))?;
    bus.register_query::<RefreshCatalog, _>(ReadCatalogHandler::new(
        Arc::clone(&repository),
        Arc::clone(&catalog_reader),
        Arc::clone(&secrets),
    ))?;
    bus.register_query::<PreviewQuery, _>(PreviewQueryHandler::new(
        Arc::clone(&connection_reader),
        Arc::clone(&signer),
        Arc::clone(&clock),
    ))?;
    bus.register_command::<ExecuteQuery, _>(ExecuteQueryHandler::new(
        Arc::clone(&repository),
        Arc::clone(&secrets),
        query_executor,
        signer,
        Arc::clone(&clock),
        Arc::new(ids),
        Arc::clone(&session),
    ))?;
    register_assistant(
        &mut bus,
        SchemaSource {
            repository: Arc::clone(&repository),
            reader: Arc::clone(&catalog_reader),
            secrets: Arc::clone(&secrets),
        },
        store,
    )?;
    bus.register_query::<ServerMapQuery, _>(ServerMapHandler::new(
        repository,
        catalog_reader,
        Arc::clone(&clock),
        secrets,
    ))?;
    bus.register_query::<PingQuery, _>(PingHandler::new(
        "Arka DB",
        env!("CARGO_PKG_VERSION"),
        instance_id,
        implemented_engines,
        clock,
    ))?;

    Ok(bus)
}

fn register_assistant(bus: &mut Bus, schema: SchemaSource, store: &Path) -> AppResult<()> {
    let settings: Arc<dyn SettingsRepository> = Arc::new(SqliteSettingsRepository::open(store)?);
    let keys: Arc<dyn ApiKeyStore> = Arc::new(KeyringSecretStore);
    let provider: Arc<dyn AiProvider> = Arc::new(OpenRouterProvider::default());

    bus.register_query::<GetSettings, _>(GetSettingsHandler::new(
        Arc::clone(&settings),
        Arc::clone(&keys),
    ))?;
    bus.register_command::<SaveProfile, _>(SaveProfileHandler::new(Arc::clone(&settings)))?;
    bus.register_command::<SaveAiSettings, _>(SaveAiSettingsHandler::new(
        Arc::clone(&settings),
        Arc::clone(&keys),
    ))?;
    bus.register_command::<ForgetApiKey, _>(ForgetApiKeyHandler::new(Arc::clone(&keys)))?;
    bus.register_query::<ListModels, _>(ListModelsHandler::new(
        Arc::clone(&keys),
        Arc::clone(&provider),
    ))?;
    bus.register_query::<PreviewContext, _>(PreviewContextHandler::new(
        Arc::clone(&settings),
        schema.clone(),
    ))?;
    bus.register_query::<AskAssistant, _>(AskAssistantHandler::new(
        settings, keys, provider, schema,
    ))?;
    Ok(())
}
