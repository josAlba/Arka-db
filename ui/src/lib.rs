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

/// Hojas de estilo por área, en orden de cascada: tokens de marca primero, base después.
const STYLES: &[&str] = &[
    include_str!("../../docs/brand/tokens.css"),
    include_str!("../styles/base.css"),
    include_str!("../styles/shell-column.css"),
    include_str!("../styles/map.css"),
    include_str!("../styles/erd.css"),
    include_str!("../styles/redis.css"),
    include_str!("../styles/inspector.css"),
    include_str!("../styles/tree.css"),
    include_str!("../styles/controls.css"),
    include_str!("../styles/map-compact.css"),
    include_str!("../styles/wizard.css"),
    include_str!("../styles/shell.css"),
    include_str!("../styles/settings.css"),
    include_str!("../styles/panels.css"),
    include_str!("../styles/query.css"),
    include_str!("../styles/health.css"),
    include_str!("../styles/backup-history.css"),
    include_str!("../styles/data.css"),
    include_str!("../styles/ddl.css"),
    include_str!("../styles/prefs-palette.css"),
    include_str!("../styles/onboarding.css"),
];

/// Inyecta los tokens de marca y el CSS de la app, y monta la UI.
pub fn mount() {
    for css in STYLES {
        inject_style(css);
    }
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
