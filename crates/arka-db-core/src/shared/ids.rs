// SPDX-License-Identifier: GPL-3.0-or-later

/// Puerto de generación de identificadores. El dominio nunca genera ids por su cuenta.
pub trait IdGenerator: Send + Sync {
    fn next_id(&self) -> String;
}
