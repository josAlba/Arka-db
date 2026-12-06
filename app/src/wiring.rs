// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use arka_db_core::shared::{AppResult, Bus, IdGenerator};
use arka_db_core::system::{PingHandler, PingQuery};
use arka_db_infra::{SystemClock, UuidIdGenerator};

/// Construye el bus CQRS y registra los handlers disponibles.
///
/// Este es el único punto de composición: aquí se inyectan los adaptadores de infraestructura
/// cuando existan (SQLite, llavero, repositorios).
pub fn build_bus() -> AppResult<Bus> {
    let mut bus = Bus::new();

    let ids = UuidIdGenerator::new();
    let clock = Arc::new(SystemClock::new());
    let implemented_engines = arka_db_engines::IMPLEMENTED_ENGINES.len();

    bus.register_query::<PingQuery, _>(PingHandler::new(
        "Arka DB",
        env!("CARGO_PKG_VERSION"),
        ids.next_id(),
        implemented_engines,
        clock,
    ))?;

    Ok(bus)
}
