// SPDX-License-Identifier: GPL-3.0-or-later

//! Confirmación de borrado de una conexión con el diálogo propio de la app (F-01.3).
//!
//! No usa `window.confirm`: el webview de Tauri no lo muestra en todas las plataformas y en
//! macOS devuelve `false`, así que el borrado se cancelaba sin avisar.

use leptos::html::{Button, Div};
use leptos::prelude::*;

use crate::features::map::Workspace;
use crate::features::wizard::dialog::{close_icon, tab_trap};
use crate::i18n::{t, tf};

#[component]
pub fn DeleteConnectionDialog(connection: String, name: String) -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let dialog_ref = NodeRef::<Div>::new();
    let cancel_ref = NodeRef::<Button>::new();

    let close = move || workspace.dialog.set(None);
    let confirm = move |_| workspace.delete_connection(connection.clone());

    // El foco empieza en «Cancelar»: la acción destructiva nunca es la opción por defecto.
    Effect::new(move |_| {
        request_animation_frame(move || {
            if let Some(button) = cancel_ref.try_get_untracked().flatten() {
                let _ = button.focus();
            }
        });
    });
    let escape = window_event_listener(leptos::ev::keydown, move |event| {
        if event.key() == "Escape" {
            event.prevent_default();
            event.stop_immediate_propagation();
            close();
        }
    });
    on_cleanup(move || escape.remove());

    let message = tf("sidebar.delete_confirm", &[("name", &name)]);

    view! {
        <div class="wz-backdrop" on:click=move |_| close()>
            <div
                class="wz delete-dialog"
                role="alertdialog"
                aria-modal="true"
                aria-labelledby="delete-connection-title"
                aria-describedby="delete-connection-body"
                tabindex="-1"
                node_ref=dialog_ref
                on:click=|event| event.stop_propagation()
                on:keydown=tab_trap(dialog_ref)
            >
                <div class="settings-header">
                    <h2 id="delete-connection-title">{move || t("sidebar.delete")}</h2>
                    <button
                        type="button"
                        class="icon-button"
                        aria-label=move || t("common.close")
                        on:click=move |_| close()
                    >
                        {close_icon()}
                    </button>
                </div>
                <div class="wz-body">
                    <p id="delete-connection-body">{message}</p>
                </div>
                <div class="wz-footer">
                    <button
                        type="button"
                        class="button button--ghost"
                        node_ref=cancel_ref
                        on:click=move |_| close()
                    >
                        {move || t("common.cancel")}
                    </button>
                    <button type="button" class="button button--danger" on:click=confirm>
                        {move || t("sidebar.delete_action")}
                    </button>
                </div>
            </div>
        </div>
    }
}
