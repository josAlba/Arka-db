// SPDX-License-Identifier: GPL-3.0-or-later

//! Ajustes: perfil local y asistente IA. `Shell` es el estado de la barra y sus paneles.

pub mod profile;
mod view;

use arka_db_contract::assistant::{GetSettings, SettingsDto};
use leptos::prelude::*;

use crate::ipc;
pub use view::{Avatar, SettingsDialog};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Profile,
    Assistant,
}

#[derive(Debug, Clone, Copy)]
pub struct Shell {
    pub settings: RwSignal<SettingsDto>,
    /// Pestaña abierta del diálogo de configuración.
    pub dialog: RwSignal<Option<Tab>>,
    pub assistant_open: RwSignal<bool>,
}

impl Shell {
    pub fn new() -> Self {
        Self {
            settings: RwSignal::new(SettingsDto::default()),
            dialog: RwSignal::new(None),
            assistant_open: RwSignal::new(false),
        }
    }

    pub fn reload(self) {
        if !ipc::is_tauri() {
            return;
        }
        wasm_bindgen_futures::spawn_local(async move {
            if let Ok(settings) = ipc::send(GetSettings).await {
                self.settings.set(settings);
            }
        });
    }
}

impl Default for Shell {
    fn default() -> Self {
        Self::new()
    }
}
