// SPDX-License-Identifier: GPL-3.0-or-later

//! Adaptadores de motores de datos.
//!
//! En la oleada 0 el registro está vacío a propósito: no se anuncia un motor que aún no existe.
//! La primera rebanada implementará SQLite y lo añadirá a [`IMPLEMENTED_ENGINES`].

use arka_db_core::connections::EngineKind;

/// Motores con adaptador real disponible en esta build.
pub const IMPLEMENTED_ENGINES: &[EngineKind] = &[];

pub fn is_implemented(engine: EngineKind) -> bool {
    IMPLEMENTED_ENGINES.contains(&engine)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_00_xi_no_engine_is_announced_before_its_adapter_exists() {
        assert!(!is_implemented(EngineKind::Sqlite));
        assert!(!is_implemented(EngineKind::Postgres));
    }
}
