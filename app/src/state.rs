// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::Path;
use std::sync::Arc;

use arka_db_core::shared::{AppResult, Bus, CancellationRegistry};

use crate::wiring;

/// Estado compartido de la aplicación: bus CQRS y peticiones cancelables.
pub struct AppState {
    pub bus: Arc<Bus>,
    pub cancellations: CancellationRegistry,
}

impl AppState {
    pub fn new(store: &Path) -> AppResult<Self> {
        Ok(Self {
            bus: Arc::new(wiring::build_bus(store)?),
            cancellations: CancellationRegistry::new(),
        })
    }
}
