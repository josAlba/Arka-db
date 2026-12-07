// SPDX-License-Identifier: GPL-3.0-or-later

//! Adaptadores de infraestructura. Implementan puertos del núcleo; no contienen reglas de negocio.

pub mod clock;
pub mod ids;
pub mod profile_repository;
mod secret_store;

pub use clock::SystemClock;
pub use ids::UuidIdGenerator;
pub use profile_repository::SqliteProfileRepository;
pub use secret_store::KeyringSecretStore;
