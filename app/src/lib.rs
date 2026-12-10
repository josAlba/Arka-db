// SPDX-License-Identifier: GPL-3.0-or-later

//! Composition root de Arka DB.
//!
//! Es el único lugar donde se construyen implementaciones concretas y se conectan al bus CQRS.

pub mod backup_store;
pub mod confirmation;
mod events;
mod ipc;
pub mod query_window;
pub mod session_unlocks;
mod state;
mod store;
mod wiring;

use std::path::{Path, PathBuf};
use std::time::Duration;

use arka_db_core::shared::AppResult;
use query_window::PendingQuerySql;
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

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

/// Abre la consulta en una ventana independiente o enfoca la que ya existe (F-06).
///
/// La URL solo lleva el id de conexión y la base. El SQL se deja en [`PendingQuerySql`] y la
/// ventana lo retira por IPC: nunca aparece en la URL. Si la ventana ya existe, se le avisa
/// para que aplique el SQL nuevo en vez de ignorarlo.
#[tauri::command]
async fn open_query_window(
    app: tauri::AppHandle,
    pending: tauri::State<'_, PendingQuerySql>,
    connection: String,
    database: String,
    sql: Option<String>,
) -> Result<(), String> {
    let label = query_window::query_window_label(&connection, &database);

    if let Some(window) = app.get_webview_window(&label) {
        if sql.as_deref().is_some_and(|sql| !sql.trim().is_empty()) {
            pending.put(&label, sql);
            window
                .eval(query_window::notify_script())
                .map_err(|error| error.to_string())?;
        }
        window.set_focus().map_err(|error| error.to_string())?;
        return Ok(());
    }

    pending.put(&label, sql);
    let path = query_window::query_window_path(&connection, &database);
    let built = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App(path.into()))
        .title("Arka DB · Consulta")
        .inner_size(1000.0, 760.0)
        .min_inner_size(760.0, 560.0)
        .build();
    if let Err(error) = built {
        // Sin ventana no hay quien lo retire: el SQL no se queda en memoria.
        let _ = pending.take(&label);
        return Err(error.to_string());
    }

    Ok(())
}

/// Entrega una sola vez el SQL pendiente de la ventana que lo pide (F-06).
#[tauri::command]
fn take_query_window_sql(
    window: tauri::WebviewWindow,
    pending: tauri::State<'_, PendingQuerySql>,
) -> Option<String> {
    pending.take(window.label())
}

/// Cierra la ventana que invoca el comando (botón «Cerrar» del modo consulta).
#[tauri::command]
fn close_query_window(window: tauri::WebviewWindow) -> Result<(), String> {
    window.close().map_err(|error| error.to_string())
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
            ipc::cancel,
            open_query_window,
            take_query_window_sql,
            close_query_window
        ]);

    let result = tauri::Builder::default()
        .manage(PendingQuerySql::default())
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
        // Al cerrar una ventana se cancelan sus consultas (sus tokens salen del registro al
        // terminar) y se descarta el SQL que no llegó a retirar (#49/#50).
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Destroyed = event {
                if let Some(state) = window.try_state::<state::AppState>() {
                    state.cancellations.cancel_scope(window.label());
                }
                if let Some(pending) = window.try_state::<PendingQuerySql>() {
                    let _ = pending.take(window.label());
                }
            }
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
