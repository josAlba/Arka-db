// SPDX-License-Identifier: GPL-3.0-or-later

//! Iconos de trazo del mapa y de la columna: un solo grosor, `currentColor`, sin emoji ni
//! glifos Unicode haciendo de icono.

use leptos::prelude::*;

pub const LOCK: &str = "M6 11h12v9H6zM9 11V8a3 3 0 016 0v3";
pub const PENCIL: &str = "M4 20h4L19 9l-4-4L4 16v4zM13.5 6.5l4 4";
pub const CHEVRON: &str = "M9 6l6 6-6 6";
pub const STAR: &str = "M12 3l2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1-4.4-4.3 6.1-.9z";
pub const COPY: &str = "M9 9h11v11H9zM5 15H4V4h11v1";
pub const CLOSE: &str = "M6 6l12 12M18 6L6 18";
pub const RETRY: &str = "M20 11a8 8 0 10-2.3 5.7M20 4v7h-7";

/// Icono de trazo decorativo (el nombre accesible lo pone el control que lo contiene).
pub fn stroke(path: &'static str, size: u32) -> impl IntoView {
    view! {
        <svg
            class="glyph"
            viewBox="0 0 24 24"
            width=size
            height=size
            aria-hidden="true"
            focusable="false"
        >
            <path
                d=path
                fill="none"
                stroke="currentColor"
                stroke-width="1.75"
                stroke-linecap="round"
                stroke-linejoin="round"
            ></path>
        </svg>
    }
}

/// Igual que [`stroke`] pero relleno: para el favorito activo.
pub fn filled(path: &'static str, size: u32) -> impl IntoView {
    view! {
        <svg
            class="glyph"
            viewBox="0 0 24 24"
            width=size
            height=size
            aria-hidden="true"
            focusable="false"
        >
            <path
                d=path
                fill="currentColor"
                stroke="currentColor"
                stroke-width="1.75"
                stroke-linejoin="round"
            ></path>
        </svg>
    }
}
