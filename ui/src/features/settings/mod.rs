// SPDX-License-Identifier: GPL-3.0-or-later

//! Ajustes: perfil local, preferencias y asistente IA.
//! `Shell` es el estado compartido por la barra superior y sus paneles.

pub mod prefs;
pub mod profile;
mod view;

use arka_db_contract::assistant::{GetSettings, ResetOnboarding, SettingsDto};
use leptos::prelude::*;
use wasm_bindgen_futures::spawn_local;

use crate::features::onboarding::model;
use crate::i18n;
use crate::ipc;
pub use prefs::Preferences;
pub use view::{Avatar, SettingsDialog};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    General,
    Editor,
    Profile,
    Assistant,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Self::General, Self::Editor, Self::Profile, Self::Assistant];

    /// Clave i18n del título de la pestaña.
    pub fn label_key(self) -> &'static str {
        match self {
            Self::General => "settings.tab.general",
            Self::Editor => "settings.tab.editor",
            Self::Profile => "settings.tab.profile",
            Self::Assistant => "settings.tab.assistant",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::General => "settings-tab-general",
            Self::Editor => "settings-tab-editor",
            Self::Profile => "settings-tab-profile",
            Self::Assistant => "settings-tab-assistant",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Shell {
    pub settings: RwSignal<SettingsDto>,
    /// Pestaña abierta del diálogo de configuración.
    pub dialog: RwSignal<Option<Tab>>,
    pub assistant_open: RwSignal<bool>,
    /// Paleta de comandos (Ctrl/Cmd+K).
    pub palette_open: RwSignal<bool>,
    /// Asistente de primera ejecución visible (F-13.1).
    pub onboarding_open: RwSignal<bool>,
    /// Ya se consultó la marca de onboarding al arrancar: un `reload` posterior no la reabre.
    pub onboarding_checked: RwSignal<bool>,
}

impl Shell {
    pub fn new() -> Self {
        Self {
            settings: RwSignal::new(SettingsDto::default()),
            dialog: RwSignal::new(None),
            assistant_open: RwSignal::new(false),
            palette_open: RwSignal::new(false),
            onboarding_open: RwSignal::new(false),
            onboarding_checked: RwSignal::new(false),
        }
    }

    /// `true` si hay un overlay global abierto (ajustes, paleta u onboarding) (#65).
    pub fn overlay_open_untracked(self) -> bool {
        self.dialog.with_untracked(Option::is_some)
            || self.palette_open.get_untracked()
            || self.onboarding_open.get_untracked()
    }

    pub fn reload(self) {
        if !ipc::is_tauri() {
            return;
        }
        let first_attempt = !self.onboarding_checked.get_untracked();
        spawn_local(async move {
            match ipc::send(GetSettings).await {
                Ok(settings) => {
                    let onboarded = settings.onboarded;
                    self.settings.set(settings);
                    if first_attempt {
                        self.onboarding_checked.set(true);
                        // Si la marca es `false`, es una instalación nueva.
                        if model::should_show(onboarded) {
                            self.onboarding_open.set(true);
                        }
                    }
                }
                Err(_) => {
                    // Sin lectura fiable no se muestra el asistente ni se reintenta solo.
                    if first_attempt {
                        self.onboarding_checked.set(true);
                    }
                }
            }
        });
    }

    /// Cierra el asistente tras guardar: la previsualización ya es el tema guardado.
    pub fn finish_onboarding(self) {
        self.onboarding_checked.set(true);
        self.onboarding_open.set(false);
        self.reload();
    }

    /// Cierra sin guardar y descarta la previsualización de apariencia.
    pub fn close_onboarding(self) {
        self.onboarding_checked.set(true);
        self.onboarding_open.set(false);
        self.apply_current();
        // Si algo se llegó a guardar antes del error, el siguiente reload lo refleja.
        self.reload();
    }

    /// «Volver a mostrar el asistente»: marca no completada y lo abre en esta sesión.
    pub fn reset_onboarding(self) {
        let (onboarded, open) = model::after_reset();
        self.settings
            .update(|settings| settings.onboarded = onboarded);
        self.dialog.set(None);
        self.onboarding_checked.set(true);
        self.onboarding_open.set(open);
        if !ipc::is_tauri() {
            return;
        }
        spawn_local(async move {
            // Si el motor rechaza el reinicio, la marca guardada sigue como estaba.
            let _ = ipc::send(ResetOnboarding).await;
        });
    }

    /// Aplica los ajustes guardados al DOM y al idioma. Idempotente: se puede llamar tras
    /// cargar, guardar o al cerrar un diálogo para descartar una previsualización.
    pub fn apply_current(self) {
        let preferences = Preferences::from_settings(&self.settings.get_untracked());
        prefs::apply(&preferences);
        i18n::set_language(preferences.language.code());
    }

    /// Previsualiza unos ajustes sin persistirlos (los controles de Ajustes y la paleta).
    pub fn preview(self, preferences: &Preferences) {
        prefs::apply(preferences);
        i18n::set_language(preferences.language.code());
    }

    /// Cambia el tema desde la paleta y lo persiste con el resto de preferencias intactas.
    pub fn set_theme(self, theme: &str) {
        let mut preferences = Preferences::from_settings(&self.settings.get_untracked());
        preferences.theme = prefs::Theme::from_code(theme);
        self.preview(&preferences);
        self.settings.update(|settings| {
            settings.theme = preferences.theme.code().to_owned();
        });
        if !ipc::is_tauri() {
            return;
        }
        spawn_local(async move {
            // Si el backend rechaza el cambio, recargar restaura lo que estaba guardado.
            let _ = ipc::send(preferences.command()).await;
            self.reload();
        });
    }

    pub fn open_palette(self) {
        self.palette_open.set(true);
    }

    pub fn close_palette(self) {
        self.palette_open.set(false);
    }
}

impl Default for Shell {
    fn default() -> Self {
        Self::new()
    }
}
