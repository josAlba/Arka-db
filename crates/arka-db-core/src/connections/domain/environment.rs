// SPDX-License-Identifier: GPL-3.0-or-later

use super::ReadOnlyPolicy;

/// Entorno operativo de una conexión. Se muestra como insignia, nunca como color de toda la tarjeta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Environment {
    /// Alias semántico de `development`; se mantiene el nombre corto en el código.
    Dev,
    Test,
    Staging,
    Prod,
}

impl Environment {
    pub fn is_production(self) -> bool {
        matches!(self, Self::Prod)
    }

    pub fn badge_label(self) -> &'static str {
        match self {
            Self::Dev => "DEVELOPMENT",
            Self::Test => "TEST",
            Self::Staging => "STAGING",
            Self::Prod => "PRODUCTION",
        }
    }

    /// Producción nace bloqueada; el resto de entornos nacen en escritura.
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
        assert_eq!(
            Environment::Test.default_read_only_policy(),
            ReadOnlyPolicy::Writable,
            "test nace en escritura como development y staging"
        );
    }

    #[test]
    fn f_01_3_environment_has_a_semantic_badge() {
        assert_eq!(Environment::Dev.badge_label(), "DEVELOPMENT");
        assert_eq!(Environment::Test.badge_label(), "TEST");
        assert_eq!(Environment::Staging.badge_label(), "STAGING");
        assert_eq!(Environment::Prod.badge_label(), "PRODUCTION");
        assert!(Environment::Prod.is_production());
        assert!(!Environment::Dev.is_production());
        assert!(!Environment::Test.is_production());
    }
}
