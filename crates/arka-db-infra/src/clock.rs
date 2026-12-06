// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::{SystemTime, UNIX_EPOCH};

use arka_db_core::shared::{Clock, Timestamp};

/// Reloj del sistema. Es el único lugar donde se lee la hora real.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl SystemClock {
    pub fn new() -> Self {
        Self
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or(0);

        Timestamp::from_unix_millis(i64::try_from(millis).unwrap_or(i64::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_00_xi_system_clock_returns_a_real_timestamp() {
        let now = SystemClock::new().now();

        assert!(!now.is_epoch());
        assert!(now.as_unix_millis() > 1_700_000_000_000);
    }
}
