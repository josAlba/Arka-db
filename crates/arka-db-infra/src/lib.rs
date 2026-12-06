// SPDX-License-Identifier: GPL-3.0-or-later

//! Adaptadores de infraestructura. Implementan puertos del núcleo; no contienen reglas de negocio.

pub mod clock;
pub mod ids;

pub use clock::SystemClock;
pub use ids::UuidIdGenerator;
