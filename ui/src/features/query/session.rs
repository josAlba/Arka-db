// SPDX-License-Identifier: GPL-3.0-or-later

//! Sesiones de consulta por base (F-01/F-06, #55).
//!
//! Volver al mapa, pulsar Esc o abrir otra base desmonta el panel, pero el SQL, los resultados
//! y la ejecución en curso de cada base se conservan aquí. El almacén es puro y acotado: guarda
//! como mucho [`MAX_QUERY_SESSIONS`] bases y, al superarlo, devuelve la menos usada para que el
//! panel la libere (cancelando su consulta si sigue viva).

use std::collections::HashMap;
use std::hash::Hash;

/// Bases cuya sesión de consulta se recuerda a la vez; acota la memoria de resultados.
pub const MAX_QUERY_SESSIONS: usize = 8;

/// Almacén LRU de sesiones indexado por base.
#[derive(Debug, Clone)]
pub struct SessionStore<K, V> {
    capacity: usize,
    sessions: HashMap<K, V>,
    /// Orden de uso: el primero es el menos reciente.
    order: Vec<K>,
}

impl<K: Clone + Eq + Hash, V: Clone> SessionStore<K, V> {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            sessions: HashMap::new(),
            order: Vec::new(),
        }
    }

    /// Sesión de `key`, si existe; la marca como la más reciente.
    pub fn get(&mut self, key: &K) -> Option<V> {
        let session = self.sessions.get(key).cloned()?;
        self.touch(key);
        Some(session)
    }

    /// Guarda una sesión nueva y devuelve la expulsada si se supera la capacidad.
    pub fn insert(&mut self, key: K, session: V) -> Option<(K, V)> {
        if self.sessions.insert(key.clone(), session).is_some() {
            self.touch(&key);
            return None;
        }
        self.order.push(key);
        if self.sessions.len() <= self.capacity {
            return None;
        }
        let oldest = self.order.remove(0);
        self.sessions
            .remove(&oldest)
            .map(|session| (oldest, session))
    }

    /// Sesión de `key`: la existente o una nueva creada con `make`.
    ///
    /// Devuelve también la sesión expulsada si la nueva supera la capacidad.
    pub fn get_or_insert_with(&mut self, key: K, make: impl FnOnce() -> V) -> (V, Option<(K, V)>) {
        if let Some(session) = self.get(&key) {
            return (session, None);
        }
        let session = make();
        let evicted = self.insert(key, session.clone());
        (session, evicted)
    }

    fn touch(&mut self, key: &K) {
        if let Some(index) = self.order.iter().position(|item| item == key) {
            let key = self.order.remove(index);
            self.order.push(key);
        }
    }

    pub fn contains(&self, key: &K) -> bool {
        self.sessions.contains_key(key)
    }

    pub fn len(&self) -> usize {
        self.sessions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #55: volver a la misma base devuelve la misma sesión (SQL y resultados).
    #[test]
    fn f_06_returning_to_the_same_database_reuses_its_session() {
        let mut store = SessionStore::new(4);
        let mut created = 0;
        let (first, _) = store.get_or_insert_with("shop", || {
            created += 1;
            created
        });
        store.get_or_insert_with("billing", || 99);
        let (again, evicted) = store.get_or_insert_with("shop", || unreachable!());

        assert_eq!(first, again);
        assert_eq!(created, 1);
        assert_eq!(evicted, None);
        assert_eq!(store.len(), 2);
    }

    #[test]
    fn f_06_sessions_are_bounded_and_evict_the_least_recently_used() {
        let mut store = SessionStore::new(2);
        store.get_or_insert_with("a", || 1);
        store.get_or_insert_with("b", || 2);
        // Usar «a» la vuelve reciente: la expulsada es «b».
        store.get_or_insert_with("a", || unreachable!());
        let (_, evicted) = store.get_or_insert_with("c", || 3);

        assert_eq!(evicted, Some(("b", 2)));
        assert!(store.contains(&"a"));
        assert!(store.contains(&"c"));
        assert_eq!(store.len(), 2);
    }

    #[test]
    fn f_06_zero_capacity_still_keeps_the_open_database() {
        let mut store = SessionStore::new(0);
        let (session, evicted) = store.get_or_insert_with("a", || 1);
        assert_eq!(session, 1);
        assert_eq!(evicted, None);
        assert!(!store.is_empty());
    }
}
