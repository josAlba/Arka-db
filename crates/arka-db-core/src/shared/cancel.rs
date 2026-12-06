// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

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
}

/// Registro de peticiones en curso que se pueden cancelar desde el IPC.
#[derive(Debug, Clone, Default)]
pub struct CancellationRegistry {
    tokens: Arc<Mutex<HashMap<String, CancelToken>>>,
}

impl CancellationRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registra una petición y devuelve su token. Si el registro está envenenado,
    /// la petición queda sin cancelación remota pero sigue siendo válida.
    pub fn register(&self, request_id: impl Into<String>) -> CancelToken {
        let token = CancelToken::new();
        if let Ok(mut tokens) = self.tokens.lock() {
            tokens.insert(request_id.into(), token.clone());
        }
        token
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

    /// Elimina una petición terminada para no acumular tokens.
    pub fn finish(&self, request_id: &str) {
        if let Ok(mut tokens) = self.tokens.lock() {
            tokens.remove(request_id);
        }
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
        let token = registry.register("req-1");

        assert_eq!(registry.active_count(), 1);
        assert!(registry.cancel("req-1"));
        assert!(token.is_cancelled());
        assert!(!registry.cancel("missing"));

        registry.finish("req-1");
        assert_eq!(registry.active_count(), 0);
        assert!(!registry.cancel("req-1"));
    }
}
