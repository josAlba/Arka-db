// SPDX-License-Identifier: GPL-3.0-or-later

use super::ReadOnlyPolicy;

/// Entorno operativo de una conexión. Se muestra como insignia, nunca como color de toda la tarjeta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Environment {
    Dev,
    Staging,
    Prod,
}

impl Environment {
    pub fn is_production(self) -> bool {
        matches!(self, Self::Prod)
    }

    pub fn badge_label(self) -> &'static str {
        match self {
            Self::Dev => "DEV",
            Self::Staging => "STAGING",
            Self::Prod => "PROD",
        }
    }

    /// Producción nace bloqueada; dev y staging nacen en escritura.
    pub fn default_read_only_policy(self) -> ReadOnlyPolicy {
        if self.is_production() {
            ReadOnlyPolicy::Locked
        } else {
            ReadOnlyPolicy::Writable
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_01_3_production_is_read_only_by_default() {
        assert_eq!(
            Environment::Prod.default_read_only_policy(),
            ReadOnlyPolicy::Locked
        );
        assert_eq!(
            Environment::Staging.default_read_only_policy(),
            ReadOnlyPolicy::Writable
        );
        assert_eq!(
            Environment::Dev.default_read_only_policy(),
            ReadOnlyPolicy::Writable
        );
    }

    #[test]
    fn f_01_3_environment_has_a_semantic_badge() {
        assert_eq!(Environment::Dev.badge_label(), "DEV");
        assert_eq!(Environment::Staging.badge_label(), "STAGING");
        assert_eq!(Environment::Prod.badge_label(), "PROD");
        assert!(Environment::Prod.is_production());
        assert!(!Environment::Dev.is_production());
    }
}
