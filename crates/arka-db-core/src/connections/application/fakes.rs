// SPDX-License-Identifier: GPL-3.0-or-later

//! Dobles en memoria de los puertos de conexiones, solo para tests.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use super::{ConnectionReader, ConnectionWriter, SecretReader, SecretWriter, SessionUnlocks};
use crate::connections::domain::{ConnectionId, ConnectionProfile, SecretKind};
use crate::shared::{AppResult, DomainError};

#[derive(Default)]
pub struct FakeRepository {
    pub profiles: Mutex<Vec<ConnectionProfile>>,
    pub reject_save: bool,
    /// Simula un almacén local que falla al borrar el perfil.
    pub reject_delete: bool,
}

impl ConnectionReader for FakeRepository {
    fn list(&self) -> AppResult<Vec<ConnectionProfile>> {
        Ok(self.profiles.lock().expect("lock").clone())
    }

    fn find(&self, id: &ConnectionId) -> AppResult<Option<ConnectionProfile>> {
        Ok(self.list()?.into_iter().find(|profile| profile.id() == id))
    }
}

impl ConnectionWriter for FakeRepository {
    fn save(&self, profile: &ConnectionProfile) -> AppResult<()> {
        if self.reject_save {
            return Err(DomainError::new("connections.duplicate-name", "duplicado"));
        }
        self.profiles.lock().expect("lock").push(profile.clone());
        Ok(())
    }

    fn update(&self, profile: &ConnectionProfile) -> AppResult<()> {
        for stored in self.profiles.lock().expect("lock").iter_mut() {
            if stored.id() == profile.id() {
                *stored = profile.clone();
            }
        }
        Ok(())
    }

    fn delete(&self, id: &ConnectionId) -> AppResult<()> {
        if self.reject_delete {
            return Err(DomainError::new(
                "connections.storage-error",
                "El almacén local rechazó el borrado",
            ));
        }
        self.profiles
            .lock()
            .expect("lock")
            .retain(|profile| profile.id() != id);
        Ok(())
    }
}

/// Desbloqueos de sesión en memoria para los tests.
#[derive(Default)]
pub struct FakeSessionUnlocks(pub Mutex<HashSet<String>>);

impl SessionUnlocks for FakeSessionUnlocks {
    fn unlock(&self, id: &ConnectionId) -> AppResult<()> {
        self.0.lock().expect("lock").insert(id.as_str().to_owned());
        Ok(())
    }

    fn is_unlocked(&self, id: &ConnectionId) -> bool {
        self.0.lock().expect("lock").contains(id.as_str())
    }

    fn clear(&self, id: &ConnectionId) -> AppResult<()> {
        self.0.lock().expect("lock").remove(id.as_str());
        Ok(())
    }
}

#[derive(Default)]
pub struct FakeSecrets {
    pub entries: Mutex<HashMap<(String, SecretKind), String>>,
    /// Simula un llavero que rechaza borrar.
    pub reject_delete: bool,
    /// Simula un llavero que rechaza borrar solo este tipo de secreto (fallo a medias).
    pub reject_delete_of: Option<SecretKind>,
}

impl SecretReader for FakeSecrets {
    fn get(&self, id: &ConnectionId, kind: SecretKind) -> AppResult<Option<String>> {
        let key = (id.as_str().to_owned(), kind);
        Ok(self.entries.lock().expect("lock").get(&key).cloned())
    }

    fn exists(&self, id: &ConnectionId, kind: SecretKind) -> AppResult<bool> {
        let key = (id.as_str().to_owned(), kind);
        Ok(self.entries.lock().expect("lock").contains_key(&key))
    }
}

impl SecretWriter for FakeSecrets {
    fn set(&self, id: &ConnectionId, kind: SecretKind, value: &str) -> AppResult<()> {
        let key = (id.as_str().to_owned(), kind);
        self.entries
            .lock()
            .expect("lock")
            .insert(key, value.to_owned());
        Ok(())
    }

    fn delete(&self, id: &ConnectionId, kind: SecretKind) -> AppResult<()> {
        if self.reject_delete || self.reject_delete_of == Some(kind) {
            return Err(DomainError::new(
                "connections.secret-store-error",
                "El llavero rechazó el borrado",
            ));
        }
        let key = (id.as_str().to_owned(), kind);
        self.entries.lock().expect("lock").remove(&key);
        Ok(())
    }
}
