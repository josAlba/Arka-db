// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use arka_db_contract::StreamEvent;

use crate::shared::CancelToken;

/// Destino de los eventos de streaming. La implementación (canal Tauri) vive en `app`.
pub trait EventSink: Send + Sync {
    fn emit(&self, event: StreamEvent);
}

/// Contexto de una ejecución: cancelación cooperativa y emisión de eventos.
///
/// Es deliberadamente pequeño: los handlers reciben `&Ctx` y no conocen Tauri ni el canal.
#[derive(Clone)]
pub struct Ctx {
    cancel: CancelToken,
    sink: Option<Arc<dyn EventSink>>,
}

impl Ctx {
    pub fn new() -> Self {
        Self {
            cancel: CancelToken::new(),
            sink: None,
        }
    }

    pub fn with_cancel(cancel: CancelToken) -> Self {
        Self { cancel, sink: None }
    }

    pub fn with_sink(sink: Arc<dyn EventSink>) -> Self {
        Self {
            cancel: CancelToken::new(),
            sink: Some(sink),
        }
    }

    pub fn with_cancel_and_sink(cancel: CancelToken, sink: Arc<dyn EventSink>) -> Self {
        Self {
            cancel,
            sink: Some(sink),
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// Emite un evento a la UI si hay un canal conectado; si no, no hace nada.
    pub fn emit(&self, event: StreamEvent) {
        if let Some(sink) = &self.sink {
            sink.emit(event);
        }
    }
}

impl Default for Ctx {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct RecordingSink {
        events: Mutex<Vec<StreamEvent>>,
    }

    impl EventSink for RecordingSink {
        fn emit(&self, event: StreamEvent) {
            if let Ok(mut events) = self.events.lock() {
                events.push(event);
            }
        }
    }

    #[test]
    fn f_00_xi_ctx_emits_stream_events_and_exposes_cancellation() {
        let sink = Arc::new(RecordingSink::default());
        let ctx = Ctx::with_sink(sink.clone());

        ctx.emit(StreamEvent::new(
            "row_batch",
            serde_json::json!({ "index": 1 }),
        ));
        assert!(!ctx.is_cancelled());
        assert_eq!(sink.events.lock().expect("sin envenenar").len(), 1);

        ctx.cancel();
        assert!(ctx.is_cancelled());
    }
}
