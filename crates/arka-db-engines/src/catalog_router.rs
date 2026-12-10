// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;

use arka_db_core::catalog::application::CatalogReader;
use arka_db_core::catalog::domain::CatalogSnapshot;
use arka_db_core::connections::domain::{ConnectionProfile, EngineKind};
use arka_db_core::connections::{ConnectionSecrets, ServerTarget, TlsMode};
use arka_db_core::shared::{AppResult, Clock, Ctx, DomainError};

use crate::tunnel::{Tunnel, TunnelSettings};
use crate::{
    InfluxDbCatalogReader, MysqlCatalogReader, PostgresCatalogReader, RedisCatalogReader,
    SqliteCatalogReader,
};

/// Peticiones de catálogo simultáneas como máximo en el mapa de inicio (issue #32).
pub const SNAPSHOT_CONCURRENCY: usize = 8;

/// Timeout por servidor al construir el mapa de inicio (issue #32).
pub const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(8);

const TIMEOUT_CODE: &str = "map.timeout";

/// Error estable si la introspección se canceló; los adaptadores lo comprueban entre tablas
/// (F-02, #64).
pub(crate) fn ensure_catalog_active(ctx: &Ctx) -> AppResult<()> {
    if ctx.is_cancelled() {
        return Err(DomainError::new(
            "catalog.cancelled",
            "La lectura del catálogo se canceló",
        ));
    }
    Ok(())
}

/// Selecciona el adaptador de catálogo según el motor y abre el túnel SSH si hace falta.
pub struct CatalogReaderRouter {
    sqlite: SqliteCatalogReader,
    mysql: MysqlCatalogReader,
    postgres: PostgresCatalogReader,
    influxdb: InfluxDbCatalogReader,
    redis: RedisCatalogReader,
    tunnels: TunnelSettings,
}

impl CatalogReaderRouter {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            sqlite: SqliteCatalogReader::new(Arc::clone(&clock)),
            mysql: MysqlCatalogReader::new(Arc::clone(&clock)),
            postgres: PostgresCatalogReader::new(Arc::clone(&clock)),
            influxdb: InfluxDbCatalogReader::new(Arc::clone(&clock)),
            redis: RedisCatalogReader::new(clock),
            tunnels: TunnelSettings::default(),
        }
    }

    pub fn with_tunnel_settings(mut self, tunnels: TunnelSettings) -> Self {
        self.tunnels = tunnels;
        self
    }

    async fn direct(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        ctx: &Ctx,
    ) -> AppResult<CatalogSnapshot> {
        match profile.engine() {
            EngineKind::Sqlite => self.sqlite.snapshot(profile, secrets, ctx).await,
            EngineKind::MySql | EngineKind::MariaDb => {
                self.mysql.snapshot(profile, secrets, ctx).await
            }
            EngineKind::Postgres => self.postgres.snapshot(profile, secrets, ctx).await,
            EngineKind::InfluxDb => self.influxdb.snapshot(profile, secrets, ctx).await,
            EngineKind::Redis => self.redis.snapshot(profile, secrets, ctx).await,
            engine => Err(DomainError::new(
                "engine.not-implemented",
                "Este motor todavía no tiene adaptador de catálogo",
            )
            .with_detail("engine", engine.display_name())),
        }
    }
}

#[async_trait::async_trait]
impl CatalogReader for CatalogReaderRouter {
    async fn snapshot(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        ctx: &Ctx,
    ) -> AppResult<CatalogSnapshot> {
        let (Some(ssh), Some(target)) = (profile.ssh(), profile.location().server_target()) else {
            return self.direct(profile, secrets, ctx).await;
        };
        if profile.tls() == TlsMode::VerifyFull {
            return Err(DomainError::new(
                "ssh.tls-verify-unsupported",
                "«Verificar certificado» no funciona aún con túnel SSH: usa «Obligatorio»",
            ));
        }
        let tunnel =
            Tunnel::open(ssh, target.host(), target.port(), secrets, &self.tunnels).await?;
        let local = ServerTarget::new(
            "127.0.0.1",
            tunnel.local_port,
            target.database().map(str::to_owned),
            target.username().map(str::to_owned),
        )?;
        self.direct(&profile.clone().redirected(local), secrets, ctx)
            .await
    }

    /// Ejecuta cada snapshot con su propio túnel SSH, concurrencia acotada y timeout individual.
    async fn snapshots(
        &self,
        requests: &[(ConnectionProfile, ConnectionSecrets)],
    ) -> Vec<AppResult<CatalogSnapshot>> {
        snapshots_with_limits(self, requests, SNAPSHOT_CONCURRENCY, SNAPSHOT_TIMEOUT).await
    }
}

/// Introspecciona `requests` con concurrencia acotada y timeout por servidor.
///
/// Adjunta el índice antes de lanzar las tareas para reconstruir el orden de las peticiones al
/// margen del orden de finalización. Es una función libre para poder probar concurrencia, timeout
/// y orden con un [`CatalogReader`] falso, sin servidores ni túneles.
pub(crate) async fn snapshots_with_limits(
    reader: &dyn CatalogReader,
    requests: &[(ConnectionProfile, ConnectionSecrets)],
    concurrency: usize,
    timeout: Duration,
) -> Vec<AppResult<CatalogSnapshot>> {
    let mut ordered: Vec<Option<AppResult<CatalogSnapshot>>> =
        (0..requests.len()).map(|_| None).collect();

    // Clonar perfil y secretos evita que las tareas presten la slice de entrada (y así el
    // préstamo no aparece en la firma del closure). Los valores son pequeños y no salen del
    // proceso.
    let tasks: Vec<_> = requests
        .iter()
        .enumerate()
        .map(|(index, (profile, secrets))| {
            let profile = profile.clone();
            let secrets = secrets.clone();
            async move {
                let result = match tokio::time::timeout(
                    timeout,
                    reader.snapshot(&profile, &secrets, &Ctx::new()),
                )
                .await
                {
                    Ok(result) => result,
                    Err(_) => Err(timeout_error(&profile)),
                };
                (index, result)
            }
        })
        .collect();

    let stream = futures_util::stream::iter(tasks).buffer_unordered(concurrency.max(1));

    futures_util::pin_mut!(stream);
    while let Some((index, result)) = stream.next().await {
        if let Some(slot) = ordered.get_mut(index) {
            *slot = Some(result);
        }
    }

    ordered
        .into_iter()
        .map(|slot| match slot {
            Some(result) => result,
            None => Err(DomainError::new(
                TIMEOUT_CODE,
                "El servidor no respondió a tiempo",
            )),
        })
        .collect()
}

fn timeout_error(profile: &ConnectionProfile) -> DomainError {
    DomainError::new(TIMEOUT_CODE, "El servidor no respondió a tiempo")
        .with_detail("connection", profile.id().as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    use arka_db_core::catalog::domain::{CatalogState, Database, Schema};
    use arka_db_core::connections::domain::{
        ConnectionId, ConnectionName, Environment, SqlitePath,
    };
    use arka_db_core::shared::Timestamp;

    /// Registra concurrencia máxima, llamadas y permite retrasar cada snapshot.
    struct DelayedReader {
        delay: Duration,
        slow_ids: Vec<String>,
        active: AtomicUsize,
        max_active: AtomicUsize,
        calls: Mutex<Vec<String>>,
    }

    impl DelayedReader {
        fn new(delay: Duration, slow_ids: &[&str]) -> Self {
            Self {
                delay,
                slow_ids: slow_ids.iter().map(|id| (*id).to_owned()).collect(),
                active: AtomicUsize::new(0),
                max_active: AtomicUsize::new(0),
                calls: Mutex::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().expect("lock").clone()
        }
    }

    #[async_trait::async_trait]
    impl CatalogReader for DelayedReader {
        async fn snapshot(
            &self,
            profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            _ctx: &Ctx,
        ) -> AppResult<CatalogSnapshot> {
            let active = self.active.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_active.fetch_max(active, Ordering::SeqCst);
            self.calls
                .lock()
                .expect("lock")
                .push(profile.id().as_str().to_owned());

            let delay = if self.slow_ids.iter().any(|id| id == profile.id().as_str()) {
                self.delay * 10
            } else {
                self.delay
            };
            tokio::time::sleep(delay).await;

            self.active.fetch_sub(1, Ordering::SeqCst);

            let database = Database::new(
                profile.name().as_str(),
                vec![Schema::new("main", Vec::new())?],
            )?;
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

    fn request(name: &str) -> (ConnectionProfile, ConnectionSecrets) {
        let profile = ConnectionProfile::sqlite(
            ConnectionId::new(format!("conn-{name}")).expect("id"),
            ConnectionName::new(name).expect("nombre"),
            SqlitePath::new("/tmp/shop.db").expect("ruta"),
            Environment::Dev,
        )
        .expect("perfil");
        (profile, ConnectionSecrets::default())
    }

    #[tokio::test]
    async fn f_03_7_batched_snapshots_keep_request_order() {
        let requests: Vec<_> = (0..8).map(|index| request(&format!("s{index}"))).collect();

        // Un lector con retrasos distintos por petición: se completan desordenadas.
        struct PerRequestDelay;
        #[async_trait::async_trait]
        impl CatalogReader for PerRequestDelay {
            async fn snapshot(
                &self,
                profile: &ConnectionProfile,
                _secrets: &ConnectionSecrets,
                _ctx: &Ctx,
            ) -> AppResult<CatalogSnapshot> {
                let index: usize = profile
                    .id()
                    .as_str()
                    .trim_start_matches("conn-s")
                    .parse()
                    .expect("índice");
                let delays = [30_u64, 1, 20, 2, 15, 3, 10, 4];
                tokio::time::sleep(Duration::from_millis(delays[index])).await;
                let database = Database::new(
                    profile.name().as_str(),
                    vec![Schema::new("main", Vec::new())?],
                )?;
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

        let results =
            snapshots_with_limits(&PerRequestDelay, &requests, 2, Duration::from_secs(5)).await;

        assert_eq!(results.len(), requests.len());
        for (result, (profile, _)) in results.iter().zip(requests.iter()) {
            let snapshot = result.as_ref().expect("snapshot");
            assert_eq!(snapshot.connection(), profile.id());
            assert_eq!(snapshot.databases()[0].name(), profile.name().as_str());
        }
    }

    #[tokio::test]
    async fn f_03_7_batched_snapshots_return_timeouts_per_server() {
        let reader = DelayedReader::new(Duration::from_millis(10), &["conn-lento"]);
        let requests = vec![request("rápido"), request("lento"), request("otro")];

        let results = snapshots_with_limits(&reader, &requests, 2, Duration::from_millis(50)).await;

        assert!(results[0].is_ok());
        let timeout = results[1].as_ref().expect_err("el servidor lento expira");
        assert_eq!(timeout.code(), TIMEOUT_CODE);
        assert_eq!(
            timeout.details().get("connection").map(String::as_str),
            Some("conn-lento")
        );
        assert!(results[2].is_ok());
    }

    #[tokio::test]
    async fn f_03_7_batched_snapshots_never_exceed_the_concurrency_limit() {
        let reader = DelayedReader::new(Duration::from_millis(10), &[]);
        let requests: Vec<_> = (0..6).map(|index| request(&format!("s{index}"))).collect();

        let results = snapshots_with_limits(&reader, &requests, 2, Duration::from_secs(5)).await;

        assert!(results.iter().all(Result::is_ok));
        assert_eq!(reader.calls().len(), 6);
        let max = reader.max_active.load(Ordering::SeqCst);
        assert!(max <= 2, "se superó el límite de concurrencia: {max}");
        assert_eq!(max, 2, "las peticiones deberían solaparse de dos en dos");
    }
}
