// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use arka_db_core::shared::{AppResult, Bus, CancellationRegistry};

use crate::wiring;

/// Estado compartido de la aplicación: bus CQRS y peticiones cancelables.
pub struct AppState {
    pub bus: Arc<Bus>,
    pub cancellations: CancellationRegistry,
}

impl AppState {
    pub fn new() -> AppResult<Self> {
        Ok(Self {
            bus: Arc::new(wiring::build_bus()?),
            cancellations: CancellationRegistry::new(),
        })
    }
}
