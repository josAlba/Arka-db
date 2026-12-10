// SPDX-License-Identifier: GPL-3.0-or-later

//! Ajustes locales en SQLite (clave/valor). La clave de IA no pasa por aquí.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use crate::local_store;
use arka_db_core::assistant::application::{SettingsReader, SettingsWriter};
use arka_db_core::assistant::domain::{
    AiSettings, OnboardingState, Preferences, Settings, UserProfile,
};
use arka_db_core::shared::{AppResult, DomainError};
use rusqlite::{params, Connection};

pub struct SqliteSettingsRepository {
    connection: Mutex<Connection>,
}

impl SqliteSettingsRepository {
    pub fn open(path: impl AsRef<Path>) -> AppResult<Self> {
        let connection = local_store::open(path).map_err(storage)?;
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
        let number = |key: &str| values.get(key).and_then(|value| value.parse::<u32>().ok());
        let defaults = Preferences::default();
        let reduce_motion = text("ui.reduce_motion").map_or(defaults.reduce_motion(), |value| {
            matches!(value, "true" | "1")
        });
        let preferences = Preferences::new(
            text("ui.theme").unwrap_or_else(|| defaults.theme().as_str()),
            reduce_motion,
            text("ui.density").unwrap_or_else(|| defaults.density().as_str()),
            text("ui.language").unwrap_or_else(|| defaults.language().as_str()),
            number("editor.font_size").unwrap_or(defaults.editor_font_size()),
            number("editor.row_limit").unwrap_or(defaults.row_limit()),
            number("editor.statement_timeout_ms").unwrap_or(defaults.statement_timeout_ms()),
        )
        // Un valor corrupto en disco nunca impide abrir la app: vuelven los valores por defecto.
        .unwrap_or(defaults);
        Ok(Settings {
            profile: UserProfile::new(
                text("profile.name").unwrap_or_default(),
                text("profile.email").unwrap_or_default(),
            )?,
            ai: AiSettings::new(
                text("ai.model"),
                text("ai.context_length").and_then(|value| value.parse().ok()),
            )?,
            preferences,
            // La marca ausente o corrupta se trata como pendiente.
            onboarding: OnboardingState::new(matches!(text("ui.onboarded"), Some("true" | "1"))),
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
            ("ui.theme", settings.preferences.theme().as_str().to_owned()),
            (
                "ui.reduce_motion",
                settings.preferences.reduce_motion().to_string(),
            ),
            (
                "ui.density",
                settings.preferences.density().as_str().to_owned(),
            ),
            (
                "ui.language",
                settings.preferences.language().as_str().to_owned(),
            ),
            (
                "editor.font_size",
                settings.preferences.editor_font_size().to_string(),
            ),
            (
                "editor.row_limit",
                settings.preferences.row_limit().to_string(),
            ),
            (
                "editor.statement_timeout_ms",
                settings.preferences.statement_timeout_ms().to_string(),
            ),
            (
                "ui.onboarded",
                settings.onboarding.is_complete().to_string(),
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
    use arka_db_core::assistant::domain::Preferences;

    use super::*;

    fn temp_store(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("arka-ajustes-{}-{name}.sqlite", std::process::id()))
    }

    #[test]
    fn f_13_preferences_survive_reopening_the_store() {
        let path = temp_store("preferences");
        let _ = std::fs::remove_file(&path);

        let mut settings = SqliteSettingsRepository::open(&path)
            .expect("abrir")
            .get()
            .expect("vacío");
        assert_eq!(settings.preferences, Preferences::default());

        settings.preferences =
            Preferences::new("light", true, "compact", "en", 20, 250, 15_000).expect("prefs");
        SqliteSettingsRepository::open(&path)
            .expect("abrir")
            .save(&settings)
            .expect("guardar");

        let reopened = SqliteSettingsRepository::open(&path).expect("abrir");
        assert_eq!(reopened.get().expect("leer"), settings);
        std::fs::remove_file(path).expect("limpiar");
    }

    #[test]
    fn f_13_onboarding_defaults_to_pending_when_the_key_is_absent() {
        let path = temp_store("onboarding-absent");
        let _ = std::fs::remove_file(&path);

        let settings = SqliteSettingsRepository::open(&path)
            .expect("abrir")
            .get()
            .expect("vacío");

        assert!(!settings.onboarding.is_complete());
        std::fs::remove_file(path).expect("limpiar");
    }

    #[test]
    fn f_13_onboarding_survives_reopening_and_resets_without_losing_other_settings() {
        let path = temp_store("onboarding-roundtrip");
        let _ = std::fs::remove_file(&path);

        let mut settings = SqliteSettingsRepository::open(&path)
            .expect("abrir")
            .get()
            .expect("vacío");
        settings.profile = UserProfile::new("Ada", "ada@example.com").expect("perfil");
        settings.preferences =
            Preferences::new("light", true, "compact", "en", 20, 250, 15_000).expect("prefs");
        settings.onboarding.complete();
        SqliteSettingsRepository::open(&path)
            .expect("abrir")
            .save(&settings)
            .expect("guardar");

        let reopened = SqliteSettingsRepository::open(&path).expect("abrir");
        let loaded = reopened.get().expect("leer");
        assert!(loaded.onboarding.is_complete());
        assert_eq!(loaded.profile, settings.profile);
        assert_eq!(loaded.preferences, settings.preferences);

        let mut reset = loaded;
        reset.onboarding.reset();
        reopened.save(&reset).expect("resetear");

        let again = SqliteSettingsRepository::open(&path)
            .expect("abrir")
            .get()
            .expect("leer");
        assert!(!again.onboarding.is_complete());
        assert_eq!(again.profile, settings.profile);
        assert_eq!(again.preferences, settings.preferences);
        std::fs::remove_file(path).expect("limpiar");
    }

    #[test]
    fn f_13_a_corrupt_onboarding_value_is_treated_as_pending() {
        let path = temp_store("onboarding-corrupt");
        let _ = std::fs::remove_file(&path);
        let store = SqliteSettingsRepository::open(&path).expect("abrir");
        store
            .lock()
            .expect("lock")
            .execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)",
                params!["ui.onboarded", "quizá"],
            )
            .expect("sembrar valor inválido");

        assert!(!store.get().expect("leer").onboarding.is_complete());
        std::fs::remove_file(path).expect("limpiar");
    }

    #[test]
    fn f_13_corrupt_preferences_fall_back_to_defaults() {
        let path = temp_store("corrupt");
        let _ = std::fs::remove_file(&path);
        let store = SqliteSettingsRepository::open(&path).expect("abrir");
        store
            .lock()
            .expect("lock")
            .execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)",
                params!["ui.theme", "neon"],
            )
            .expect("sembrar valor inválido");

        assert_eq!(
            store.get().expect("leer").preferences,
            Preferences::default()
        );
        std::fs::remove_file(path).expect("limpiar");
    }

    #[test]
    fn f_13_settings_save_waits_for_a_concurrent_writer_of_the_local_store() {
        use crate::local_store::tests::{hold_write_lock, journal_mode, temp_store};

        let path = temp_store("settings-concurrent");
        let repository = SqliteSettingsRepository::open(&path).expect("abrir");

        assert_eq!(journal_mode(&path), "wal");
        let blocker = hold_write_lock(&path, std::time::Duration::from_millis(200));
        let saved = repository.save(&Settings::default());
        blocker.join().expect("bloqueador");

        saved.expect("sin database is locked");
    }

    #[test]
    fn f_13_settings_store_only_non_secret_keys() {
        let path = temp_store("keys");
        let _ = std::fs::remove_file(&path);
        let mut settings = SqliteSettingsRepository::open(&path)
            .expect("abrir")
            .get()
            .expect("vacío");
        settings.preferences =
            Preferences::new("system", false, "comfortable", "es", 14, 1_000, 0).expect("prefs");
        SqliteSettingsRepository::open(&path)
            .expect("abrir")
            .save(&settings)
            .expect("guardar");

        let connection = Connection::open(&path).expect("abrir crudo");
        let mut statement = connection
            .prepare("SELECT key FROM settings ORDER BY key")
            .expect("consulta");
        let mut keys = statement
            .query_map([], |row| row.get::<_, String>(0))
            .expect("filas")
            .collect::<Result<Vec<_>, _>>()
            .expect("claves");
        keys.sort();
        assert_eq!(
            keys,
            [
                "ai.context_length",
                "ai.model",
                "editor.font_size",
                "editor.row_limit",
                "editor.statement_timeout_ms",
                "profile.email",
                "profile.name",
                "ui.density",
                "ui.language",
                "ui.onboarded",
                "ui.reduce_motion",
                "ui.theme",
            ]
        );
        std::fs::remove_file(path).expect("limpiar");
    }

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
