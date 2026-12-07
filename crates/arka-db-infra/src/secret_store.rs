// SPDX-License-Identifier: GPL-3.0-or-later

//! Llavero del sistema (Secret Service, Keychain o Credential Manager).

use arka_db_core::assistant::application::ApiKeyStore;
use arka_db_core::connections::application::SecretStore;
use arka_db_core::connections::{ConnectionId, SecretKind};
use arka_db_core::shared::{AppResult, DomainError};
use keyring::{Entry, Error};

const SERVICE: &str = "arka-db";

#[derive(Debug, Clone, Copy, Default)]
pub struct KeyringSecretStore;

fn unavailable(error: Error) -> DomainError {
    DomainError::new(
        "secrets.unavailable",
        "No se pudo usar el llavero del sistema",
    )
    .with_detail("cause", error.to_string())
}

fn entry(id: &ConnectionId, kind: SecretKind) -> AppResult<Entry> {
    let key = format!("connection.{}.{}", id.as_str(), kind.key());
    Entry::new(SERVICE, &key).map_err(unavailable)
}

impl SecretStore for KeyringSecretStore {
    fn set(&self, id: &ConnectionId, kind: SecretKind, value: &str) -> AppResult<()> {
        entry(id, kind)?.set_password(value).map_err(unavailable)
    }

    fn get(&self, id: &ConnectionId, kind: SecretKind) -> AppResult<Option<String>> {
        match entry(id, kind)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(unavailable(error)),
        }
    }

    fn delete(&self, id: &ConnectionId, kind: SecretKind) -> AppResult<()> {
        match entry(id, kind)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(error) => Err(unavailable(error)),
        }
    }
}

fn api_key_entry() -> AppResult<Entry> {
    Entry::new(SERVICE, "ai.openrouter.apiKey").map_err(unavailable)
}

impl ApiKeyStore for KeyringSecretStore {
    fn get(&self) -> AppResult<Option<String>> {
        match api_key_entry()?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(unavailable(error)),
        }
    }

    fn set(&self, key: &str) -> AppResult<()> {
        api_key_entry()?.set_password(key).map_err(unavailable)
    }

    fn delete(&self) -> AppResult<()> {
        match api_key_entry()?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(error) => Err(unavailable(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Toca el llavero real: `cargo test -p arka-db-infra -- --ignored`.
    #[test]
    #[ignore = "necesita un llavero desbloqueado"]
    fn f_01_6_round_trips_a_secret_in_the_system_keyring() {
        let store = KeyringSecretStore;
        let id = ConnectionId::new("prueba-automatica").expect("id");
        SecretStore::set(&store, &id, SecretKind::Password, "valor").expect("set");
        let read = SecretStore::get(&store, &id, SecretKind::Password);
        SecretStore::delete(&store, &id, SecretKind::Password).expect("delete");
        assert_eq!(read.expect("get").as_deref(), Some("valor"));
        assert_eq!(
            SecretStore::get(&store, &id, SecretKind::Password).expect("get"),
            None
        );
    }
}
