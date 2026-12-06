// SPDX-License-Identifier: GPL-3.0-or-later

use arka_db_core::shared::IdGenerator;

/// Genera identificadores UUID v4 para agregados y sesiones.
#[derive(Debug, Clone, Copy, Default)]
pub struct UuidIdGenerator;

impl UuidIdGenerator {
    pub fn new() -> Self {
        Self
    }
}

impl IdGenerator for UuidIdGenerator {
    fn next_id(&self) -> String {
        uuid::Uuid::new_v4().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_00_xi_uuid_generator_returns_distinct_valid_ids() {
        let generator = UuidIdGenerator::new();
        let first = generator.next_id();
        let second = generator.next_id();

        assert_ne!(first, second);
        assert!(uuid::Uuid::parse_str(&first).is_ok());
        assert!(uuid::Uuid::parse_str(&second).is_ok());
    }
}
