// SPDX-License-Identifier: GPL-3.0-or-later

//! Puertos de perfiles y llavero, separados por lectura y escritura (CQRS + ISP).
//!
//! Las queries dependen solo de [`ConnectionReader`] y [`SecretReader`]; los comandos que
//! necesitan ambas caras usan los traits combinados [`ConnectionRepository`] y [`SecretStore`].

use crate::connections::domain::{ConnectionId, ConnectionProfile, ConnectionSecrets, SecretKind};
use crate::shared::AppResult;

/// Lectura de perfiles. Puerto de las queries: no muta ni expone operaciones de escritura.
pub trait ConnectionReader: Send + Sync {
    fn list(&self) -> AppResult<Vec<ConnectionProfile>>;

    fn find(&self, id: &ConnectionId) -> AppResult<Option<ConnectionProfile>>;
}

/// Escritura de perfiles. Puerto de los comandos.
pub trait ConnectionWriter: Send + Sync {
    fn save(&self, profile: &ConnectionProfile) -> AppResult<()>;

    /// Reemplaza el perfil completo, incluidas sus opciones.
    fn update(&self, profile: &ConnectionProfile) -> AppResult<()>;

    fn delete(&self, id: &ConnectionId) -> AppResult<()>;
}

/// Vista combinada para comandos que leen y escriben el mismo perfil.
pub trait ConnectionRepository: ConnectionReader + ConnectionWriter {}

impl<T: ConnectionReader + ConnectionWriter + ?Sized> ConnectionRepository for T {}

/// Lectura del llavero del sistema: el único sitio donde persisten los secretos.
pub trait SecretReader: Send + Sync {
    fn get(&self, id: &ConnectionId, kind: SecretKind) -> AppResult<Option<String>>;

    /// Indica si el secreto existe sin exponer su valor.
    fn exists(&self, id: &ConnectionId, kind: SecretKind) -> AppResult<bool> {
        Ok(self.get(id, kind)?.is_some())
    }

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

/// Escritura del llavero. Puerto de los comandos.
pub trait SecretWriter: Send + Sync {
    fn set(&self, id: &ConnectionId, kind: SecretKind, value: &str) -> AppResult<()>;

    fn delete(&self, id: &ConnectionId, kind: SecretKind) -> AppResult<()>;
}

/// Vista combinada del llavero para comandos que leen y escriben secretos.
pub trait SecretStore: SecretReader + SecretWriter {}

impl<T: SecretReader + SecretWriter + ?Sized> SecretStore for T {}
