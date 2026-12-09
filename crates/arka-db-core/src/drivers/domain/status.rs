// SPDX-License-Identifier: GPL-3.0-or-later

//! Estado de madurez de un motor en el catálogo.

/// Estado de un motor dentro del registro estático (ADR-0013).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DriverStatus {
    /// Tiene adaptador probado y se puede seleccionar.
    Available,
    /// Tiene adaptador parcial; se puede seleccionar, pero la UI avisa.
    Beta,
    /// Aparece en el catálogo como hoja de ruta; no se puede conectar.
    Planned,
}

impl DriverStatus {
    /// Solo los motores disponibles o en beta se pueden elegir en el wizard.
    pub fn is_selectable(self) -> bool {
        matches!(self, Self::Available | Self::Beta)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_19_1_only_available_and_beta_are_selectable() {
        assert!(DriverStatus::Available.is_selectable());
        assert!(DriverStatus::Beta.is_selectable());
        assert!(!DriverStatus::Planned.is_selectable());
    }
}
