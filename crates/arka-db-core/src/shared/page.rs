// SPDX-License-Identifier: GPL-3.0-or-later

/// Página de un read model paginado por cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<T> {
    items: Vec<T>,
    next_cursor: Option<String>,
    total: Option<u64>,
}

impl<T> Page<T> {
    pub fn new(items: Vec<T>, next_cursor: Option<String>, total: Option<u64>) -> Self {
        Self {
            items,
            next_cursor,
            total,
        }
    }

    pub fn items(&self) -> &[T] {
        &self.items
    }

    pub fn next_cursor(&self) -> Option<&str> {
        self.next_cursor.as_deref()
    }

    pub fn total(&self) -> Option<u64> {
        self.total
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn map<U>(self, mut transform: impl FnMut(T) -> U) -> Page<U> {
        Page {
            items: self.items.into_iter().map(&mut transform).collect(),
            next_cursor: self.next_cursor,
            total: self.total,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_00_xi_page_keeps_cursor_total_and_projects_items() {
        let page = Page::new(vec![1, 2, 3], Some("cursor-4".to_owned()), Some(10));

        assert_eq!(page.len(), 3);
        assert!(!page.is_empty());
        assert_eq!(page.next_cursor(), Some("cursor-4"));
        assert_eq!(page.total(), Some(10));

        let labels = page.map(|value| format!("item-{value}"));
        assert_eq!(labels.items(), ["item-1", "item-2", "item-3"]);
    }
}
