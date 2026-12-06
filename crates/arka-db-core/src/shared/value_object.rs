// SPDX-License-Identifier: GPL-3.0-or-later

/// Contrato mínimo de un value object: inmutable y con igualdad estructural.
pub trait ValueObject {
    type Value;

    fn value(&self) -> &Self::Value;
}
