// SPDX-License-Identifier: GPL-3.0-or-later

//! Contexto `drivers`: catálogo de motores, protocolos y capacidades (F-19).

pub mod application;
pub mod domain;

pub use domain::{
    Capability, DriverDescriptor, DriverSpec, DriverStatus, EngineCapabilities, EngineFamily,
};
