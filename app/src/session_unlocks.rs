// SPDX-License-Identifier: GPL-3.0-or-later

//! Desbloqueos de escritura en memoria, válidos solo mientras dure la sesión.

use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard};

use arka_db_core::connections::application::SessionUnlocks;
use arka_db_core::connections::domain::ConnectionId;
use arka_db_core::shared::{AppResult, DomainError};

/// Recuerda qué conexiones de producción se desbloquearon explícitamente.
#[derive(Default)]
pub struct InMemorySessionUnlocks {
    unlocked: Mutex<HashSet<String>>,
}

impl InMemorySessionUnlocks {
    fn lock(&self) -> AppResult<MutexGuard<'_, HashSet<String>>> {
        self.unlocked.lock().map_err(|_| {
            DomainError::new(
                "connections.session-poisoned",
                "El registro de desbloqueos de la sesión no está disponible",
            )
        })
    }
}

impl SessionUnlocks for InMemorySessionUnlocks {
    fn unlock(&self, id: &ConnectionId) -> AppResult<()> {
        self.lock()?.insert(id.as_str().to_owned());
        Ok(())
    }

    fn is_unlocked(&self, id: &ConnectionId) -> bool {
        self.unlocked
            .lock()
            .map(|unlocked| unlocked.contains(id.as_str()))
            .unwrap_or(false)
    }

    fn clear(&self, id: &ConnectionId) -> AppResult<()> {
        self.lock()?.remove(id.as_str());
        Ok(())
    }
}
