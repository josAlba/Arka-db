// SPDX-License-Identifier: GPL-3.0-or-later

//! Adaptadores de infraestructura. Implementan puertos del núcleo; no contienen reglas de negocio.

pub mod clock;
pub mod history_repository;
pub mod ids;
mod local_store;
mod openrouter;
pub mod profile_repository;
mod secret_store;
mod settings_repository;

pub use clock::SystemClock;
pub use history_repository::SqliteHistoryRepository;
pub use ids::UuidIdGenerator;
pub use openrouter::OpenRouterProvider;
pub use profile_repository::SqliteProfileRepository;
pub use secret_store::KeyringSecretStore;
pub use settings_repository::SqliteSettingsRepository;
