// SPDX-License-Identifier: GPL-3.0-or-later

//! InfluxDB 2 catalog adapter using its documented HTTP API.
//! La contraseña del perfil es el token de API; con él los buckets aparecen como bases.

use std::sync::Arc;

use arka_db_core::catalog::application::CatalogReader;
use arka_db_core::catalog::{CatalogSnapshot, CatalogState, Database, Schema};
use arka_db_core::connections::ConnectionProfile;
use arka_db_core::connections::{ConnectionSecrets, TlsMode};
use arka_db_core::shared::{AppResult, Clock, Ctx, DomainError};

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
    async fn snapshot(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        _ctx: &Ctx,
    ) -> AppResult<CatalogSnapshot> {
        let target = profile.location().server_target().ok_or_else(|| {
            DomainError::new(
                "influxdb.invalid-location",
                "La conexión InfluxDB no tiene destino",
            )
        })?;
        let scheme = match profile.tls() {
            TlsMode::Disable | TlsMode::Prefer => "http",
            TlsMode::Require | TlsMode::VerifyFull => "https",
        };
        let base = format!("{scheme}://{}:{}", target.url_host(), target.port());
        let http = if profile.tls() == TlsMode::Require {
            reqwest::Client::builder()
                .danger_accept_invalid_certs(true)
                .build()
                .map_err(influx_error)?
        } else {
            self.http.clone()
        };
        let health = http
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
        // Sin token no se pide la lista: un 401 confundiría un servidor sano con uno caído.
        let names = match secrets.password.as_deref() {
            None => vec![target.database().unwrap_or("influxdb").to_owned()],
            Some(token) => buckets(&http, &base, token, target.database()).await?,
        };
        let databases = names
            .into_iter()
            .map(|name| Database::new(name, vec![Schema::new("measurements", vec![])?]))
            .collect::<AppResult<Vec<_>>>()?;
        CatalogSnapshot::new(
            profile.id().clone(),
            profile.engine(),
            version,
            databases,
            self.clock.now(),
            CatalogState::Fresh,
        )
    }
}

async fn buckets(
    http: &reqwest::Client,
    base: &str,
    token: &str,
    wanted: Option<&str>,
) -> AppResult<Vec<String>> {
    let response = http
        .get(format!("{base}/api/v2/buckets?limit=100"))
        .header("Authorization", format!("Token {token}"))
        .send()
        .await
        .map_err(influx_error)?;
    if response.status().as_u16() == 401 {
        return Err(DomainError::new(
            "influxdb.auth_failed",
            "Autenticación rechazada",
        ));
    }
    let body: serde_json::Value = response
        .error_for_status()
        .map_err(influx_error)?
        .json()
        .await
        .map_err(influx_error)?;
    Ok(body["buckets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|bucket| bucket["type"] != "system")
        .filter_map(|bucket| bucket["name"].as_str())
        .filter(|name| wanted.is_none_or(|wanted| wanted == *name))
        .map(str::to_owned)
        .collect())
}

fn influx_error(error: reqwest::Error) -> DomainError {
    DomainError::new(
        "influxdb.connection_failed",
        "No se pudo conectar con InfluxDB",
    )
    .with_detail("cause", error.to_string())
}
