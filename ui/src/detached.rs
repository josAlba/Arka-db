// SPDX-License-Identifier: GPL-3.0-or-later

//! Modo «consulta sola» (F-06): la ventana independiente abre directamente el editor SQL.
//!
//! El parser de la URL es puro y se prueba sin DOM. La URL solo lleva conexión y base: el SQL
//! nunca viaja en ella (#49); la ventana lo retira por IPC al abrirse y cada vez que la app le
//! avisa con [`QUERY_SQL_DOM_EVENT`] de que se reabrió con SQL nuevo. La pantalla monta el mismo [`QueryPanel`]
//! que la ventana principal, con un [`Workspace`] propio, para no duplicar lógica de edición,
//! ejecución ni resultados.

use leptos::prelude::*;

use crate::features::map::{PendingSql, Workspace};
use crate::features::query::{QueryPanel, QuerySessions};
use crate::features::settings::Shell;
use crate::features::tree::model::DbRef;
use crate::i18n::{t, tf};
use crate::ipc;

/// Consulta que abre una ventana independiente.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetachedQuery {
    pub connection: String,
    pub database: String,
}

/// Evento DOM con el que la app avisa de SQL nuevo para esta ventana (ver `app::query_window`).
pub const QUERY_SQL_DOM_EVENT: &str = "arka-query-sql";

/// Interpretación de `window.location.search`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetachedRoute {
    /// La ventana no es de consulta: se monta la pantalla principal.
    None,
    /// Consulta válida lista para abrir.
    Query(DetachedQuery),
    /// `detached=query` sin conexión o base: clave i18n del error.
    Invalid(&'static str),
}

/// Decodifica `%XX` sin convertir `+` en espacio: los nombres pueden contener signos más.
fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = hex_value(bytes[index + 1]);
            let low = hex_value(bytes[index + 2]);
            if let (Some(high), Some(low)) = (high, low) {
                output.push(high * 16 + low);
                index += 3;
                continue;
            }
        }
        output.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&output).into_owned()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.trim().is_empty())
}

/// Interpreta una cadena de consulta (`?detached=query&connection=…&database=…`).
///
/// Un parámetro `sql` se ignora: el SQL no se acepta por URL (#49).
pub fn parse(search: &str) -> DetachedRoute {
    let search = search.strip_prefix('?').unwrap_or(search);
    if search.is_empty() {
        return DetachedRoute::None;
    }

    let mut detached = None;
    let mut connection = None;
    let mut database = None;

    for pair in search.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        match key {
            "detached" => detached = Some(decode(value)),
            "connection" => connection = Some(decode(value)),
            "database" => database = Some(decode(value)),
            _ => {}
        }
    }

    if detached.as_deref() != Some("query") {
        return DetachedRoute::None;
    }

    let (Some(connection), Some(database)) = (non_empty(connection), non_empty(database)) else {
        return DetachedRoute::Invalid("detached.missing");
    };

    DetachedRoute::Query(DetachedQuery {
        connection,
        database,
    })
}

/// Ruta de la ventana actual, leída de `window.location.search`.
pub fn current_route() -> DetachedRoute {
    let search = web_sys::window()
        .and_then(|window| window.location().search().ok())
        .unwrap_or_default();
    parse(&search)
}

fn close_window() {
    if ipc::is_tauri() {
        wasm_bindgen_futures::spawn_local(async move {
            let _ = ipc::close_window().await;
        });
    } else if let Some(window) = web_sys::window() {
        let _ = window.close();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Status {
    Checking,
    Ready,
    Failed(String),
}

/// Pantalla completa de la ventana independiente: solo el editor y sus resultados.
#[component]
pub fn DetachedScreen(query: DetachedQuery) -> impl IntoView {
    let workspace = Workspace::new();
    provide_context(workspace);
    let shell = Shell::new();
    provide_context(shell);
    // Igual que en la ventana principal: el SQL sobrevive a cualquier remontaje del panel.
    provide_context(QuerySessions::new());

    let db = DbRef {
        connection: query.connection.clone(),
        database: query.database.clone(),
    };
    workspace.open.set(Some(db.clone()));

    // El SQL inicial y el de cada reapertura llegan por IPC, nunca por la URL (#49).
    let sql_target = db.clone();
    let take_sql = move || {
        let target = sql_target.clone();
        if !ipc::is_tauri() {
            return;
        }
        wasm_bindgen_futures::spawn_local(async move {
            if let Ok(Some(sql)) = ipc::take_query_window_sql().await {
                if !sql.trim().is_empty() {
                    workspace.editor_sql.set(Some(PendingSql {
                        connection: Some(target.connection),
                        database: Some(target.database),
                        sql,
                    }));
                }
            }
        });
    };
    take_sql();
    let reopened = window_event_listener_untyped(QUERY_SQL_DOM_EVENT, move |_| take_sql());
    on_cleanup(move || reopened.remove());

    Effect::new(move |_| {
        workspace.refresh();
        shell.reload();
    });
    Effect::new(move |_| {
        let _ = shell.settings.get();
        shell.apply_current();
    });
    Effect::new(move |_| {
        if ipc::is_tauri() {
            workspace.load_catalog(db.connection.clone());
        }
    });

    let check_connection = query.connection.clone();
    let check_database = query.database.clone();
    // `Memo`: refrescar el catálogo (cualquier DDL) recalcula, pero solo un cambio real remonta el
    // panel y con él el SQL y los resultados.
    let status = Memo::new(move |_| {
        if !workspace.loaded.get() {
            return Status::Checking;
        }
        if !ipc::is_tauri() {
            return Status::Failed(t("detached.browser").to_owned());
        }
        let connection_exists = workspace
            .targets
            .with(|targets| targets.contains_key(&check_connection));
        if !connection_exists {
            return Status::Failed(tf(
                "detached.unknown_connection",
                &[("name", &check_connection)],
            ));
        }
        let database_exists = workspace.catalogs.with(|catalogs| {
            catalogs.get(&check_connection).is_none_or(|catalog| {
                catalog
                    .databases
                    .iter()
                    .any(|database| database.name == check_database)
            })
        });
        if !database_exists {
            return Status::Failed(tf(
                "detached.unknown_database",
                &[("name", &check_database)],
            ));
        }
        Status::Ready
    });

    view! {
        <div class="detached-query">
            {move || match status.get() {
                Status::Checking => view! {
                    <div class="detached-query__status" role="status">
                        <h1>{move || t("query.title")}</h1>
                        <p>{move || t("common.loading")}</p>
                    </div>
                }
                .into_any(),
                Status::Ready => view! { <QueryPanel /> }.into_any(),
                Status::Failed(message) => view! {
                    <DetachedFailure message=message />
                }
                .into_any(),
            }}
        </div>
    }
}

/// Error de la ventana independiente con una salida clara.
#[component]
pub fn DetachedFailure(message: String) -> impl IntoView {
    view! {
        <div class="detached-query__status" role="alert">
            <h1>{move || t("query.title")}</h1>
            <p>{message}</p>
            <button type="button" class="button button--primary" on:click=move |_| close_window()>
                {move || t("detached.close")}
            </button>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_06_1_query_route_reads_connection_and_database() {
        let route = parse("?detached=query&connection=prod-1&database=shop");
        assert_eq!(
            route,
            DetachedRoute::Query(DetachedQuery {
                connection: "prod-1".to_owned(),
                database: "shop".to_owned(),
            }),
        );
    }

    /// #49: el SQL nunca se acepta por la URL, aunque alguien lo añada a mano.
    #[test]
    fn f_06_1_query_route_ignores_sql_in_the_url() {
        let route = parse("?detached=query&connection=c&database=d&sql=drop%20table%20t");
        assert_eq!(
            route,
            DetachedRoute::Query(DetachedQuery {
                connection: "c".to_owned(),
                database: "d".to_owned(),
            }),
        );
    }

    #[test]
    fn f_06_1_query_route_decodes_utf8_and_keeps_literal_plus() {
        let route = parse("detached=query&connection=c%20local&database=a%2Bb+%C3%B1");
        assert_eq!(
            route,
            DetachedRoute::Query(DetachedQuery {
                connection: "c local".to_owned(),
                database: "a+b+ñ".to_owned(),
            }),
        );
    }

    #[test]
    fn f_06_1_query_route_without_connection_or_database_is_invalid() {
        assert_eq!(
            parse("?detached=query&database=d"),
            DetachedRoute::Invalid("detached.missing"),
        );
        assert_eq!(
            parse("?detached=query&connection=c&database="),
            DetachedRoute::Invalid("detached.missing"),
        );
        assert_eq!(
            parse("?detached=query"),
            DetachedRoute::Invalid("detached.missing")
        );
    }

    #[test]
    fn f_06_1_other_windows_are_not_detached_queries() {
        assert_eq!(parse(""), DetachedRoute::None);
        assert_eq!(
            parse("?detached=preview&connection=c&database=d"),
            DetachedRoute::None
        );
        assert_eq!(parse("?connection=c&database=d"), DetachedRoute::None);
    }

    #[test]
    fn f_06_1_broken_percent_sequence_is_kept_literal() {
        let route = parse("?detached=query&connection=c%2&database=%ZZ");
        assert_eq!(
            route,
            DetachedRoute::Query(DetachedQuery {
                connection: "c%2".to_owned(),
                database: "%ZZ".to_owned(),
            }),
        );
    }
}
