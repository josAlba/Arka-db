// SPDX-License-Identifier: GPL-3.0-or-later

//! Caché TTL del catálogo usado por el mapa de inicio (issue #32).
//!
//! `map.server_map` se refresca con frecuencia (al volver al inicio, al cambiar de mapa, al
//! seleccionar un servidor). Reintrospeccionar todos los servidores cada vez es caro y, con 50
//! servidores caídos, puede tardar minutos aunque el adaptador ya los consulte en paralelo.
//!
//! Reglas deliberadas:
//! - **Solo se cachean snapshots correctos**; un error nunca se guarda, para que un servidor que
//!   acaba de recuperarse aparezca online en la siguiente consulta.
//! - La clave es `connection id + location`. Editar el destino o el fichero de una conexión cambia
//!   la clave; borrar una conexión deja de consultarla. Un cambio de usuario, TLS o túnel SSH no
//!   altera la clave y puede tardar como máximo el TTL en reflejarse.
//! - `snapshot()` (leer/refrescar catálogo) guarda el resultado correcto en la caché para que
//!   el mapa lo reutilice dentro del TTL; un refresco explícito sigue yendo al motor.
//! - El TTL es corto (15 s) y acota cualquier otro cambio que no se pueda invalidar de forma
//!   fiable. No se cachean errores.
//! - Las entradas caducadas se purgan al recorrer (`snapshots`) y al insertar (#52): una conexión
//!   borrada o con destino editado no retiene su catálogo en memoria.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use arka_db_core::catalog::application::CatalogReader;
use arka_db_core::catalog::domain::CatalogSnapshot;
use arka_db_core::connections::domain::{ConnectionProfile, ConnectionSecrets};
use arka_db_core::shared::{AppResult, Ctx, DomainError};

/// TTL por defecto del catálogo del mapa.
pub const DEFAULT_MAP_CACHE_TTL: Duration = Duration::from_secs(15);

struct CacheEntry {
    snapshot: CatalogSnapshot,
    stored_at: Instant,
}

/// Decorador de [`CatalogReader`] que cachea los `snapshots` del mapa y delega el resto.
pub struct MapCatalogCache {
    inner: Arc<dyn CatalogReader>,
    ttl: Duration,
    entries: Mutex<HashMap<String, CacheEntry>>,
}

impl MapCatalogCache {
    pub fn new(inner: Arc<dyn CatalogReader>) -> Self {
        Self::with_ttl(inner, DEFAULT_MAP_CACHE_TTL)
    }

    pub fn with_ttl(inner: Arc<dyn CatalogReader>, ttl: Duration) -> Self {
        Self {
            inner,
            ttl,
            entries: Mutex::new(HashMap::new()),
        }
    }

    /// Invalida una conexión concreta (p. ej. tras editar su destino).
    pub fn invalidate(&self, profile: &ConnectionProfile) {
        self.lock().remove(&cache_key(profile));
    }

    /// Vacía la caché completa.
    pub fn clear(&self) {
        self.lock().clear();
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, CacheEntry>> {
        self.entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[cfg(test)]
    fn cached_entries(&self) -> usize {
        self.lock().len()
    }

    fn is_fresh(&self, entry: &CacheEntry, now: Instant) -> bool {
        now.duration_since(entry.stored_at) < self.ttl
    }

    /// Quita las entradas caducadas (#52): conexiones borradas o con destino editado no deben
    /// retener su `CatalogSnapshot` hasta reiniciar.
    fn purge_expired(&self, entries: &mut HashMap<String, CacheEntry>, now: Instant) {
        entries.retain(|_, entry| self.is_fresh(entry, now));
    }

    /// Guarda un snapshot correcto y aprovecha para purgar lo caducado.
    fn store(&self, profile: &ConnectionProfile, snapshot: &CatalogSnapshot, stored_at: Instant) {
        let mut entries = self.lock();
        self.purge_expired(&mut entries, stored_at);
        entries.insert(
            cache_key(profile),
            CacheEntry {
                snapshot: snapshot.clone(),
                stored_at,
            },
        );
    }
}

#[async_trait::async_trait]
impl CatalogReader for MapCatalogCache {
    async fn snapshot(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        ctx: &Ctx,
    ) -> AppResult<CatalogSnapshot> {
        // Un catálogo recién leído también sirve al mapa: se guarda en la caché con su TTL en
        // lugar de descartarse, para que el mapa no vuelva a introspeccionar y agote el timeout.
        let result = self.inner.snapshot(profile, secrets, ctx).await;
        if let Ok(snapshot) = &result {
            self.store(profile, snapshot, Instant::now());
        }
        result
    }

    async fn snapshots(
        &self,
        requests: &[(ConnectionProfile, ConnectionSecrets)],
    ) -> Vec<AppResult<CatalogSnapshot>> {
        let now = Instant::now();
        let mut results: Vec<Option<AppResult<CatalogSnapshot>>> =
            (0..requests.len()).map(|_| None).collect();
        let mut misses: Vec<(usize, ConnectionProfile, ConnectionSecrets)> = Vec::new();

        {
            let mut entries = self.lock();
            self.purge_expired(&mut entries, now);
            for (index, (profile, secrets)) in requests.iter().enumerate() {
                let key = cache_key(profile);
                match entries.get(&key) {
                    Some(entry) if self.is_fresh(entry, now) => {
                        results[index] = Some(Ok(entry.snapshot.clone()));
                    }
                    _ => misses.push((index, profile.clone(), secrets.clone())),
                }
            }
        }

        if misses.is_empty() {
            return collect_results(results);
        }

        let requests: Vec<(ConnectionProfile, ConnectionSecrets)> = misses
            .iter()
            .map(|(_, profile, secrets)| (profile.clone(), secrets.clone()))
            .collect();
        let outcomes = self.inner.snapshots(&requests).await;
        let stored_at = Instant::now();

        for ((index, profile, _), outcome) in misses.into_iter().zip(outcomes) {
            if let Ok(snapshot) = &outcome {
                self.store(&profile, snapshot, stored_at);
            }
            results[index] = Some(outcome);
        }

        collect_results(results)
    }
}

fn collect_results(
    slots: Vec<Option<AppResult<CatalogSnapshot>>>,
) -> Vec<AppResult<CatalogSnapshot>> {
    slots
        .into_iter()
        .map(|slot| {
            slot.unwrap_or_else(|| {
                Err(DomainError::new(
                    "map.cache-incomplete",
                    "No se pudo construir el resultado del catálogo",
                ))
            })
        })
        .collect()
}

/// Clave estable y sin secretos: identifica la conexión y su destino visible.
fn cache_key(profile: &ConnectionProfile) -> String {
    format!(
        "{}\u{1f}{}",
        profile.id().as_str(),
        profile.location().display_target()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use arka_db_core::catalog::domain::{CatalogState, Database, Schema};
    use arka_db_core::connections::domain::{
        ConnectionId, ConnectionName, EngineKind, Environment, SqlitePath,
    };
    use arka_db_core::shared::Timestamp;

    struct CountingReader {
        calls: AtomicUsize,
        fail_next: AtomicBool,
    }

    impl CountingReader {
        fn new() -> Self {
            Self {
                calls: AtomicUsize::new(0),
                fail_next: AtomicBool::new(false),
            }
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait::async_trait]
    impl CatalogReader for CountingReader {
        async fn snapshot(
            &self,
            profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            _ctx: &Ctx,
        ) -> AppResult<CatalogSnapshot> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.fail_next.swap(false, Ordering::SeqCst) {
                return Err(DomainError::new("sqlite.open_failed", "No se pudo abrir"));
            }

            let database = Database::new("main", vec![Schema::new("main", Vec::new())?])?;
            CatalogSnapshot::new(
                profile.id().clone(),
                EngineKind::Sqlite,
                "3.45.0",
                vec![database],
                Timestamp::from_unix_millis(1),
                CatalogState::Fresh,
            )
        }
    }

    fn profile(name: &str, path: &str) -> ConnectionProfile {
        ConnectionProfile::sqlite(
            ConnectionId::new(format!("conn-{name}")).expect("id"),
            ConnectionName::new(name).expect("nombre"),
            SqlitePath::new(path).expect("ruta"),
            Environment::Dev,
        )
        .expect("perfil")
    }

    fn requests(profiles: &[ConnectionProfile]) -> Vec<(ConnectionProfile, ConnectionSecrets)> {
        profiles
            .iter()
            .map(|profile| (profile.clone(), ConnectionSecrets::default()))
            .collect()
    }

    #[test]
    fn f_03_7_map_cache_reuses_successful_snapshots_within_the_ttl() {
        let reader = Arc::new(CountingReader::new());
        let cache = MapCatalogCache::new(reader.clone());
        let request = requests(&[profile("Tienda", "/tmp/shop.db")]);

        let first = pollster::block_on(cache.snapshots(&request));
        let second = pollster::block_on(cache.snapshots(&request));

        assert!(first[0].is_ok());
        assert!(second[0].is_ok());
        assert_eq!(reader.calls(), 1, "el segundo mapa sale de la caché");
    }

    #[test]
    fn f_03_7_map_cache_never_stores_errors() {
        let reader = Arc::new(CountingReader::new());
        reader.fail_next.store(true, Ordering::SeqCst);
        let cache = MapCatalogCache::new(reader.clone());
        let request = requests(&[profile("Rota", "/tmp/shop.db")]);

        let first = pollster::block_on(cache.snapshots(&request));
        let second = pollster::block_on(cache.snapshots(&request));

        assert_eq!(
            first[0].as_ref().expect_err("primer intento falla").code(),
            "sqlite.open_failed"
        );
        assert!(second[0].is_ok(), "el error no se cachea");
        assert_eq!(reader.calls(), 2);
    }

    #[test]
    fn f_03_7_map_cache_reuses_a_catalog_read() {
        let reader = Arc::new(CountingReader::new());
        let cache = MapCatalogCache::new(reader.clone());
        let profile = profile("Tienda", "/tmp/shop.db");
        let request = requests(std::slice::from_ref(&profile));

        pollster::block_on(cache.snapshots(&request))
            .into_iter()
            .for_each(|result| {
                result.expect("snapshot");
            });
        pollster::block_on(cache.snapshot(&profile, &ConnectionSecrets::default(), &Ctx::new()))
            .expect("leer catálogo");
        pollster::block_on(cache.snapshots(&request))
            .into_iter()
            .for_each(|result| {
                result.expect("snapshot");
            });

        assert_eq!(
            reader.calls(),
            2,
            "el catálogo recién leído alimenta el mapa dentro del TTL"
        );
    }

    #[test]
    fn f_03_7_map_cache_separates_connections_and_locations() {
        let reader = Arc::new(CountingReader::new());
        let cache = MapCatalogCache::new(reader.clone());
        let one = profile("Tienda", "/tmp/shop.db");
        let other_location = profile("Tienda", "/tmp/otra.db");
        let other_connection = profile("Almacén", "/tmp/shop.db");

        pollster::block_on(cache.snapshots(&requests(&[
            one.clone(),
            other_location.clone(),
            other_connection.clone(),
        ])));
        pollster::block_on(cache.snapshots(&requests(&[one, other_location, other_connection])));

        assert_eq!(reader.calls(), 3, "tres claves distintas y luego caché");
    }

    #[test]
    fn f_03_7_map_cache_expires_after_the_ttl() {
        let reader = Arc::new(CountingReader::new());
        let cache = MapCatalogCache::with_ttl(reader.clone(), Duration::from_millis(5));
        let request = requests(&[profile("Tienda", "/tmp/shop.db")]);

        pollster::block_on(cache.snapshots(&request));
        std::thread::sleep(Duration::from_millis(20));
        pollster::block_on(cache.snapshots(&request));

        assert_eq!(reader.calls(), 2, "pasado el TTL se reintrospecta");
    }

    /// #52 · Una conexión borrada o con destino editado no deja su catálogo en memoria: al
    /// recorrer o insertar, las entradas caducadas se purgan.
    #[test]
    fn f_03_7_map_cache_purges_expired_entries_of_other_connections() {
        let reader = Arc::new(CountingReader::new());
        let cache = MapCatalogCache::with_ttl(reader.clone(), Duration::from_millis(5));
        let deleted = profile("Borrada", "/tmp/old.db");
        let alive = profile("Tienda", "/tmp/shop.db");

        pollster::block_on(cache.snapshots(&requests(&[deleted, alive.clone()])));
        assert_eq!(cache.cached_entries(), 2);
        std::thread::sleep(Duration::from_millis(20));

        pollster::block_on(cache.snapshots(&requests(std::slice::from_ref(&alive))));
        assert_eq!(cache.cached_entries(), 1, "la conexión borrada se purga");

        std::thread::sleep(Duration::from_millis(20));
        let moved = profile("Tienda", "/tmp/moved.db");
        pollster::block_on(cache.snapshot(&moved, &ConnectionSecrets::default(), &Ctx::new()))
            .expect("leer catálogo");
        assert_eq!(
            cache.cached_entries(),
            1,
            "el destino antiguo caducado se purga al insertar"
        );
    }
}
