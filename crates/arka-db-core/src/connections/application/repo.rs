// SPDX-License-Identifier: GPL-3.0-or-later

use crate::connections::domain::{ConnectionId, ConnectionProfile, ConnectionSecrets, SecretKind};
use crate::shared::AppResult;

/// Puerto de persistencia de perfiles. Los secretos no se guardan aquí.
pub trait ConnectionRepository: Send + Sync {
    fn save(&self, profile: &ConnectionProfile) -> AppResult<()>;

    /// Reemplaza el perfil completo, incluidas sus opciones.
    fn update(&self, profile: &ConnectionProfile) -> AppResult<()>;

    fn list(&self) -> AppResult<Vec<ConnectionProfile>>;

    fn find(&self, id: &ConnectionId) -> AppResult<Option<ConnectionProfile>>;

    fn delete(&self, id: &ConnectionId) -> AppResult<()>;
}

/// Puerto del llavero del sistema: el único sitio donde persisten los secretos.
pub trait SecretStore: Send + Sync {
    fn set(&self, id: &ConnectionId, kind: SecretKind, value: &str) -> AppResult<()>;

    fn get(&self, id: &ConnectionId, kind: SecretKind) -> AppResult<Option<String>>;

    fn delete(&self, id: &ConnectionId, kind: SecretKind) -> AppResult<()>;

    /// Secretos que necesita abrir este perfil.
    fn resolve(&self, profile: &ConnectionProfile) -> AppResult<ConnectionSecrets> {
        let mut secrets = ConnectionSecrets::default();
        if profile.location().server_target().is_none() {
            return Ok(secrets);
        }
        for kind in SecretKind::ALL {
            if kind == SecretKind::Password || profile.ssh().is_some() {
                secrets.set(kind, self.get(profile.id(), kind)?);
            }
        }
        Ok(secrets)
    }
}
