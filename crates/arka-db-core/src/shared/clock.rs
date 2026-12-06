// SPDX-License-Identifier: GPL-3.0-or-later

use crate::shared::Timestamp;

/// Puerto de tiempo. La implementación vive en infraestructura; el dominio solo lo consume.
pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
}
