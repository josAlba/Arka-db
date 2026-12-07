// SPDX-License-Identifier: GPL-3.0-or-later

//! Composition root de Arka DB.
//!
//! Es el único lugar donde se construyen implementaciones concretas y se conectan al bus CQRS.

mod events;
mod ipc;
mod state;
mod store;
mod wiring;

use std::path::{Path, PathBuf};

use arka_db_core::shared::AppResult;
use tauri::Manager;

fn start(data_dir: &Path) -> AppResult<state::AppState> {
    let previous = std::env::current_dir().unwrap_or_default();
    state::AppState::new(&store::prepare(data_dir, &previous)?)
}

/// Comprueba que el núcleo arranca, sin abrir ventana (humo de instaladores).
fn smoke() {
    let dir = std::env::var_os("ARKA_DB_SMOKE_DIR")
        .map_or_else(|| std::env::temp_dir().join("arka-db-smoke"), PathBuf::from);
    match start(&dir) {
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

/// Arranca la ventana principal y el bus CQRS.
pub fn run() {
    if std::env::args().any(|argument| argument == "--smoke") {
        smoke();
        return;
    }

    let result = tauri::Builder::default()
        .setup(|app| {
            let state = start(&app.path().app_data_dir()?).map_err(|error| {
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
        .invoke_handler(tauri::generate_handler![
            ipc::dispatch,
            ipc::dispatch_stream,
            ipc::cancel
        ])
        .run(tauri::generate_context!());

    if let Err(error) = result {
        eprintln!("Arka DB terminó con error: {error}");
        std::process::exit(1);
    }
}
