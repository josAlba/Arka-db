// SPDX-License-Identifier: GPL-3.0-or-later

//! Ajustes locales en SQLite (clave/valor). La clave de IA no pasa por aquí.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use arka_db_core::assistant::application::{SettingsReader, SettingsWriter};
use arka_db_core::assistant::domain::{AiSettings, Settings, UserProfile};
use arka_db_core::shared::{AppResult, DomainError};
use rusqlite::{params, Connection};

pub struct SqliteSettingsRepository {
    connection: Mutex<Connection>,
}

impl SqliteSettingsRepository {
    pub fn open(path: impl AsRef<Path>) -> AppResult<Self> {
        let connection = Connection::open(path).map_err(storage)?;
        connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
            )
            .map_err(storage)?;
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }
}

fn storage(error: rusqlite::Error) -> DomainError {
    DomainError::new(
        "settings.storage",
        "No se pudieron guardar o leer los ajustes",
    )
    .with_detail("cause", error.to_string())
}

impl SqliteSettingsRepository {
    fn lock(&self) -> AppResult<MutexGuard<'_, Connection>> {
        self.connection
            .lock()
            .map_err(|_| DomainError::new("settings.storage", "Ajustes no disponibles"))
    }
}

impl SettingsReader for SqliteSettingsRepository {
    fn get(&self) -> AppResult<Settings> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare("SELECT key, value FROM settings")
            .map_err(storage)?;
        let values: HashMap<String, String> = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(storage)?
            .collect::<Result<_, _>>()
            .map_err(storage)?;
        let text = |key: &str| values.get(key).map(String::as_str);
        Ok(Settings {
            profile: UserProfile::new(
                text("profile.name").unwrap_or_default(),
                text("profile.email").unwrap_or_default(),
            )?,
            ai: AiSettings::new(
                text("ai.model"),
                text("ai.context_length").and_then(|value| value.parse().ok()),
            )?,
        })
    }
}

impl SettingsWriter for SqliteSettingsRepository {
    fn save(&self, settings: &Settings) -> AppResult<()> {
        let values = [
            ("profile.name", settings.profile.display_name().to_owned()),
            ("profile.email", settings.profile.email().to_owned()),
            (
                "ai.model",
                settings.ai.model().unwrap_or_default().to_owned(),
            ),
            (
                "ai.context_length",
                settings
                    .ai
                    .context_length()
                    .map_or_else(String::new, |length| length.to_string()),
            ),
        ];
        let mut connection = self.lock()?;
        let transaction = connection.transaction().map_err(storage)?;
        for (key, value) in values {
            transaction
                .execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2)
                     ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                    params![key, value],
                )
                .map_err(storage)?;
        }
        transaction.commit().map_err(storage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_11_settings_survive_reopening_the_store() {
        let path = std::env::temp_dir().join(format!("arka-ajustes-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut settings = SqliteSettingsRepository::open(&path)
            .expect("abrir")
            .get()
            .expect("vacío");
        assert_eq!(settings, Settings::default());

        settings.profile = UserProfile::new("Ada", "ada@example.com").expect("perfil");
        settings.ai = AiSettings::new(Some("vendor/model"), Some(8_000)).expect("ia");
        SqliteSettingsRepository::open(&path)
            .expect("abrir")
            .save(&settings)
            .expect("guardar");

        let reopened = SqliteSettingsRepository::open(&path).expect("abrir");
        assert_eq!(reopened.get().expect("leer"), settings);

        settings.ai = AiSettings::default();
        reopened.save(&settings).expect("quitar modelo");
        assert_eq!(reopened.get().expect("leer"), settings);
        std::fs::remove_file(path).expect("limpiar");
    }
}
