// SPDX-License-Identifier: GPL-3.0-or-later

//! Caché de sesiones reutilizables por perfil de conexión (NFR-15).
//!
//! La clave nunca contiene secretos: identifica el perfil, el motor, el destino visible, el
//! usuario, TLS y la política de escritura. Un perfil con túnel SSH se cachea ya redirigido al
//! extremo local: el enrutador mantiene el túnel abierto mientras viva su sesión (ADR-0019).
//!
//! Solo guarda handles de conexión (cliente, pool o conexión local). La sección crítica es corta:
//! se clona el handle dentro del `Mutex` y se usa fuera de él.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard};

use arka_db_core::connections::{ConnectionProfile, EngineKind, TlsMode};
use arka_db_core::query::SessionScope;

/// Entradas máximas por caché. Es un límite pequeño y deliberado: sesiones de escritorio.
pub(crate) const MAX_SESSIONS: usize = 32;

/// Clave estable de sesión reutilizable, o `None` si el perfil no puede reutilizarla.
///
/// Un perfil con SSH sin redirigir no tiene destino alcanzable: su clave es la del extremo local.
pub(crate) fn session_key(profile: &ConnectionProfile, scope: SessionScope) -> Option<String> {
    if profile.ssh().is_some() {
        return None;
    }

    let username = profile
        .location()
        .server_target()
        .and_then(|target| target.username())
        .unwrap_or_default();
    let read_only = if profile.read_only().is_locked() {
        "locked"
    } else {
        "writable"
    };

    let mut key = String::new();
    push_field(&mut key, profile.id().as_str());
    push_field(&mut key, engine_name(profile.engine()));
    push_field(&mut key, &profile.location().display_target());
    push_field(&mut key, username);
    push_field(&mut key, tls_name(profile.tls()));
    push_field(&mut key, read_only);
    push_field(
        &mut key,
        match scope {
            SessionScope::Editor => "editor",
            SessionScope::Migration => "migration",
        },
    );
    Some(key)
}

/// Clave del túnel SSH de un perfil; empieza por la conexión para invalidarlo con ella.
pub(crate) fn tunnel_key(profile: &ConnectionProfile) -> Option<String> {
    let ssh = profile.ssh()?;
    let target = profile.location().server_target()?;
    let mut key = String::new();
    push_field(&mut key, profile.id().as_str());
    push_field(
        &mut key,
        &format!("{}@{}:{}", ssh.user(), ssh.host(), ssh.port()),
    );
    push_field(&mut key, &format!("{}:{}", target.host(), target.port()));
    Some(key)
}

/// Detalle de la fase `Connect`: reutilizada sin coste o sesión nueva con su versión/motor.
pub(crate) fn connect_detail(engine: EngineKind, reused: bool) -> String {
    if reused {
        "sesión reutilizada".to_owned()
    } else {
        format!("nueva sesión · {}", engine.display_name())
    }
}

fn push_field(key: &mut String, value: &str) {
    key.push_str(value);
    key.push('\u{1f}');
}

fn engine_name(engine: EngineKind) -> &'static str {
    engine.display_name()
}

fn tls_name(tls: TlsMode) -> &'static str {
    match tls {
        TlsMode::Disable => "disable",
        TlsMode::Prefer => "prefer",
        TlsMode::Require => "require",
        TlsMode::VerifyFull => "verify-full",
    }
}

struct CacheState<V> {
    entries: HashMap<String, V>,
    order: VecDeque<String>,
}

/// Caché acotada (sale la sesión usada hace más tiempo) y segura entre hilos.
pub(crate) struct SessionCache<V> {
    inner: Mutex<CacheState<V>>,
}

impl<V> SessionCache<V> {
    pub(crate) fn new() -> Self {
        Self {
            inner: Mutex::new(CacheState {
                entries: HashMap::new(),
                order: VecDeque::new(),
            }),
        }
    }

    /// Clona el handle dentro del lock; el llamador lo usa fuera de la sección crítica.
    pub(crate) fn get(&self, key: &str) -> Option<V>
    where
        V: Clone,
    {
        let mut state = self.lock();
        let value = state.entries.get(key).cloned()?;
        // Una sesión en uso puede tener una transacción abierta: que salga antes la olvidada.
        state.order.retain(|other| other != key);
        state.order.push_back(key.to_owned());
        Some(value)
    }

    /// Inserta o reemplaza el handle y, si hace falta, evicta la entrada más antigua.
    pub(crate) fn insert(&self, key: String, value: V) {
        let mut state = self.lock();
        if let Some(existing) = state.entries.get_mut(&key) {
            *existing = value;
            return;
        }

        while state.entries.len() >= MAX_SESSIONS {
            let Some(oldest) = state.order.pop_front() else {
                break;
            };
            state.entries.remove(&oldest);
        }

        state.order.push_back(key.clone());
        state.entries.insert(key, value);
    }

    /// Invalida una entrada (p. ej. porque la conexión ya no responde).
    pub(crate) fn remove(&self, key: &str) {
        let mut state = self.lock();
        state.entries.remove(key);
        state.order.retain(|candidate| candidate != key);
    }

    /// Descarta todas las sesiones de una conexión, sea cual sea el resto de la clave (#69).
    pub(crate) fn remove_connection(&self, connection: &str) {
        drop(self.take_connection(connection));
    }

    /// Como [`Self::remove_connection`], pero devuelve los handles descartados.
    pub(crate) fn take_connection(&self, connection: &str) -> Vec<V> {
        let mut prefix = String::new();
        push_field(&mut prefix, connection);
        let mut state = self.lock();
        state.order.retain(|key| !key.starts_with(&prefix));
        let keys: Vec<String> = state
            .entries
            .keys()
            .filter(|key| key.starts_with(&prefix))
            .cloned()
            .collect();
        keys.iter()
            .filter_map(|key| state.entries.remove(key))
            .collect()
    }

    fn lock(&self) -> MutexGuard<'_, CacheState<V>> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl<V> Default for SessionCache<V> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_core::connections::{
        ConnectionId, ConnectionName, Environment, ReadOnlyPolicy, ServerTarget, SshAuth, SshTunnel,
    };

    fn postgres_profile(user: &str) -> ConnectionProfile {
        let target = ServerTarget::new(
            "db.internal",
            5432,
            Some("shop".to_owned()),
            Some(user.to_owned()),
        )
        .expect("destino");
        ConnectionProfile::postgres(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            target,
            Environment::Dev,
        )
        .expect("perfil")
    }

    #[test]
    fn nfr_15_key_separates_connection_engine_location_user_tls_and_read_only() {
        let base = postgres_profile("arka");
        let key = session_key(&base, SessionScope::Editor).expect("clave");
        assert!(key.contains("conn-1"));
        assert!(key.contains("PostgreSQL"));
        assert!(key.contains("db.internal:5432/shop"));
        assert!(key.contains("arka"));
        assert!(key.contains("disable"));
        assert!(key.contains("writable"));

        assert_ne!(
            key,
            session_key(&postgres_profile("otra"), SessionScope::Editor).expect("clave")
        );
        assert_ne!(
            key,
            session_key(
                &base.clone().with_tls(TlsMode::Require),
                SessionScope::Editor
            )
            .expect("clave")
        );
        assert_ne!(
            key,
            session_key(
                &base.clone().with_read_only(ReadOnlyPolicy::Locked),
                SessionScope::Editor
            )
            .expect("clave")
        );
    }

    #[test]
    fn nfr_15_profiles_with_ssh_are_never_cached() {
        let tunnel = SshTunnel::new("bastion.internal", 22, "arka", SshAuth::Agent).expect("ssh");
        let profile = postgres_profile("arka").with_ssh(Some(tunnel));

        assert_eq!(session_key(&profile, SessionScope::Editor), None);
    }

    #[test]
    fn nfr_15_cache_evicts_the_least_recently_used_entry_after_thirty_two() {
        let cache: SessionCache<String> = SessionCache::new();
        for index in 0..MAX_SESSIONS {
            cache.insert(format!("key-{index}"), format!("value-{index}"));
        }
        assert_eq!(cache.get("key-0").as_deref(), Some("value-0"));

        cache.insert("key-32".to_owned(), "value-32".to_owned());

        assert_eq!(
            cache.get("key-0").as_deref(),
            Some("value-0"),
            "se usó hace poco"
        );
        assert_eq!(
            cache.get("key-1"),
            None,
            "la que lleva más tiempo sin uso se descarta"
        );
        assert_eq!(cache.get("key-32").as_deref(), Some("value-32"));
        assert_eq!(cache.lock().entries.len(), MAX_SESSIONS);
    }

    #[test]
    fn f_18_2_issue_69_removing_a_connection_drops_all_its_sessions_only() {
        let cache: SessionCache<String> = SessionCache::new();
        let writable = session_key(&postgres_profile("ana"), SessionScope::Editor).expect("clave");
        let other_user =
            session_key(&postgres_profile("luis"), SessionScope::Editor).expect("clave");
        let other = format!("conn-10\u{1f}{}", "resto");
        cache.insert(writable.clone(), "a".to_owned());
        cache.insert(other_user.clone(), "b".to_owned());
        cache.insert(other.clone(), "c".to_owned());

        cache.remove_connection("conn-1");

        assert_eq!(cache.get(&writable), None);
        assert_eq!(cache.get(&other_user), None);
        assert_eq!(
            cache.get(&other).as_deref(),
            Some("c"),
            "conn-10 no es conn-1"
        );
        assert_eq!(cache.lock().order.len(), 1);
    }

    #[test]
    fn nfr_15_removing_an_entry_allows_a_fresh_one() {
        let cache: SessionCache<String> = SessionCache::new();
        cache.insert("key-0".to_owned(), "value".to_owned());
        cache.remove("key-0");

        assert_eq!(cache.get("key-0"), None);
        assert!(cache.lock().order.is_empty());
    }

    /// ADR-0019 · Una migración no comparte transacción con el editor.
    #[test]
    fn f_09_3_migrations_use_their_own_session() {
        let profile = postgres_profile("arka");
        assert_ne!(
            session_key(&profile, SessionScope::Editor),
            session_key(&profile, SessionScope::Migration)
        );
    }
}
