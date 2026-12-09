// SPDX-License-Identifier: GPL-3.0-or-later

//! Puerto del catálogo de motores.

use crate::drivers::domain::DriverDescriptor;

/// Fuente del catálogo estático de motores. La implementación vive en `arka-db-engines`.
pub trait DriverRegistry: Send + Sync {
    fn list(&self) -> Vec<DriverDescriptor>;
}
