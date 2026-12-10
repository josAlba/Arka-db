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
pub const CHECK: &str = "M5 12.5l4.5 4.5L19 7.5";
pub const PLUS: &str = "M12 5v14M5 12h14";
pub const MINUS: &str = "M5 12h14";
pub const ARROW_LEFT: &str = "M19 12H5M11 6l-6 6 6 6";
pub const ARROW_RIGHT: &str = "M5 12h14M13 6l6 6-6 6";
pub const EXTERNAL: &str = "M8 16L17 7M10 7h7v7";
pub const CHEVRON_DOWN: &str = "M6 9l6 6 6-6";
pub const SPARK: &str = "M12 3l1.9 5.6L19.5 10.5l-5.6 1.9L12 18l-1.9-5.6L4.5 10.5l5.6-1.9z";
pub const WARNING: &str = "M12 4l9 16H3zM12 10v4.5M12 17.5v.01";
pub const RING: &str = "M12 6.5a5.5 5.5 0 110 11 5.5 5.5 0 010-11z";
pub const DOT: &str = "M12 9.5a2.5 2.5 0 110 5 2.5 2.5 0 010-5z";
pub const HALF: &str = "M12 6.5a5.5 5.5 0 110 11 5.5 5.5 0 010-11zM12 6.5v11";
pub const RUNNING: &str = "M12 6.5a5.5 5.5 0 015.5 5.5M6.5 12A5.5 5.5 0 0012 17.5";
pub const SQUARE: &str = "M7.5 7.5h9v9h-9z";
pub const BLOCKED: &str = "M12 5a7 7 0 110 14 7 7 0 010-14zM7 7l10 10";
pub const DASH: &str = "M7 12h10";
pub const EDIT: &str = "M4 20h4L19 9l-4-4L4 16v4z";
pub const BANG: &str = "M12 5v9M12 18v.01";
pub const INFO: &str = "M12 11v6M12 7.5v.01";
pub const TILDE: &str = "M5 13c2-3 4-3 7 0s5 3 7 0";
pub const HOME: &str = "M3 11l9-8 9 8M5 9.5V21h14V9.5";
pub const PULSE: &str = "M3 12h4l3-8 4 16 3-8h4";
pub const CLOCK: &str = "M12 3.5a8.5 8.5 0 110 17 8.5 8.5 0 010-17zM12 7.5V12l3 2";
pub const ARCHIVE: &str = "M4 5h16v4H4zM5 9v10h14V9M10 13h4";
pub const MENU: &str = "M4 7h16M4 12h16M4 17h16";
pub const PLAY: &str = "M8 5.5l10 6.5-10 6.5z";

/// Trazo SVG equivalente a un símbolo de estado de texto (`✓`, `✕`, `▲`…). Los modelos siguen
/// devolviendo el símbolo (es lo que comprueban sus tests y lo que lee un lector de texto
/// plano); la vista lo pinta como icono de trazo. `None` si el símbolo no tiene icono.
pub fn symbol_path(symbol: &str) -> Option<(&'static str, bool)> {
    Some(match symbol {
        "✓" | "✔" => (CHECK, false),
        "✕" | "✗" | "×" => (CLOSE, false),
        "▲" | "⚠" => (WARNING, false),
        "●" => (DOT, true),
        "○" => (RING, false),
        "◐" | "◑" => (HALF, false),
        "◌" => (RUNNING, false),
        "■" => (SQUARE, false),
        "⊘" => (BLOCKED, false),
        "—" | "−" | "-" => (DASH, false),
        "·" => (DOT, true),
        "✎" => (EDIT, false),
        "!" => (BANG, false),
        "i" => (INFO, false),
        "~" => (TILDE, false),
        "+" => (PLUS, false),
        "✦" | "✧" => (SPARK, false),
        "⌂" => (HOME, false),
        "≈" => (PULSE, false),
        "◷" => (CLOCK, false),
        "▣" => (ARCHIVE, false),
        "≡" => (MENU, false),
        "▶" => (PLAY, false),
        "←" => (ARROW_LEFT, false),
        "→" => (ARROW_RIGHT, false),
        "↗" => (EXTERNAL, false),
        "⌄" => (CHEVRON_DOWN, false),
        _ => return None,
    })
}

/// Pinta un símbolo de estado como icono de trazo (o el propio texto si no tiene icono).
pub fn symbol(symbol: &'static str, size: u32) -> AnyView {
    match symbol_path(symbol) {
        Some((path, true)) => filled(path, size).into_any(),
        Some((path, false)) => stroke(path, size).into_any(),
        None => view! { <span class="glyph-text">{symbol}</span> }.into_any(),
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    /// Todos los símbolos de estado que devuelven los modelos tienen icono de trazo: ninguna
    /// vista vuelve a pintar un glifo Unicode como icono.
    #[test]
    fn every_state_symbol_has_a_stroke_icon() {
        for symbol in [
            "✓", "✕", "▲", "●", "○", "◐", "◌", "■", "⊘", "—", "·", "✎", "!", "i", "~", "+", "−",
            "✦", "✧", "⌂", "≈", "◷", "▣", "≡", "◑", "▶", "←", "→", "↗", "⌄",
        ] {
            assert!(symbol_path(symbol).is_some(), "falta icono para {symbol}");
        }
        assert_eq!(symbol_path("✓"), Some((CHECK, false)));
        assert!(symbol_path("x").is_none());
    }
}
