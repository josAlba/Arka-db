// SPDX-License-Identifier: GPL-3.0-or-later

//! `keydown` en `document`: después del elemento con foco y antes de los atajos de `window`.
//!
//! Lo usa quien debe consumir `Esc` antes que la vista de esquema (que con `Esc` abandona la
//! base), sin quitárselo a un control que ya lo haya atendido.

use leptos::ev::KeyboardEvent;
use leptos::prelude::*;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

/// Registra el manejador hasta que se limpie el owner actual.
pub fn on_document_keydown(handler: impl Fn(KeyboardEvent) + 'static) {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    let callback = Closure::<dyn Fn(KeyboardEvent)>::new(handler);
    let _ = document.add_event_listener_with_callback("keydown", callback.as_ref().unchecked_ref());
    let slot = StoredValue::new_local(Some((document, callback)));
    on_cleanup(move || {
        let _ = slot.try_update_value(|slot| {
            if let Some((document, callback)) = slot.take() {
                let _ = document.remove_event_listener_with_callback(
                    "keydown",
                    callback.as_ref().unchecked_ref(),
                );
            }
        });
    });
}

/// `true` si hay un diálogo modal pintado: `Esc` es suyo.
pub fn modal_open() -> bool {
    web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| {
            document
                .query_selector("[aria-modal=\"true\"]")
                .ok()
                .flatten()
        })
        .is_some()
}
