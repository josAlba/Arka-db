// SPDX-License-Identifier: GPL-3.0-or-later

use crate::connections::domain::ConnectionId;
use crate::shared::AppResult;

/// Desbloqueos de escritura válidos solo durante la sesión actual.
///
/// El perfil de producción sigue bloqueado en persistencia; este puerto recuerda qué
/// conexiones se desbloquearon explícitamente y permite al ejecutor de consultas saltarse
/// la guardia de solo lectura para esa sesión.
pub trait SessionUnlocks: Send + Sync {
    fn unlock(&self, id: &ConnectionId) -> AppResult<()>;

    fn is_unlocked(&self, id: &ConnectionId) -> bool;

    fn clear(&self, id: &ConnectionId) -> AppResult<()>;
}
