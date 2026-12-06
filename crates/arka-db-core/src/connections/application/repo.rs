// SPDX-License-Identifier: GPL-3.0-or-later

use crate::connections::domain::{ConnectionId, ConnectionProfile};
use crate::shared::AppResult;

/// Puerto de persistencia de perfiles. Los secretos no se guardan aquí.
pub trait ConnectionRepository: Send + Sync {
    fn save(&self, profile: &ConnectionProfile) -> AppResult<()>;

    fn list(&self) -> AppResult<Vec<ConnectionProfile>>;

    fn find(&self, id: &ConnectionId) -> AppResult<Option<ConnectionProfile>>;
}
