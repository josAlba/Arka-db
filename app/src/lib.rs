// SPDX-License-Identifier: GPL-3.0-or-later

//! Composition root de Arka DB.
//!
//! Es el único lugar donde se construyen implementaciones concretas y se conectan al bus CQRS.

pub mod backup_store;
pub mod confirmation;
mod events;
mod ipc;
pub mod session_unlocks;
mod state;
mod store;
mod wiring;

use std::path::{Path, PathBuf};
use std::time::Duration;

use arka_db_core::shared::AppResult;
use tauri::Manager;

fn start(data_dir: &Path) -> AppResult<state::AppState> {
    let previous = std::env::current_dir().unwrap_or_default();
    state::AppState::new(&store::prepare(data_dir, &previous)?)
}

/// Plazo para que la interfaz cargue en `--smoke-ui`.
const UI_SMOKE_TIMEOUT: Duration = Duration::from_secs(60);

/// Carpeta de datos desechable de los modos de humo.
fn smoke_dir() -> PathBuf {
    std::env::var_os("ARKA_DB_SMOKE_DIR")
        .map_or_else(|| std::env::temp_dir().join("arka-db-smoke"), PathBuf::from)
}

/// Comprueba que el núcleo arranca, sin abrir ventana (humo de instaladores).
fn smoke() {
    match start(&smoke_dir()) {
        Ok(_) => println!("Arka DB smoke OK"),
        Err(error) => {
            eprintln!(
                "Arka DB smoke failed: {} ({})",
                error.message(),
                error.code()
            );
            std::process::exit(1);
        }
    }
}

/// Falla el proceso si la interfaz no ha llamado al motor dentro del plazo.
fn watch_ui_smoke() {
    std::thread::spawn(|| {
        std::thread::sleep(UI_SMOKE_TIMEOUT);
        eprintln!("Arka DB UI smoke failed: la interfaz no ha cargado");
        std::process::exit(1);
    });
}

/// Arranca la ventana principal y el bus CQRS.
///
/// Con `--smoke-ui` abre la ventana y termina bien en cuanto la interfaz llama al motor.
pub fn run() {
    if std::env::args().any(|argument| argument == "--smoke") {
        smoke();
        return;
    }

    let ui_smoke = std::env::args().any(|argument| argument == "--smoke-ui");
    if ui_smoke {
        watch_ui_smoke();
    }
    let handler: Box<dyn Fn(tauri::ipc::Invoke) -> bool + Send + Sync> =
        Box::new(tauri::generate_handler![
            ipc::dispatch,
            ipc::dispatch_stream,
            ipc::cancel
        ]);

    let result = tauri::Builder::default()
        .setup(move |app| {
            let data_dir = if ui_smoke {
                smoke_dir()
            } else {
                app.path().app_data_dir()?
            };
            let state = start(&data_dir).map_err(|error| {
                format!(
                    "No se pudo arrancar Arka DB: {} ({})",
                    error.message(),
                    error.code()
                )
            })?;
            app.manage(state);
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_title("Arka DB");
            }
            Ok(())
        })
        .invoke_handler(move |invoke| {
            if ui_smoke {
                println!("Arka DB UI smoke OK");
                std::process::exit(0);
            }
            handler(invoke)
        })
        .run(tauri::generate_context!());

    if let Err(error) = result {
        eprintln!("Arka DB terminó con error: {error}");
        std::process::exit(1);
    }
}
