// SPDX-License-Identifier: GPL-3.0-or-later

//! Dominio del contexto `drivers`: catálogo estático de motores (ADR-0013).

mod capabilities;
mod descriptor;
mod family;
mod status;

pub use capabilities::{Capability, EngineCapabilities};
pub use descriptor::{DriverDescriptor, DriverSpec};
pub use family::EngineFamily;
pub use status::DriverStatus;
