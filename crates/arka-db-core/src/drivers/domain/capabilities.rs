// SPDX-License-Identifier: GPL-3.0-or-later

//! Matriz de capacidades de un motor.

/// Capacidad declarada por un motor. La UI oculta o deshabilita lo no soportado (F-19.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Capability {
    Sql,
    Schemas,
    MultipleDatabases,
    MaterializedViews,
    Routines,
    Triggers,
    Sequences,
    UserTypes,
    Explain,
    Cancellation,
    Transactions,
    Returning,
    Ddl,
    Backup,
    Keyspace,
}

impl Capability {
    /// Número de capacidades conocidas.
    pub const COUNT: usize = 15;

    fn index(self) -> usize {
        match self {
            Self::Sql => 0,
            Self::Schemas => 1,
            Self::MultipleDatabases => 2,
            Self::MaterializedViews => 3,
            Self::Routines => 4,
            Self::Triggers => 5,
            Self::Sequences => 6,
            Self::UserTypes => 7,
            Self::Explain => 8,
            Self::Cancellation => 9,
            Self::Transactions => 10,
            Self::Returning => 11,
            Self::Ddl => 12,
            Self::Backup => 13,
            Self::Keyspace => 14,
        }
    }
}

/// Conjunto inmutable de capacidades. Por defecto, todo está deshabilitado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineCapabilities {
    flags: [bool; Capability::COUNT],
}

impl Default for EngineCapabilities {
    fn default() -> Self {
        Self {
            flags: [false; Capability::COUNT],
        }
    }
}

impl EngineCapabilities {
    /// Ninguna capacidad declarada.
    pub fn none() -> Self {
        Self::default()
    }

    /// Construye el conjunto a partir de las capacidades declaradas.
    pub fn of(capabilities: &[Capability]) -> Self {
        capabilities
            .iter()
            .copied()
            .fold(Self::none(), |current, capability| current.with(capability))
    }

    /// Añade una capacidad.
    pub fn with(mut self, capability: Capability) -> Self {
        self.flags[capability.index()] = true;
        self
    }

    /// Indica si el motor declara la capacidad.
    pub fn has(self, capability: Capability) -> bool {
        self.flags[capability.index()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_19_3_capabilities_start_disabled_and_report_only_declared_ones() {
        let capabilities = EngineCapabilities::none()
            .with(Capability::Sql)
            .with(Capability::Transactions);

        assert!(capabilities.has(Capability::Sql));
        assert!(capabilities.has(Capability::Transactions));
        assert!(!capabilities.has(Capability::Keyspace));
        assert!(!capabilities.has(Capability::Backup));
    }

    #[test]
    fn f_19_3_capabilities_can_be_built_from_a_declaration() {
        let capabilities =
            EngineCapabilities::of(&[Capability::Keyspace, Capability::MultipleDatabases]);

        assert!(capabilities.has(Capability::Keyspace));
        assert!(capabilities.has(Capability::MultipleDatabases));
        assert!(!capabilities.has(Capability::Sql));
    }
}
