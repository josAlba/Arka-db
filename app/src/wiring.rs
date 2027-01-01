// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::Path;
use std::sync::Arc;

use arka_db_contract::advisor::OptimizeDatabase;
use arka_db_contract::assistant::{
    AskAssistant, CompleteOnboarding, ForgetApiKey, GetSettings, ListModels, PreviewContext,
    ResetOnboarding, RewriteSql, SaveAiSettings, SavePreferences, SaveProfile,
};
use arka_db_contract::backup::{ListBackups, ReadBackupJob, StartDump, StartRestore};
use arka_db_contract::catalog::{ReadCatalog, RefreshCatalog};
use arka_db_contract::connection::{
    CreateConnection, CreateSqliteConnection, DeleteConnection, DuplicateConnection,
    ListConnections, ReadConnection, SetConnectionGroup, SetFavorite, TestConnection,
    UnlockConnection, UpdateAppearance, UpdateConnection,
};
use arka_db_contract::data::{DataApply, DataPageQuery};
use arka_db_contract::driver::ListDrivers;
use arka_db_contract::health::{ReadHealth, ReadQueryStats};
use arka_db_contract::history::{
    ClearHistory, DeleteSavedQuery, ListAudit, ListHistory, ListSavedQueries, SaveQuery,
};
use arka_db_contract::map::ServerMapQuery;
use arka_db_contract::query::{ExecuteQuery, PreviewQuery};
use arka_db_contract::redis::{ReadRedisKey, RedisScan, RunRedisCommand};
use arka_db_contract::schema::{
    ApplyMigration, CompareSchemas, PlanMigration, ReadDdl, ReadSchemaGraph,
};
use arka_db_core::advisor::application::OptimizeDatabaseHandler;
use arka_db_core::assistant::application::{
    AiProvider, ApiKeyReader, ApiKeyWriter, AskAssistantHandler, CompleteOnboardingHandler,
    ForgetApiKeyHandler, GetSettingsHandler, ListModelsHandler, PreviewContextHandler,
    ResetOnboardingHandler, RewriteSqlHandler, SaveAiSettingsHandler, SavePreferencesHandler,
    SaveProfileHandler, SchemaSource, SettingsReader, SettingsRepository,
};
use arka_db_core::backup::application::{
    BackupHistory, BackupJobStore, BackupRunner, ListBackupsHandler, ReadBackupJobHandler,
    RestoreRunner, StartDumpHandler, StartRestoreHandler,
};
use arka_db_core::catalog::application::{CatalogReader, ReadCatalogHandler};
use arka_db_core::connections::application::{
    ConnectionReader as ConnectionsReader, ConnectionRepository, ConnectionWriter,
    CreateConnectionHandler, CreateSqliteConnectionHandler, DeleteConnectionHandler,
    DuplicateConnectionHandler, ListConnectionsHandler, ReadConnectionHandler, SecretReader,
    SecretStore, SecretWriter, SessionUnlocks, SetConnectionGroupHandler, SetFavoriteHandler,
    TestConnectionHandler, UnlockConnectionHandler, UpdateAppearanceHandler,
    UpdateConnectionHandler,
};
use arka_db_core::data::application::{
    ApplyDataChangesHandler, DataReader, DataWriter, ReadDataPageHandler,
};
use arka_db_core::drivers::application::{DriverRegistry, ListDriversHandler};
use arka_db_core::health::application::{
    HealthReader, QueryStatsReader, ReadHealthHandler, ReadQueryStatsHandler,
};
use arka_db_core::history::application::{
    AuditReader, AuditTrail, AuditWriter, ClearHistoryHandler, ConnectionHistoryPurger,
    DeleteSavedQueryHandler, HistoryReader, HistoryWriter, ListAuditHandler, ListHistoryHandler,
    ListSavedQueriesHandler, SaveQueryHandler, SavedQueryReader, SavedQueryWriter,
};
use arka_db_core::keyvalue::application::{
    KeyValueReader, ReadRedisKeyHandler, RedisCommandExecutor, RunRedisCommandHandler,
    ScanRedisKeysHandler,
};
use arka_db_core::map::application::ServerMapHandler;
use arka_db_core::query::application::SessionInvalidator;
use arka_db_core::query::{
    ConfirmationSigner, ConnectionReader as QueryConnectionReader, ExecuteQueryHandler,
    PreviewQueryHandler, QueryExecutor, QueryRecorder,
};
use arka_db_core::schema::application::{
    ApplyMigrationHandler, CompareSchemasHandler, PlanMigrationHandler, ReadDdlHandler,
    ReadSchemaGraphHandler,
};
use arka_db_core::shared::{AppResult, Bus, Clock, IdGenerator};
use arka_db_core::system::{PingHandler, PingQuery};
use arka_db_engines::{
    BackupSettings, CatalogReaderRouter, DataRouter, DumpRouter, HealthRouter, KeyValueRouter,
    MapCatalogCache, QueryExecutorRouter, RestoreRouter, StaticDriverRegistry,
};
use arka_db_infra::{
    KeyringSecretStore, OpenRouterProvider, SqliteHistoryRepository, SqliteProfileRepository,
    SqliteSettingsRepository, SystemClock, UuidIdGenerator,
};

use crate::backup_store::InMemoryBackupStore;
use crate::confirmation::{HmacConfirmationSigner, RepositoryConnectionReader};
use crate::session_unlocks::InMemorySessionUnlocks;

/// Construye el bus CQRS y registra los handlers disponibles.
///
/// Este es el único punto de composición: aquí se inyectan los adaptadores de infraestructura
/// cuando existan (SQLite, llavero, repositorios).
pub fn build_bus(store: &Path) -> AppResult<Bus> {
    let mut bus = Bus::new();

    let ids: Arc<dyn IdGenerator> = Arc::new(UuidIdGenerator::new());
    let instance_id = ids.next_id();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    // Una sola instancia del repositorio, proyectada a los puertos de lectura y escritura.
    let profile_store = Arc::new(SqliteProfileRepository::open(store)?);
    let history_store = Arc::new(SqliteHistoryRepository::open(store)?);
    let history_reader: Arc<dyn HistoryReader> = history_store.clone();
    let history_writer: Arc<dyn HistoryWriter> = history_store.clone();
    let saved_reader: Arc<dyn SavedQueryReader> = history_store.clone();
    let saved_writer: Arc<dyn SavedQueryWriter> = history_store.clone();
    let audit_reader: Arc<dyn AuditReader> = history_store.clone();
    let audit_writer: Arc<dyn AuditWriter> = history_store.clone();
    let history_purger: Arc<dyn ConnectionHistoryPurger> = history_store.clone();
    let query_recorder: Arc<dyn QueryRecorder> = history_store;
    let audit_trail = AuditTrail::new(
        Arc::clone(&audit_writer),
        Arc::clone(&clock),
        Arc::clone(&ids),
    );
    let repository: Arc<dyn ConnectionRepository> = profile_store.clone();
    let connections_reader: Arc<dyn ConnectionsReader> = profile_store.clone();
    let connections_writer: Arc<dyn ConnectionWriter> = profile_store.clone();
    let catalog_router = Arc::new(CatalogReaderRouter::new(Arc::clone(&clock)));
    // Una sola caché de catálogo: el mapa la usa en lote y leer/refrescar invalida su entrada.
    let catalog_reader: Arc<dyn CatalogReader> = Arc::new(MapCatalogCache::new(catalog_router));
    let query_router = Arc::new(QueryExecutorRouter::new());
    // Restaurar, editar o borrar una conexión descarta las sesiones que cachea el ejecutor SQL
    // (#69): misma instancia.
    let query_sessions: Arc<dyn SessionInvalidator> = query_router.clone();
    let query_executor: Arc<dyn QueryExecutor> = query_router;
    let data_router = Arc::new(DataRouter::new());
    let data_reader: Arc<dyn DataReader> = data_router.clone();
    let data_writer: Arc<dyn DataWriter> = data_router;
    let keyvalue_router = Arc::new(KeyValueRouter::new());
    let keyvalue_reader: Arc<dyn KeyValueReader> = keyvalue_router.clone();
    let redis_commands: Arc<dyn RedisCommandExecutor> = keyvalue_router;
    let health = Arc::new(HealthRouter::new(Arc::clone(&clock)));
    let health_reader: Arc<dyn HealthReader> = health.clone();
    let stats_reader: Arc<dyn QueryStatsReader> = health;
    let signer: Arc<dyn ConfirmationSigner> =
        Arc::new(HmacConfirmationSigner::new(Arc::clone(&clock))?);
    let connection_reader: Arc<dyn QueryConnectionReader> = Arc::new(
        RepositoryConnectionReader::new(Arc::clone(&connections_reader)),
    );
    let secrets_store = Arc::new(KeyringSecretStore);
    let secrets: Arc<dyn SecretStore> = secrets_store.clone();
    let secrets_reader: Arc<dyn SecretReader> = secrets_store.clone();
    let secrets_writer: Arc<dyn SecretWriter> = secrets_store.clone();
    let session: Arc<dyn SessionUnlocks> = Arc::new(InMemorySessionUnlocks::default());
    let implemented_engines = arka_db_engines::IMPLEMENTED_ENGINES.len();
    let driver_registry: Arc<dyn DriverRegistry> = Arc::new(StaticDriverRegistry::try_new()?);

    let backup_settings = BackupSettings::default().with_backup_dir(
        store
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("backups"),
    );
    let dump_runner: Arc<dyn BackupRunner> =
        Arc::new(DumpRouter::new(Arc::clone(&clock), backup_settings.clone()));
    let restore_runner: Arc<dyn RestoreRunner> =
        Arc::new(RestoreRouter::new(Arc::clone(&clock), backup_settings));
    let backups = Arc::new(InMemoryBackupStore::default());
    let backup_jobs: Arc<dyn BackupJobStore> = backups.clone();
    let backup_history: Arc<dyn BackupHistory> = backups;

    bus.register_command::<CreateSqliteConnection, _>(CreateSqliteConnectionHandler::new(
        Arc::clone(&connections_writer),
        Arc::new(UuidIdGenerator::new()),
    ))?;
    bus.register_command::<CreateConnection, _>(CreateConnectionHandler::new(
        Arc::clone(&connections_writer),
        Arc::clone(&secrets_writer),
        Arc::new(UuidIdGenerator::new()),
    ))?;
    bus.register_command::<UpdateAppearance, _>(UpdateAppearanceHandler::new(Arc::clone(
        &repository,
    )))?;
    bus.register_query::<ReadConnection, _>(ReadConnectionHandler::new(
        Arc::clone(&connections_reader),
        Arc::clone(&secrets_reader),
    ))?;
    bus.register_command::<UpdateConnection, _>(
        UpdateConnectionHandler::new(
            Arc::clone(&repository),
            Arc::clone(&secrets),
            Arc::clone(&session),
        )
        .with_session_invalidator(Arc::clone(&query_sessions)),
    )?;
    bus.register_command::<DeleteConnection, _>(
        DeleteConnectionHandler::new(
            Arc::clone(&repository),
            Arc::clone(&secrets),
            Arc::clone(&session),
        )
        .with_history_purge(history_purger)
        .with_session_invalidator(Arc::clone(&query_sessions)),
    )?;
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
        Arc::clone(&connections_reader),
        Arc::clone(&session),
    ))?;
    bus.register_query::<TestConnection, _>(TestConnectionHandler::new(
        Arc::clone(&catalog_reader),
        Arc::clone(&clock),
        Arc::clone(&connections_reader),
        Arc::clone(&secrets_reader),
    ))?;
    bus.register_query::<ListConnections, _>(ListConnectionsHandler::new(Arc::clone(
        &connections_reader,
    )))?;
    bus.register_query::<ReadCatalog, _>(ReadCatalogHandler::new(
        Arc::clone(&connections_reader),
        Arc::clone(&catalog_reader),
        Arc::clone(&secrets_reader),
    ))?;
    bus.register_query::<RefreshCatalog, _>(ReadCatalogHandler::new(
        Arc::clone(&connections_reader),
        Arc::clone(&catalog_reader),
        Arc::clone(&secrets_reader),
    ))?;
    bus.register_query::<ReadSchemaGraph, _>(ReadSchemaGraphHandler::new(
        Arc::clone(&connections_reader),
        Arc::clone(&secrets_reader),
        Arc::clone(&catalog_reader),
    ))?;
    bus.register_query::<ReadDdl, _>(ReadDdlHandler::new(
        Arc::clone(&connections_reader),
        Arc::clone(&secrets_reader),
        Arc::clone(&catalog_reader),
    ))?;
    bus.register_query::<CompareSchemas, _>(CompareSchemasHandler::new(
        Arc::clone(&connections_reader),
        Arc::clone(&secrets_reader),
        Arc::clone(&catalog_reader),
    ))?;
    bus.register_query::<PlanMigration, _>(PlanMigrationHandler::new())?;
    bus.register_query::<ReadHealth, _>(ReadHealthHandler::new(
        Arc::clone(&connections_reader),
        Arc::clone(&secrets_reader),
        Arc::clone(&health_reader),
    ))?;
    bus.register_query::<ReadQueryStats, _>(ReadQueryStatsHandler::new(
        Arc::clone(&connections_reader),
        Arc::clone(&secrets_reader),
        Arc::clone(&stats_reader),
    ))?;
    bus.register_query::<RedisScan, _>(ScanRedisKeysHandler::new(
        Arc::clone(&connections_reader),
        Arc::clone(&secrets_reader),
        Arc::clone(&keyvalue_reader),
    ))?;
    bus.register_query::<ReadRedisKey, _>(ReadRedisKeyHandler::new(
        Arc::clone(&connections_reader),
        Arc::clone(&secrets_reader),
        Arc::clone(&keyvalue_reader),
    ))?;
    bus.register_command::<RunRedisCommand, _>(
        RunRedisCommandHandler::new(
            Arc::clone(&connections_reader),
            Arc::clone(&secrets_reader),
            redis_commands,
        )
        .with_session_unlocks(Arc::clone(&session))
        .with_audit(audit_trail.clone()),
    )?;
    bus.register_query::<OptimizeDatabase, _>(OptimizeDatabaseHandler::new(
        Arc::clone(&connections_reader),
        Arc::clone(&secrets_reader),
        Arc::clone(&catalog_reader),
        Arc::clone(&health_reader),
        Arc::clone(&stats_reader),
        Arc::clone(&clock),
    ))?;
    bus.register_query::<PreviewQuery, _>(PreviewQueryHandler::new(
        Arc::clone(&connection_reader),
        Arc::clone(&signer),
        Arc::clone(&clock),
    ))?;
    bus.register_command::<ExecuteQuery, _>(ExecuteQueryHandler::new(
        Arc::clone(&connections_reader),
        Arc::clone(&secrets_reader),
        Arc::clone(&query_executor),
        Arc::clone(&signer),
        Arc::clone(&clock),
        Arc::clone(&ids),
        Arc::clone(&session),
        query_recorder,
    ))?;
    bus.register_command::<ApplyMigration, _>(ApplyMigrationHandler::new(
        Arc::clone(&connections_reader),
        Arc::clone(&secrets_reader),
        query_executor,
        signer,
        Arc::clone(&session),
        Arc::clone(&clock),
        Arc::clone(&ids),
        audit_writer,
    ))?;
    bus.register_query::<DataPageQuery, _>(ReadDataPageHandler::new(
        Arc::clone(&connections_reader),
        Arc::clone(&secrets_reader),
        data_reader,
    ))?;
    bus.register_command::<DataApply, _>(
        ApplyDataChangesHandler::new(
            Arc::clone(&connections_reader),
            Arc::clone(&secrets_reader),
            data_writer,
        )
        .with_session_unlocks(Arc::clone(&session))
        .with_audit(audit_trail.clone()),
    )?;
    bus.register_query::<ListHistory, _>(ListHistoryHandler::new(history_reader))?;
    bus.register_command::<ClearHistory, _>(ClearHistoryHandler::new(history_writer))?;
    bus.register_query::<ListSavedQueries, _>(ListSavedQueriesHandler::new(saved_reader))?;
    bus.register_command::<SaveQuery, _>(SaveQueryHandler::new(
        Arc::clone(&saved_writer),
        Arc::clone(&clock),
        Arc::clone(&ids),
    ))?;
    bus.register_command::<DeleteSavedQuery, _>(DeleteSavedQueryHandler::new(saved_writer))?;
    bus.register_query::<ListAudit, _>(ListAuditHandler::new(audit_reader))?;
    bus.register_command::<StartDump, _>(StartDumpHandler::new(
        Arc::clone(&connections_reader),
        Arc::clone(&secrets_reader),
        Arc::clone(&dump_runner),
        Arc::clone(&backup_jobs),
        Arc::clone(&backup_history),
        Arc::clone(&clock),
        Arc::new(UuidIdGenerator::new()),
    ))?;
    bus.register_command::<StartRestore, _>(
        StartRestoreHandler::new(
            Arc::clone(&connections_reader),
            Arc::clone(&secrets_reader),
            dump_runner,
            restore_runner,
            Arc::clone(&backup_jobs),
            Arc::clone(&backup_history),
            Arc::clone(&session),
            Arc::clone(&clock),
            Arc::new(UuidIdGenerator::new()),
        )
        .with_session_invalidator(query_sessions),
    )?;
    bus.register_query::<ReadBackupJob, _>(ReadBackupJobHandler::new(backup_jobs))?;
    bus.register_query::<ListBackups, _>(ListBackupsHandler::new(backup_history))?;
    register_assistant(
        &mut bus,
        SchemaSource {
            repository: Arc::clone(&connections_reader),
            reader: Arc::clone(&catalog_reader),
            secrets: Arc::clone(&secrets_reader),
        },
        store,
    )?;
    bus.register_query::<ServerMapQuery, _>(ServerMapHandler::new(
        connections_reader,
        catalog_reader,
        Arc::clone(&clock),
        secrets_reader,
    ))?;
    bus.register_query::<PingQuery, _>(PingHandler::new(
        "Arka DB",
        env!("CARGO_PKG_VERSION"),
        instance_id,
        implemented_engines,
        clock,
    ))?;
    bus.register_query::<ListDrivers, _>(ListDriversHandler::new(driver_registry))?;

    Ok(bus)
}

fn register_assistant(bus: &mut Bus, schema: SchemaSource, store: &Path) -> AppResult<()> {
    let settings_store = Arc::new(SqliteSettingsRepository::open(store)?);
    let settings: Arc<dyn SettingsRepository> = settings_store.clone();
    let settings_reader: Arc<dyn SettingsReader> = settings_store.clone();
    let key_store = Arc::new(KeyringSecretStore);
    let keys_reader: Arc<dyn ApiKeyReader> = key_store.clone();
    let keys_writer: Arc<dyn ApiKeyWriter> = key_store.clone();
    let provider: Arc<dyn AiProvider> = Arc::new(OpenRouterProvider::default());

    bus.register_query::<GetSettings, _>(GetSettingsHandler::new(
        Arc::clone(&settings_reader),
        Arc::clone(&keys_reader),
    ))?;
    bus.register_command::<SaveProfile, _>(SaveProfileHandler::new(Arc::clone(&settings)))?;
    bus.register_command::<SavePreferences, _>(SavePreferencesHandler::new(Arc::clone(&settings)))?;
    bus.register_command::<CompleteOnboarding, _>(CompleteOnboardingHandler::new(Arc::clone(
        &settings,
    )))?;
    bus.register_command::<ResetOnboarding, _>(ResetOnboardingHandler::new(Arc::clone(&settings)))?;
    bus.register_command::<SaveAiSettings, _>(SaveAiSettingsHandler::new(
        Arc::clone(&settings),
        Arc::clone(&keys_writer),
    ))?;
    bus.register_command::<ForgetApiKey, _>(ForgetApiKeyHandler::new(Arc::clone(&keys_writer)))?;
    bus.register_query::<ListModels, _>(ListModelsHandler::new(
        Arc::clone(&keys_reader),
        Arc::clone(&provider),
    ))?;
    bus.register_query::<PreviewContext, _>(PreviewContextHandler::new(
        Arc::clone(&settings_reader),
        schema.clone(),
    ))?;
    bus.register_query::<AskAssistant, _>(AskAssistantHandler::new(
        Arc::clone(&settings_reader),
        Arc::clone(&keys_reader),
        Arc::clone(&provider),
        schema.clone(),
    ))?;
    bus.register_query::<RewriteSql, _>(RewriteSqlHandler::new(
        settings_reader,
        keys_reader,
        provider,
        schema,
    ))?;
    Ok(())
}
