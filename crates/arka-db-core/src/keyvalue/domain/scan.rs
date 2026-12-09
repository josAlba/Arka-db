// SPDX-License-Identifier: GPL-3.0-or-later

use super::RedisKey;

/// Una página de `SCAN`: cursor siguiente, claves y cuántas examinó el servidor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyPage {
    cursor: u64,
    keys: Vec<RedisKey>,
    scanned: u64,
}

impl KeyPage {
    pub fn new(cursor: u64, keys: Vec<RedisKey>, scanned: u64) -> Self {
        Self {
            cursor,
            keys,
            scanned,
        }
    }

    /// `0` significa que el recorrido terminó.
    pub fn cursor(&self) -> u64 {
        self.cursor
    }

    pub fn keys(&self) -> &[RedisKey] {
        &self.keys
    }

    pub fn scanned(&self) -> u64 {
        self.scanned
    }

    pub fn is_last(&self) -> bool {
        self.cursor == 0
    }
}

/// Petición de `SCAN`. El patrón es opcional; siempre se pagina.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyScan {
    cursor: u64,
    pattern: Option<String>,
    count: u32,
}

impl KeyScan {
    /// Tamaño por defecto de una página.
    pub const DEFAULT_COUNT: u32 = 100;
    /// Tope para no pedir páginas gigantes que bloqueen el servidor.
    pub const MAX_COUNT: u32 = 1_000;

    /// Normaliza el patrón vacío a `None` y acota `count` a un rango seguro.
    pub fn new(cursor: u64, pattern: Option<String>, count: u32) -> Self {
        let pattern = pattern.and_then(|value| {
            let trimmed = value.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        });
        let count = if count == 0 {
            Self::DEFAULT_COUNT
        } else {
            count.min(Self::MAX_COUNT)
        };
        Self {
            cursor,
            pattern,
            count,
        }
    }

    pub fn cursor(&self) -> u64 {
        self.cursor
    }

    pub fn pattern(&self) -> Option<&str> {
        self.pattern.as_deref()
    }

    pub fn count(&self) -> u32 {
        self.count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyvalue::domain::KeyKind;

    #[test]
    fn f_10_1_scan_normalizes_empty_patterns_and_bounds_the_page() {
        let default = KeyScan::new(0, Some("   ".to_owned()), 0);
        assert_eq!(default.pattern(), None);
        assert_eq!(default.count(), KeyScan::DEFAULT_COUNT);

        let huge = KeyScan::new(4, Some("user:*".to_owned()), 50_000);
        assert_eq!(huge.cursor(), 4);
        assert_eq!(huge.pattern(), Some("user:*"));
        assert_eq!(huge.count(), KeyScan::MAX_COUNT);
    }

    #[test]
    fn f_10_1_page_knows_when_the_cursor_finishes() {
        let key = RedisKey::new("user:1", KeyKind::String);
        let page = KeyPage::new(0, vec![key], 1);
        assert!(page.is_last());
        assert_eq!(page.scanned(), 1);
        assert!(!KeyPage::new(7, Vec::new(), 10).is_last());
    }
}
