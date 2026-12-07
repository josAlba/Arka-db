// SPDX-License-Identifier: GPL-3.0-or-later

//! Composition root de Arka DB.
//!
//! Es el único lugar donde se construyen implementaciones concretas y se conectan al bus CQRS.

mod events;
mod ipc;
mod state;
mod wiring;

use tauri::Manager;

/// Arranca la ventana principal y el bus CQRS.
pub fn run() {
    if std::env::args().any(|argument| argument == "--smoke") {
        match state::AppState::new() {
            Ok(_) => {
                println!("Arka DB smoke OK");
                return;
            }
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

    let state = match state::AppState::new() {
        Ok(state) => state,
        Err(error) => {
            eprintln!(
                "No se pudo arrancar Arka DB: {} ({})",
                error.message(),
                error.code()
            );
            std::process::exit(1);
        }
    };

    let result = tauri::Builder::default()
        .manage(state)
        .setup(|app| {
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
