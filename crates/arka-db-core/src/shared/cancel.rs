// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use super::error::{AppResult, DomainError};

/// Máximo de peticiones de streaming vivas a la vez; acota la memoria del registro (F-07).
pub const MAX_ACTIVE_REQUESTS: usize = 64;

/// Señal de cancelación cooperativa compartida entre la UI, el handler y el driver.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub fn reset(&self) {
        self.cancelled.store(false, Ordering::SeqCst);
    }

    fn same_as(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.cancelled, &other.cancelled)
    }
}

type Tokens = Arc<Mutex<HashMap<String, CancelToken>>>;

/// Registro de peticiones en curso que se pueden cancelar desde el IPC.
#[derive(Debug, Clone, Default)]
pub struct CancellationRegistry {
    tokens: Tokens,
}

/// Alta viva de una petición en el registro.
///
/// Al soltarla (la petición terminó, falló o el IPC la descartó al cerrar la ventana) el token
/// sale del registro: no quedan tokens huérfanos aunque el futuro no llegue a completarse.
#[derive(Debug)]
pub struct CancelRegistration {
    request_id: String,
    token: CancelToken,
    tokens: Tokens,
}

impl CancelRegistration {
    pub fn token(&self) -> CancelToken {
        self.token.clone()
    }

    pub fn request_id(&self) -> &str {
        &self.request_id
    }
}

impl Drop for CancelRegistration {
    fn drop(&mut self) {
        let Ok(mut tokens) = self.tokens.lock() else {
            return;
        };
        // Solo se retira el token propio: nunca el de otra petición con el mismo id.
        if tokens
            .get(&self.request_id)
            .is_some_and(|token| token.same_as(&self.token))
        {
            tokens.remove(&self.request_id);
        }
    }
}

impl CancellationRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registra una petición y devuelve su alta, que la retira del registro al soltarse.
    ///
    /// Rechaza ids vacíos, ids ya vivos (un `cancel` apuntaría al token equivocado) y altas por
    /// encima de [`MAX_ACTIVE_REQUESTS`].
    pub fn register(&self, request_id: impl Into<String>) -> AppResult<CancelRegistration> {
        let request_id = request_id.into();
        if request_id.trim().is_empty() {
            return Err(DomainError::new(
                "stream.invalid-request-id",
                "La petición necesita un identificador",
            ));
        }
        let mut tokens = self.tokens.lock().map_err(|_| {
            DomainError::new(
                "stream.registry-unavailable",
                "El registro de cancelación no está disponible",
            )
        })?;
        if tokens.contains_key(&request_id) {
            return Err(DomainError::new(
                "stream.duplicate-request",
                "Ya hay una petición en curso con ese identificador",
            )
            .with_detail("request_id", request_id));
        }
        if tokens.len() >= MAX_ACTIVE_REQUESTS {
            return Err(DomainError::new(
                "stream.too-many-requests",
                "Hay demasiadas consultas en curso; cancela alguna antes de lanzar otra",
            )
            .with_detail("limit", MAX_ACTIVE_REQUESTS.to_string()));
        }
        let token = CancelToken::new();
        tokens.insert(request_id.clone(), token.clone());
        Ok(CancelRegistration {
            request_id,
            token,
            tokens: Arc::clone(&self.tokens),
        })
    }

    /// Cancela una petición registrada. Devuelve `false` si ya terminó o no existe.
    pub fn cancel(&self, request_id: &str) -> bool {
        match self.tokens.lock() {
            Ok(tokens) => match tokens.get(request_id) {
                Some(token) => {
                    token.cancel();
                    true
                }
                None => false,
            },
            Err(_) => false,
        }
    }

    /// Id de registro de una petición dentro de un ámbito (p. ej. la ventana que la lanzó).
    ///
    /// Dos ventanas pueden generar el mismo id local sin chocar entre sí.
    pub fn scoped_id(scope: &str, request_id: &str) -> String {
        format!("{scope}/{request_id}")
    }

    /// Cancela todas las peticiones vivas de un ámbito (ventana cerrada). Devuelve cuántas.
    ///
    /// La cancelación es cooperativa: cada petición termina y su alta sale del registro.
    pub fn cancel_scope(&self, scope: &str) -> usize {
        let prefix = format!("{scope}/");
        let Ok(tokens) = self.tokens.lock() else {
            return 0;
        };
        let mut cancelled = 0;
        for token in tokens
            .iter()
            .filter(|(id, _)| id.starts_with(&prefix))
            .map(|(_, token)| token)
        {
            token.cancel();
            cancelled += 1;
        }
        cancelled
    }

    pub fn active_count(&self) -> usize {
        self.tokens.lock().map(|tokens| tokens.len()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_00_xi_cancel_token_is_cooperative_and_reusable() {
        let token = CancelToken::new();
        assert!(!token.is_cancelled());

        token.cancel();
        assert!(token.is_cancelled());

        token.reset();
        assert!(!token.is_cancelled());
    }

    #[test]
    fn f_00_xi_cancellation_registry_cancels_only_live_requests() {
        let registry = CancellationRegistry::new();
        let registration = registry.register("req-1").expect("alta");
        let token = registration.token();

        assert_eq!(registry.active_count(), 1);
        assert!(registry.cancel("req-1"));
        assert!(token.is_cancelled());
        assert!(!registry.cancel("missing"));

        drop(registration);
        assert_eq!(registry.active_count(), 0);
        assert!(!registry.cancel("req-1"));
    }

    /// #50: un id vivo no se sobrescribe; `cancel` nunca apunta a otro token.
    #[test]
    fn f_07_2_duplicate_live_request_ids_are_rejected() {
        let registry = CancellationRegistry::new();
        let first = registry.register("req-1").expect("alta");

        let error = registry.register("req-1").expect_err("duplicado");
        assert_eq!(error.code(), "stream.duplicate-request");

        assert!(registry.cancel("req-1"));
        assert!(first.token().is_cancelled());

        drop(first);
        assert!(registry.register("req-1").is_ok());
    }

    /// #50: si el IPC descarta el futuro (ventana cerrada), el token sale del registro.
    #[test]
    fn f_07_2_dropping_an_unfinished_request_future_releases_its_token() {
        let registry = CancellationRegistry::new();
        let registration = registry.register("req-1").expect("alta");
        let future = async move {
            let _registration = registration;
            std::future::pending::<()>().await;
        };
        assert_eq!(registry.active_count(), 1);

        drop(future);
        assert_eq!(registry.active_count(), 0);
    }

    #[test]
    fn f_07_2_active_requests_are_bounded() {
        let registry = CancellationRegistry::new();
        let live: Vec<_> = (0..MAX_ACTIVE_REQUESTS)
            .map(|index| registry.register(format!("req-{index}")).expect("alta"))
            .collect();

        let error = registry.register("one-too-many").expect_err("límite");
        assert_eq!(error.code(), "stream.too-many-requests");

        drop(live);
        assert_eq!(registry.active_count(), 0);
    }

    /// #50: cerrar una ventana cancela solo sus peticiones, y los ids locales no chocan.
    #[test]
    fn f_07_2_closing_a_window_cancels_only_its_requests() {
        let registry = CancellationRegistry::new();
        let id = "q-1-1";
        let query = registry
            .register(CancellationRegistry::scoped_id("query-a", id))
            .expect("alta");
        let main = registry
            .register(CancellationRegistry::scoped_id("main", id))
            .expect("mismo id local en otra ventana");
        let prefix_like = registry
            .register(CancellationRegistry::scoped_id("query-ab", id))
            .expect("alta");

        assert_eq!(registry.cancel_scope("query-a"), 1);
        assert!(query.token().is_cancelled());
        assert!(!main.token().is_cancelled());
        assert!(!prefix_like.token().is_cancelled());

        drop(query);
        assert_eq!(registry.active_count(), 2);
    }

    #[test]
    fn f_07_2_blank_request_ids_are_rejected() {
        let registry = CancellationRegistry::new();
        assert!(registry.register("  ").is_err());
        assert_eq!(registry.active_count(), 0);
    }
}
