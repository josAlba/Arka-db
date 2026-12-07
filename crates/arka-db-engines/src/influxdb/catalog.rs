// SPDX-License-Identifier: GPL-3.0-or-later

//! InfluxDB 2 catalog adapter using its documented HTTP API.
//! Tokens are deliberately not accepted here; they must be resolved by the SecretStore at the
//! composition root and supplied by a future authenticated session adapter.

use std::sync::Arc;

use arka_db_core::catalog::application::CatalogReader;
use arka_db_core::catalog::{CatalogSnapshot, CatalogState, Database, Schema};
use arka_db_core::connections::ConnectionProfile;
use arka_db_core::shared::{AppResult, Clock, DomainError};

pub struct InfluxDbCatalogReader {
    clock: Arc<dyn Clock>,
    http: reqwest::Client,
}

impl InfluxDbCatalogReader {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            http: reqwest::Client::new(),
        }
    }
}

#[async_trait::async_trait]
impl CatalogReader for InfluxDbCatalogReader {
    async fn snapshot(&self, profile: &ConnectionProfile) -> AppResult<CatalogSnapshot> {
        let target = profile.location().server_target().ok_or_else(|| {
            DomainError::new(
                "influxdb.invalid-location",
                "La conexión InfluxDB no tiene destino",
            )
        })?;
        let base = format!("http://{}:{}", target.host(), target.port());
        let health = self
            .http
            .get(format!("{base}/health"))
            .send()
            .await
            .map_err(influx_error)?;
        if !health.status().is_success() {
            return Err(DomainError::new(
                "influxdb.connection_failed",
                "InfluxDB no está disponible",
            )
            .with_detail("status", health.status().as_u16().to_string()));
        }
        let version = health
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|value| {
                value
                    .get("version")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| "unknown".to_owned());
        // Without a token the buckets endpoint is intentionally not called: a 401 would
        // conflate a healthy server with missing credentials and would risk credential plumbing.
        Ok(CatalogSnapshot::new(
            profile.id().clone(),
            profile.engine(),
            version,
            vec![Database::new(
                target.database().unwrap_or("influxdb"),
                vec![Schema::new("measurements", vec![])?],
            )?],
            self.clock.now(),
            CatalogState::Fresh,
        )?)
    }
}

fn influx_error(error: reqwest::Error) -> DomainError {
    DomainError::new(
        "influxdb.connection_failed",
        "No se pudo conectar con InfluxDB",
    )
    .with_detail("cause", error.to_string())
}
