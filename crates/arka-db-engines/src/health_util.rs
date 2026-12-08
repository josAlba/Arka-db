// SPDX-License-Identifier: GPL-3.0-or-later

//! Utilidades compartidas por los adaptadores de salud.
//!
//! Cada métrica se mide por separado: un timeout o un permiso insuficiente produce un
//! [`MetricGap`] y el resto del snapshot sigue. Ningún adaptador inventa ceros.

use std::future::Future;
use std::time::{Duration, Instant};

use arka_db_core::health::{MetricGap, MetricGapReason};
use arka_db_core::shared::{AppResult, Ctx, DomainError};

/// Tiempo máximo por métrica de salud. Cinco segundos es suficiente para catálogos del sistema
/// y evita bloquear el inspector si una vista está lenta.
pub(crate) const HEALTH_TIMEOUT: Duration = Duration::from_secs(5);

/// Devuelve error estable si el usuario canceló la lectura.
pub(crate) fn ensure_active(ctx: &Ctx) -> AppResult<()> {
    if ctx.is_cancelled() {
        return Err(DomainError::new(
            "health.cancelled",
            "La lectura de salud se canceló",
        ));
    }
    Ok(())
}

/// Ejecuta una métrica con timeout y la degrada a hueco si falla.
pub(crate) async fn metric<T, F>(name: &str, gaps: &mut Vec<MetricGap>, future: F) -> Option<T>
where
    F: Future<Output = AppResult<T>>,
{
    match tokio::time::timeout(HEALTH_TIMEOUT, future).await {
        Ok(Ok(value)) => Some(value),
        Ok(Err(error)) => {
            gaps.push(MetricGap::new(
                name,
                classify_gap(&error),
                error.message().to_owned(),
            ));
            None
        }
        Err(_) => {
            gaps.push(MetricGap::new(
                name,
                MetricGapReason::Timeout,
                "La métrica tardó más de cinco segundos",
            ));
            None
        }
    }
}

/// Abre la conexión con timeout y convierte el vencimiento en un código estable.
pub(crate) async fn connect_timeout<T, F>(future: F) -> AppResult<T>
where
    F: Future<Output = AppResult<T>>,
{
    match tokio::time::timeout(HEALTH_TIMEOUT, future).await {
        Ok(result) => result,
        Err(_) => Err(DomainError::new(
            "health.timeout",
            "La conexión de salud tardó más de cinco segundos",
        )),
    }
}

/// Ejecuta una consulta de salud con timeout y un código estable al vencer.
pub(crate) async fn query_timeout<T, F>(future: F) -> AppResult<T>
where
    F: Future<Output = AppResult<T>>,
{
    match tokio::time::timeout(HEALTH_TIMEOUT, future).await {
        Ok(result) => result,
        Err(_) => Err(DomainError::new(
            "health.timeout",
            "La consulta de salud tardó más de cinco segundos",
        )),
    }
}

/// Clasifica un error como permiso, no soportado o timeout.
pub(crate) fn classify_gap(error: &DomainError) -> MetricGapReason {
    let mut text = error.message().to_ascii_lowercase();
    if let Some(cause) = error.details().get("cause") {
        text.push(' ');
        text.push_str(&cause.to_ascii_lowercase());
    }
    if text.contains("timeout") || text.contains("timed out") {
        return MetricGapReason::Timeout;
    }
    if [
        "permission",
        "denied",
        "not authorized",
        "superuser",
        "noperm",
        "access denied",
        "42501",
        "1044",
        "1142",
        "1227",
    ]
    .iter()
    .any(|marker| text.contains(marker))
    {
        return MetricGapReason::Permission;
    }
    MetricGapReason::Unsupported
}

/// Milisegundos transcurridos, saturados a `u32`.
pub(crate) fn elapsed_ms(started: Instant) -> u32 {
    u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX)
}

/// Convierte un entero de motor a `u64` sin pánico.
pub(crate) fn as_u64(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}
