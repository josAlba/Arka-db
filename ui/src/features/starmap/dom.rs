// SPDX-License-Identifier: GPL-3.0-or-later

//! Utilidades de DOM de las cartas en canvas: reloj, movimiento reducido, tema y contexto 2D.

use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

pub fn now() -> f64 {
    js_sys::Date::now()
}

fn root() -> Option<web_sys::Element> {
    web_sys::window()?.document()?.document_element()
}

/// Movimiento reducido del sistema o del ajuste de la app (`data-motion="reduced"`).
pub fn reduced_motion() -> bool {
    let attribute = root()
        .and_then(|root| root.get_attribute("data-motion"))
        .is_some_and(|value| value == "reduced");
    attribute
        || web_sys::window()
            .and_then(|window| {
                window
                    .match_media("(prefers-reduced-motion: reduce)")
                    .ok()
                    .flatten()
            })
            .is_some_and(|query| query.matches())
}

/// Tema activo: al cambiar se relee la paleta.
pub fn theme_key() -> String {
    root()
        .and_then(|root| root.get_attribute("data-theme"))
        .unwrap_or_default()
}

pub fn context(canvas: &HtmlCanvasElement) -> Option<CanvasRenderingContext2d> {
    canvas
        .get_context("2d")
        .ok()
        .flatten()
        .and_then(|context| context.dyn_into::<CanvasRenderingContext2d>().ok())
}
