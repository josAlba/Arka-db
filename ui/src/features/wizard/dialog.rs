// SPDX-License-Identifier: GPL-3.0-or-later

//! Gramática común de diálogo (rediseño «Atlas estelar»): trampa de foco con Tab y el icono
//! de cierre de trazo. El estilo vive en `styles/wizard.css` (`.wz-backdrop`, `.wz`,
//! `.wz-header`, `.wz-body`, `.wz-footer` y sus equivalentes por área). Esc lo gestiona cada
//! diálogo (issue #65); aquí solo se atrapa el Tab para que el foco no salga del diálogo.

use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::features::keys::on_document_keydown;
use crate::i18n::t;

/// Elementos que reciben foco con Tab, en orden de documento.
const FOCUSABLE: &str = "button:not([disabled]),a[href],input:not([disabled]),\
    select:not([disabled]),textarea:not([disabled]),[tabindex]:not([tabindex='-1'])";

/// Índice del siguiente elemento enfocable dentro del diálogo. `current` es la posición del
/// foco actual entre los `len` enfocables (`None` si el foco está en el propio diálogo o fuera).
/// Devuelve `None` cuando no hay nada enfocable: el foco se queda donde está.
pub fn next_focus(current: Option<usize>, len: usize, backwards: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(match (current, backwards) {
        (None, false) => 0,
        (None, true) => len - 1,
        (Some(index), false) => (index + 1) % len,
        (Some(index), true) => index.checked_sub(1).unwrap_or(len - 1),
    })
}

fn focusable(root: &web_sys::Element) -> Vec<web_sys::HtmlElement> {
    let Ok(list) = root.query_selector_all(FOCUSABLE) else {
        return Vec::new();
    };
    (0..list.length())
        .filter_map(|index| list.get(index))
        .filter_map(|node| node.dyn_into::<web_sys::HtmlElement>().ok())
        // Lo oculto (display:none) no tiene cajas: no debe recibir foco.
        .filter(|element| element.offset_parent().is_some() || element.offset_width() > 0)
        .collect()
}

/// Atrapa Tab y Shift+Tab dentro de `root`. Se usa como `on:keydown` del panel del diálogo.
pub fn trap_tab(root: &web_sys::Element, event: &web_sys::KeyboardEvent) {
    if event.key() != "Tab" {
        return;
    }
    let elements = focusable(root);
    let active = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.active_element());
    let current = active.and_then(|active| {
        elements
            .iter()
            .position(|element| active.is_same_node(Some(element.as_ref())))
    });
    event.prevent_default();
    if let Some(index) = next_focus(current, elements.len(), event.shift_key()) {
        let _ = elements[index].focus();
    }
}

/// Manejador `on:keydown` listo para un `NodeRef<Div>` del panel.
pub fn tab_trap(
    dialog: NodeRef<leptos::html::Div>,
) -> impl Fn(leptos::ev::KeyboardEvent) + Copy + 'static {
    move |event: leptos::ev::KeyboardEvent| {
        if let Some(root) = dialog.get_untracked() {
            trap_tab(root.as_ref(), &event);
        }
    }
}

/// Confirmación con el diálogo propio de la app: `window.confirm` no funciona en el webview.
///
/// El foco empieza en la salida segura; `Esc` y el fondo equivalen a ella.
#[component]
pub fn ConfirmDialog(
    /// Clave i18n del título.
    title: &'static str,
    /// Clave i18n del texto.
    body: &'static str,
    /// Clave i18n de la acción que pierde algo.
    confirm: &'static str,
    /// Clave i18n de la salida segura.
    keep: &'static str,
    on_confirm: Callback<()>,
    on_keep: Callback<()>,
) -> impl IntoView {
    let dialog_ref = NodeRef::<leptos::html::Div>::new();
    let keep_ref = NodeRef::<leptos::html::Button>::new();
    Effect::new(move |_| {
        request_animation_frame(move || {
            if let Some(button) = keep_ref.try_get_untracked().flatten() {
                let _ = button.focus();
            }
        });
    });
    on_document_keydown(move |event| {
        if event.key() == "Escape" && !event.default_prevented() {
            event.prevent_default();
            event.stop_propagation();
            on_keep.run(());
        }
    });

    view! {
        <div class="wz-backdrop wz-backdrop--confirm" on:click=move |event| {
            event.stop_propagation();
            on_keep.run(());
        }>
            <div
                class="wz delete-dialog"
                role="alertdialog"
                aria-modal="true"
                aria-labelledby="confirm-dialog-title"
                aria-describedby="confirm-dialog-body"
                tabindex="-1"
                node_ref=dialog_ref
                on:click=|event| event.stop_propagation()
                on:keydown=tab_trap(dialog_ref)
            >
                <div class="settings-header">
                    <h2 id="confirm-dialog-title">{move || t(title)}</h2>
                </div>
                <div class="wz-body">
                    <p id="confirm-dialog-body">{move || t(body)}</p>
                </div>
                <div class="wz-footer">
                    <button
                        type="button"
                        class="button button--ghost"
                        node_ref=keep_ref
                        on:click=move |_| on_keep.run(())
                    >
                        {move || t(keep)}
                    </button>
                    <button
                        type="button"
                        class="button button--danger"
                        on:click=move |_| on_confirm.run(())
                    >
                        {move || t(confirm)}
                    </button>
                </div>
            </div>
        </div>
    }
}

/// Icono de cierre de trazo (sustituye al glifo «✕» en los botones de cerrar).
pub fn close_icon() -> impl IntoView {
    view! {
        <svg class="dialog-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
            <path d="M3.5 3.5l9 9M12.5 3.5l-9 9" />
        </svg>
    }
}

/// Candado de trazo para «Solo lectura» (sustituye al emoji 🔒).
pub fn lock_icon() -> impl IntoView {
    view! {
        <svg class="dialog-icon" viewBox="0 0 16 16" width="13" height="13" aria-hidden="true">
            <rect x="3" y="7" width="10" height="7" rx="1.5" />
            <path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2" />
        </svg>
    }
}

/// Marca de verificación de trazo para confirmaciones.
pub fn check_icon() -> impl IntoView {
    view! {
        <svg class="dialog-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
            <path d="M3 8.5l3.2 3L13 4.5" />
        </svg>
    }
}

#[cfg(test)]
mod tests {
    use super::next_focus;

    /// Rediseño · gramática de diálogo: Tab avanza y vuelve al primero desde el último.
    #[test]
    fn tab_wraps_forward() {
        assert_eq!(next_focus(Some(0), 3, false), Some(1));
        assert_eq!(next_focus(Some(2), 3, false), Some(0));
    }

    /// Shift+Tab retrocede y desde el primero salta al último.
    #[test]
    fn shift_tab_wraps_backwards() {
        assert_eq!(next_focus(Some(1), 3, true), Some(0));
        assert_eq!(next_focus(Some(0), 3, true), Some(2));
    }

    /// Con el foco en el panel (fuera de la lista), Tab entra por el primero y Shift+Tab por el último.
    #[test]
    fn focus_on_panel_enters_at_the_edges() {
        assert_eq!(next_focus(None, 4, false), Some(0));
        assert_eq!(next_focus(None, 4, true), Some(3));
    }

    /// Sin enfocables el foco no sale del diálogo.
    #[test]
    fn nothing_focusable_keeps_focus() {
        assert_eq!(next_focus(None, 0, false), None);
        assert_eq!(next_focus(Some(0), 0, true), None);
    }
}
