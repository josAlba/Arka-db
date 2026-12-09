// SPDX-License-Identifier: GPL-3.0-or-later

/// Política de escritura de una conexión (F-01.3, F-07.1).
///
/// Falla cerrado: sin decisión explícita, una conexión es de solo lectura.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ReadOnlyPolicy {
    /// La conexión admite escritura si el resto de guardias lo permite.
    Writable,
    /// Solo lectura hasta un desbloqueo explícito con confirmación.
    #[default]
    Locked,
}

impl ReadOnlyPolicy {
    pub fn is_locked(self) -> bool {
        matches!(self, Self::Locked)
    }

    pub fn is_writable(self) -> bool {
        matches!(self, Self::Writable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_07_1_read_only_policy_reports_its_state() {
        assert!(ReadOnlyPolicy::Locked.is_locked());
        assert!(!ReadOnlyPolicy::Writable.is_locked());
        assert!(ReadOnlyPolicy::Writable.is_writable());
        assert!(
            ReadOnlyPolicy::default().is_locked(),
            "el valor por defecto falla cerrado: sin decisión explícita no se escribe"
        );
    }
}
