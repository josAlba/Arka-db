// SPDX-License-Identifier: GPL-3.0-or-later

/// Marca temporal en milisegundos desde la época Unix.
///
/// El dominio nunca lee el reloj: recibe un [`Clock`](crate::shared::Clock) inyectado.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(i64);

impl Timestamp {
    pub const fn from_unix_millis(millis: i64) -> Self {
        Self(millis)
    }

    pub const fn as_unix_millis(self) -> i64 {
        self.0
    }

    pub const fn is_epoch(self) -> bool {
        self.0 == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_00_xi_timestamp_round_trips_milliseconds() {
        let timestamp = Timestamp::from_unix_millis(1_700_000_000_123);

        assert_eq!(timestamp.as_unix_millis(), 1_700_000_000_123);
        assert!(!timestamp.is_epoch());
        assert!(Timestamp::default().is_epoch());
    }
}
