// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared kernel: errores, bus CQRS, contexto de ejecución, tiempo e identidad.
//!
//! Es la base común de todos los contextos. No contiene reglas de negocio concretas.

mod bus;
mod cancel;
mod clock;
mod ctx;
mod error;
mod ids;
mod page;
pub mod redaction;
mod timestamp;
mod value_object;

pub use bus::{Bus, Handler};
pub use cancel::{CancelRegistration, CancelToken, CancellationRegistry, MAX_ACTIVE_REQUESTS};
pub use clock::Clock;
pub use ctx::{Ctx, EventSink};
pub use error::{AppResult, DomainError};
pub use ids::IdGenerator;
pub use page::Page;
pub use redaction::redact_secrets;
pub use timestamp::Timestamp;
pub use value_object::ValueObject;
