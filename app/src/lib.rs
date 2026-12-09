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

/// Prefijo y longitud máxima de la etiqueta de una ventana de consulta.
const QUERY_WINDOW_PREFIX: &str = "query-";
const QUERY_WINDOW_LABEL_MAX: usize = 64;

fn sanitize_label_char(ch: char) -> char {
    if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
        ch
    } else {
        '_'
    }
}

/// Etiqueta estable y segura de la ventana de consulta: `query-<connection>-<database>`.
///
/// Solo usa `[A-Za-z0-9_-]` y nunca supera 64 caracteres, el límite de Tauri. Es determinista:
/// abrir dos veces la misma conexión y base reutiliza la ventana en vez de duplicarla.
fn query_window_label(connection: &str, database: &str) -> String {
    let mut label = String::from(QUERY_WINDOW_PREFIX);
    label.push_str(connection);
    label.push('-');
    label.push_str(database);
    label
        .chars()
        .map(sanitize_label_char)
        .take(QUERY_WINDOW_LABEL_MAX)
        .collect()
}

/// Abre la consulta en una ventana independiente o enfoca la que ya existe (F-06).
///
/// La URL solo lleva el id de conexión, la base y el SQL visible: nunca secretos.
#[tauri::command]
async fn open_query_window(
    app: tauri::AppHandle,
    connection: String,
    database: String,
    sql: Option<String>,
) -> Result<(), String> {
    let label = query_window_label(&connection, &database);

    if let Some(window) = app.get_webview_window(&label) {
        window.set_focus().map_err(|error| error.to_string())?;
        return Ok(());
    }

    let mut path = format!(
        "index.html?detached=query&connection={}&database={}",
        urlencoding::encode(&connection),
        urlencoding::encode(&database),
    );
    if let Some(sql) = sql.filter(|sql| !sql.trim().is_empty()) {
        path.push_str("&sql=");
        path.push_str(&urlencoding::encode(&sql));
    }

    WebviewWindowBuilder::new(&app, &label, WebviewUrl::App(path.into()))
        .title("Arka DB · Consulta")
        .inner_size(1000.0, 760.0)
        .min_inner_size(760.0, 560.0)
        .build()
        .map_err(|error| error.to_string())?;

    Ok(())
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
            close_query_window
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_06_1_query_window_label_is_stable_and_readable() {
        assert_eq!(
            query_window_label("prod-1", "shop"),
            "query-prod-1-shop".to_owned()
        );
        assert_eq!(
            query_window_label("prod-1", "shop"),
            query_window_label("prod-1", "shop"),
        );
    }

    #[test]
    fn f_06_1_query_window_label_sanitizes_unsafe_characters() {
        let label = query_window_label("prod 1/ñ", "shop:dev");
        assert_eq!(label, "query-prod_1__-shop_dev".to_owned());
        assert!(label
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_'));
    }

    #[test]
    fn f_06_1_query_window_label_never_exceeds_tauri_limit() {
        let long = "x".repeat(120);
        let label = query_window_label(&long, &long);
        assert_eq!(label.chars().count(), QUERY_WINDOW_LABEL_MAX);
        assert!(label.starts_with(QUERY_WINDOW_PREFIX));
    }
}
