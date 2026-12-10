// SPDX-License-Identifier: GPL-3.0-or-later

//! Guardia de apertura de conexión: plazo máximo y cancelación desde el primer momento (#63).
//!
//! Un host que descarta paquetes deja `connect` esperando el timeout TCP del sistema (minutos).
//! [`bounded_connect`] corta la espera con un plazo fijo y vigila el [`Ctx`] mientras tanto,
//! así que cancelar desde la UI no espera a que el socket se rinda.

use std::future::Future;
use std::time::Duration;

use arka_db_core::shared::{AppResult, Ctx, DomainError};

/// Plazo por defecto para abrir una conexión de red: por debajo de los 10 s del criterio.
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);

/// Cada cuánto se comprueba la cancelación mientras se abre la conexión.
const CANCEL_POLL: Duration = Duration::from_millis(50);

/// Ejecuta `future` con un plazo y abortándolo si `ctx` se cancela.
///
/// Los errores son estables: `<engine>.connect-timeout` y `<engine>.cancelled`.
pub(crate) async fn bounded_connect<T, F>(
    engine: &str,
    future: F,
    ctx: &Ctx,
    limit: Duration,
) -> AppResult<T>
where
    F: Future<Output = AppResult<T>>,
{
    if ctx.is_cancelled() {
        return Err(cancelled(engine));
    }
    let watch = async {
        loop {
            tokio::time::sleep(CANCEL_POLL).await;
            if ctx.is_cancelled() {
                return;
            }
        }
    };
    tokio::select! {
        outcome = tokio::time::timeout(limit, future) => match outcome {
            Ok(result) => result,
            Err(_) => Err(DomainError::new(
                format!("{engine}.connect-timeout"),
                "El servidor no respondió a tiempo al abrir la conexión",
            )
            .with_detail("timeoutMs", limit.as_millis().to_string())),
        },
        () = watch => Err(cancelled(engine)),
    }
}

fn cancelled(engine: &str) -> DomainError {
    DomainError::new(
        format!("{engine}.cancelled"),
        "La conexión se canceló antes de completarse",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::time::Instant;

    use arka_db_core::shared::CancelToken;

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime")
    }

    #[test]
    fn f_06_issue_63_a_silent_host_fails_with_a_stable_timeout() {
        let started = Instant::now();
        let error = runtime()
            .block_on(bounded_connect::<(), _>(
                "mysql",
                std::future::pending(),
                &Ctx::new(),
                Duration::from_millis(80),
            ))
            .expect_err("plazo vencido");

        assert_eq!(error.code(), "mysql.connect-timeout");
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn f_06_issue_63_connecting_is_cancellable_from_the_first_moment() {
        let cancel = CancelToken::new();
        let ctx = Ctx::with_cancel(cancel.clone());
        cancel.cancel();

        let error = runtime()
            .block_on(bounded_connect::<(), _>(
                "mysql",
                std::future::pending(),
                &ctx,
                Duration::from_secs(60),
            ))
            .expect_err("cancelado");
        assert_eq!(error.code(), "mysql.cancelled");
    }

    #[test]
    fn f_06_issue_63_cancelling_while_waiting_aborts_the_connection() {
        let cancel = CancelToken::new();
        let ctx = Ctx::with_cancel(cancel.clone());
        let started = Instant::now();

        let error = runtime()
            .block_on(async {
                let trigger = async {
                    tokio::time::sleep(Duration::from_millis(60)).await;
                    cancel.cancel();
                    std::future::pending::<()>().await;
                };
                tokio::select! {
                    result = bounded_connect::<(), _>(
                        "mysql",
                        std::future::pending(),
                        &ctx,
                        Duration::from_secs(60),
                    ) => result,
                    () = trigger => Ok(()),
                }
            })
            .expect_err("cancelado a mitad");
        assert_eq!(error.code(), "mysql.cancelled");
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn f_06_issue_63_a_ready_connection_passes_through() {
        let value = runtime()
            .block_on(bounded_connect(
                "mysql",
                async { Ok(7) },
                &Ctx::new(),
                Duration::from_secs(1),
            ))
            .expect("conectado");
        assert_eq!(value, 7);
    }
}
