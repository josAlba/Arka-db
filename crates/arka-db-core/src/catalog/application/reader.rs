// SPDX-License-Identifier: GPL-3.0-or-later

use crate::catalog::domain::CatalogSnapshot;
use crate::connections::domain::{ConnectionProfile, ConnectionSecrets};
use crate::shared::{AppResult, Ctx};

/// Puerto de introspección. Cada motor implementa el suyo en `arka-db-engines`.
#[async_trait::async_trait]
pub trait CatalogReader: Send + Sync {
    /// Introspecciona un servidor. Los adaptadores comprueban `ctx` entre tablas para que el
    /// snapshot se pueda cancelar (F-02, #64).
    async fn snapshot(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        ctx: &Ctx,
    ) -> AppResult<CatalogSnapshot>;

    /// Introspecciona varios servidores y devuelve los resultados **en el mismo orden** que las
    /// peticiones.
    ///
    /// La implementación por defecto es secuencial para que los dobles de test sigan siendo
    /// triviales. Los adaptadores reales la sobrescriben con concurrencia acotada y timeout por
    /// servidor (issue #32): el mapa de inicio no puede bloquearse con muchos servidores caídos.
    async fn snapshots(
        &self,
        requests: &[(ConnectionProfile, ConnectionSecrets)],
    ) -> Vec<AppResult<CatalogSnapshot>> {
        let mut results = Vec::with_capacity(requests.len());
        for (profile, secrets) in requests {
            results.push(self.snapshot(profile, secrets, &Ctx::new()).await);
        }
        results
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::catalog::domain::{CatalogState, Database, Schema};
    use crate::connections::domain::{
        ConnectionId, ConnectionName, EngineKind, Environment, SqlitePath,
    };
    use crate::shared::Timestamp;

    struct OrderedReader;

    #[async_trait::async_trait]
    impl CatalogReader for OrderedReader {
        async fn snapshot(
            &self,
            profile: &ConnectionProfile,
            _secrets: &ConnectionSecrets,
            _ctx: &Ctx,
        ) -> AppResult<CatalogSnapshot> {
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

    #[test]
    fn f_03_7_default_snapshots_preserve_the_request_order() {
        let reader = OrderedReader;
        let requests = vec![request("uno"), request("dos"), request("tres")];

        let results = pollster::block_on(reader.snapshots(&requests));

        assert_eq!(results.len(), requests.len());
        for (result, (profile, _)) in results.iter().zip(requests.iter()) {
            let snapshot = result.as_ref().expect("snapshot");
            assert_eq!(snapshot.connection(), profile.id());
            assert_eq!(snapshot.databases()[0].name(), profile.name().as_str());
        }
    }
}
