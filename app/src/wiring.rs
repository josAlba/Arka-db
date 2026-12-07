// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use arka_db_contract::catalog::ReadCatalog;
use arka_db_contract::connection::{
    CreateConnection, CreateSqliteConnection, ListConnections, TestConnection, UpdateAppearance,
};
use arka_db_contract::map::ServerMapQuery;
use arka_db_core::catalog::application::{CatalogReader, ReadCatalogHandler};
use arka_db_core::connections::application::ConnectionRepository;
use arka_db_core::connections::application::{
    CreateConnectionHandler, CreateSqliteConnectionHandler, ListConnectionsHandler, SecretStore,
    TestConnectionHandler, UpdateAppearanceHandler,
};
use arka_db_core::map::application::ServerMapHandler;
use arka_db_core::shared::{AppResult, Bus, Clock, IdGenerator};
use arka_db_core::system::{PingHandler, PingQuery};
use arka_db_engines::CatalogReaderRouter;
use arka_db_infra::{KeyringSecretStore, SqliteProfileRepository, SystemClock, UuidIdGenerator};

/// Construye el bus CQRS y registra los handlers disponibles.
///
/// Este es el único punto de composición: aquí se inyectan los adaptadores de infraestructura
/// cuando existan (SQLite, llavero, repositorios).
pub fn build_bus() -> AppResult<Bus> {
    let mut bus = Bus::new();

    let ids = UuidIdGenerator::new();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let repository: Arc<dyn ConnectionRepository> =
        Arc::new(SqliteProfileRepository::open("arka-db-connections.sqlite")?);
    let catalog_reader: Arc<dyn CatalogReader> =
        Arc::new(CatalogReaderRouter::new(Arc::clone(&clock)));
    let secrets: Arc<dyn SecretStore> = Arc::new(KeyringSecretStore);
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
    bus.register_query::<ServerMapQuery, _>(ServerMapHandler::new(
        repository,
        catalog_reader,
        Arc::clone(&clock),
        secrets,
    ))?;
    bus.register_query::<PingQuery, _>(PingHandler::new(
        "Arka DB",
        env!("CARGO_PKG_VERSION"),
        ids.next_id(),
        implemented_engines,
        clock,
    ))?;

    Ok(bus)
}
