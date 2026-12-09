// SPDX-License-Identifier: GPL-3.0-or-later

//! UI de Arka DB en Rust (Leptos CSR, WASM).
//!
//! Solo depende de `arka-db-contract`: no conoce drivers, disco, red ni el núcleo.

use leptos::prelude::*;

mod app;
pub mod brand;
mod detached;
pub mod features;
pub mod i18n;
pub mod ipc;

pub use app::App;

/// Inyecta los tokens de marca y el CSS de la app, y monta la UI.
pub fn mount() {
    inject_style(include_str!("../../docs/brand/tokens.css"));
    inject_style(include_str!("../styles/app.css"));
    leptos::mount::mount_to_body(|| view! { <App /> });
}

fn inject_style(css: &str) {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    let Ok(style) = document.create_element("style") else {
        return;
    };

    style.set_text_content(Some(css));
    if let Some(head) = document.head() {
        let _ = head.append_child(&style);
    }
}
