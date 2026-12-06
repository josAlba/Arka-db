// SPDX-License-Identifier: GPL-3.0-or-later

/// Política de escritura de una conexión.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ReadOnlyPolicy {
    /// La conexión admite escritura si el resto de guardias lo permite.
    #[default]
    Writable,
    /// Solo lectura hasta un desbloqueo explícito con confirmación.
    Locked,
}

impl ReadOnlyPolicy {
    pub fn is_locked(self) -> bool {
        matches!(self, Self::Locked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_07_1_read_only_policy_reports_its_state() {
        assert!(ReadOnlyPolicy::Locked.is_locked());
        assert!(!ReadOnlyPolicy::Writable.is_locked());
        assert_eq!(ReadOnlyPolicy::default(), ReadOnlyPolicy::Writable);
    }
}
