// SPDX-License-Identifier: GPL-3.0-or-later

//! Dock derecho de consulta (F-06 y F-07): editor, ejecución con streaming, cancelación y grid.
//!
//! Todo el estado del panel vive aquí; la ejecución real la hace el motor por `dispatch_stream`
//! y los `RowBatch` se pintan sin esperar al resumen final.

use arka_db_contract::query::{
    CellValueDto, ColumnMetaDto, QueryStartedDto, QuerySummaryDto, RowBatchDto, StatementKindDto,
    QUERY_FAILED, QUERY_FINISHED, QUERY_ROWS, QUERY_STARTED,
};
use arka_db_contract::{ErrorDto, StreamEvent};
use leptos::prelude::*;
use wasm_bindgen_futures::spawn_local;

use super::model::{cell_class, cell_text, is_destructive, MAX_RENDERED_ROWS};
use crate::features::map::Workspace;
use crate::features::tree::model::DbRef;
use crate::ipc;

/// Estado reactivo del panel. Es `Copy` porque solo contiene signals.
#[derive(Clone, Copy)]
struct QueryState {
    sql: RwSignal<String>,
    running: RwSignal<bool>,
    cancelling: RwSignal<bool>,
    columns: RwSignal<Vec<ColumnMetaDto>>,
    rows: RwSignal<Vec<Vec<CellValueDto>>>,
    summary: RwSignal<Option<QuerySummaryDto>>,
    error: RwSignal<Option<String>>,
    request_id: RwSignal<Option<String>>,
    confirm_pending: RwSignal<bool>,
    /// Conexión cuyo catálogo quedó obsoleto tras un DDL; el panel la refresca y la limpia.
    catalog_dirty: RwSignal<Option<String>>,
}

impl QueryState {
    fn new() -> Self {
        Self {
            sql: RwSignal::new(String::new()),
            running: RwSignal::new(false),
            cancelling: RwSignal::new(false),
            columns: RwSignal::new(Vec::new()),
            rows: RwSignal::new(Vec::new()),
            summary: RwSignal::new(None),
            error: RwSignal::new(None),
            request_id: RwSignal::new(None),
            confirm_pending: RwSignal::new(false),
            catalog_dirty: RwSignal::new(None),
        }
    }

    fn reset_results(self) {
        self.columns.set(Vec::new());
        self.rows.set(Vec::new());
        self.summary.set(None);
        self.error.set(None);
        self.confirm_pending.set(false);
    }

    /// Arranca `query.execute`. Si el SQL es destructivo y no hay confirmación, solo avisa.
    fn start(self, db: DbRef, confirm: bool) {
        let sql = self.sql.get_untracked();
        if sql.trim().is_empty() || self.running.get_untracked() {
            return;
        }

        if !ipc::is_tauri() {
            self.error.set(Some(
                "La ejecución SQL solo está disponible dentro de la app Tauri.".to_owned(),
            ));
            return;
        }

        if is_destructive(&sql) && !confirm {
            self.confirm_pending.set(true);
            return;
        }

        self.reset_results();
        self.running.set(true);
        self.cancelling.set(false);

        let request_id = format!("q-{}", js_sys::Date::now() as u64);
        self.request_id.set(Some(request_id.clone()));

        let state = self;
        let connection = db.connection;
        let event_connection = connection.clone();
        spawn_local(async move {
            let result = ipc::execute_query_stream(
                request_id.clone(),
                connection,
                sql,
                None,
                confirm,
                move |event| state.on_event(event_connection.clone(), event),
            )
            .await;

            // Si el motor no cerró con un evento, el comando sí terminó: libera el panel.
            if state.request_id.get_untracked().as_deref() == Some(request_id.as_str()) {
                state.running.set(false);
                state.cancelling.set(false);
                state.request_id.set(None);
                if let Err(error) = result {
                    state.error.set(Some(error.message().to_owned()));
                }
            }
        });
    }

    fn on_event(self, connection: String, event: StreamEvent) {
        match event.kind.as_str() {
            QUERY_STARTED => {
                if let Ok(started) = serde_json::from_value::<QueryStartedDto>(event.payload) {
                    self.columns.set(started.columns);
                    self.rows.set(Vec::new());
                }
            }
            QUERY_ROWS => {
                if let Ok(batch) = serde_json::from_value::<RowBatchDto>(event.payload) {
                    self.rows.update(|rows| rows.extend(batch.rows));
                }
            }
            QUERY_FINISHED => {
                if let Ok(summary) = serde_json::from_value::<QuerySummaryDto>(event.payload) {
                    if self.columns.with(Vec::is_empty) {
                        self.columns.set(summary.columns.clone());
                    }
                    // Un DDL propio invalida el catálogo: la UI lo refresca en segundo plano.
                    if summary.kind == StatementKindDto::Ddl {
                        self.catalog_dirty.set(Some(connection));
                    }
                    self.summary.set(Some(summary));
                }
                self.running.set(false);
                self.cancelling.set(false);
                self.request_id.set(None);
            }
            QUERY_FAILED => {
                match serde_json::from_value::<ErrorDto>(event.payload) {
                    // El dominio tiene la última palabra: si detectó destructivo, se confirma aquí.
                    Ok(error) if error.code == "query.confirmation-required" => {
                        self.confirm_pending.set(true)
                    }
                    Ok(error) => self.error.set(Some(error.message)),
                    Err(_) => self.error.set(Some("La consulta falló".to_owned())),
                }
                self.running.set(false);
                self.cancelling.set(false);
                self.request_id.set(None);
            }
            _ => {}
        }
    }

    fn cancel(self) {
        if !self.running.get_untracked() || self.cancelling.get_untracked() {
            return;
        }
        let Some(request_id) = self.request_id.get_untracked() else {
            return;
        };

        self.cancelling.set(true);
        let state = self;
        spawn_local(async move {
            match ipc::cancel_query(request_id).await {
                Ok(true) => {}
                Ok(false) => {
                    // Ya había terminado; si el evento final aún no llegó, lo esperará.
                    if !state.running.get_untracked() {
                        state.cancelling.set(false);
                    }
                }
                Err(error) => {
                    state.cancelling.set(false);
                    state.error.set(Some(error.message().to_owned()));
                }
            }
        });
    }

    fn clear(self) {
        if self.running.get_untracked() {
            return;
        }
        self.reset_results();
        self.request_id.set(None);
    }
}

fn start_query(workspace: Workspace, state: QueryState, confirm: bool) {
    let Some(db) = workspace.open.get_untracked() else {
        return;
    };
    state.start(db, confirm);
}

fn status_text(state: QueryState) -> String {
    let received = state.rows.with(Vec::len);

    if state.running.get() {
        let label = if state.cancelling.get() {
            "Cancelando"
        } else {
            "Ejecutando"
        };
        return format!("{label}… · {received} filas recibidas");
    }

    if let Some(summary) = state.summary.get() {
        let mut parts = vec![format!("{} filas", summary.rows)];
        if let Some(affected) = summary.affected_rows {
            parts.push(format!("{affected} afectadas"));
        }
        parts.push(format!("{} ms", summary.duration_ms));
        if summary.cancelled {
            parts.push("Cancelada por el usuario".to_owned());
        }
        return parts.join(" · ");
    }

    if state.error.get().is_some() {
        format!("Error · {received} filas recibidas")
    } else if received > 0 {
        format!("{received} filas recibidas")
    } else {
        "Listo".to_owned()
    }
}

#[component]
pub fn QueryPanel() -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let state = QueryState::new();

    // Tras un DDL, el catálogo cacheado ya no sirve: se invalida y se vuelve a introspeccionar.
    Effect::new(move |_| {
        if let Some(connection) = state.catalog_dirty.get() {
            state.catalog_dirty.set(None);
            workspace.refresh_catalog(connection);
        }
    });

    // Al cerrar la base, no se deja una consulta huérfana consumiendo la conexión.
    on_cleanup(move || {
        if let Some(request_id) = state.request_id.get_untracked() {
            spawn_local(async move {
                let _ = ipc::cancel_query(request_id).await;
            });
        }
    });

    let db_label = Memo::new(move |_| {
        let db = workspace.open.get()?;
        let connection = workspace
            .targets
            .with(|targets| {
                targets
                    .get(&db.connection)
                    .map(|target| target.name.clone())
            })
            .unwrap_or_else(|| db.connection.clone());
        Some((db.database, connection))
    });

    view! {
        <aside class="query-panel" aria-label="Editor SQL y resultados">
            <header class="query-panel__header">
                <h2>"Consulta SQL"</h2>
                {move || db_label.get().map(|(database, connection)| {
                    let title = format!("{connection} · {database}");
                    view! {
                        <span class="query-panel__db" title=title>
                            <strong>{database}</strong>
                            <span>{connection}</span>
                        </span>
                    }
                    .into_any()
                })}
            </header>

            <div class="query-panel__editor">
                <textarea
                    class="query-editor"
                    spellcheck="false"
                    autocomplete="off"
                    rows="8"
                    aria-label="Editor de consultas SQL"
                    placeholder="SELECT * FROM …"
                    prop:value=move || state.sql.get()
                    on:input=move |event| state.sql.set(event_target_value(&event))
                    on:keydown=move |event| {
                        if event.key() == "Enter" && (event.ctrl_key() || event.meta_key()) {
                            event.prevent_default();
                            start_query(workspace, state, false);
                        } else if event.key() == "Escape" {
                            // No deja que el atajo global cierre la base al cancelar aquí.
                            event.stop_propagation();
                            if state.running.get_untracked() {
                                event.prevent_default();
                                state.cancel();
                            } else if state.confirm_pending.get_untracked() {
                                state.confirm_pending.set(false);
                            }
                        }
                    }
                ></textarea>
            </div>

            <div class="query-panel__toolbar">
                <button
                    type="button"
                    class="button button--primary"
                    disabled=move || state.running.get()
                    on:click=move |_| start_query(workspace, state, false)
                >
                    "Ejecutar"
                </button>
                <button
                    type="button"
                    class="button"
                    disabled=move || !state.running.get() || state.cancelling.get()
                    on:click=move |_| state.cancel()
                >
                    "Cancelar"
                </button>
                <button
                    type="button"
                    class="button button--ghost"
                    title="Limpiar resultados"
                    disabled=move || state.running.get()
                    on:click=move |_| state.clear()
                >
                    "Limpiar"
                </button>
                <span class="query-panel__hint">"Ctrl/Cmd + Intro · Esc cancela"</span>
            </div>

            <Show when=move || state.confirm_pending.get()>
                <div class="query-warning" role="alert">
                    <p>"Esta sentencia puede destruir datos. Revisa el SQL exacto antes de continuar."</p>
                    <div class="query-warning__actions">
                        <button
                            type="button"
                            class="button button--danger"
                            on:click=move |_| start_query(workspace, state, true)
                        >
                            "Ejecutar de todos modos"
                        </button>
                        <button
                            type="button"
                            class="button"
                            on:click=move |_| state.confirm_pending.set(false)
                        >
                            "Cancelar"
                        </button>
                    </div>
                </div>
            </Show>

            {move || state.error.get().map(|message| view! {
                <p class="query-error" role="alert">{message}</p>
            })}

            <div class="query-panel__results">
                <Show when=move || !state.columns.with(Vec::is_empty)>
                    <div class="query-grid__scroll">
                        <table class="query-grid">
                            <thead>
                                <tr>
                                    {move || state.columns.get().into_iter().map(|column| {
                                        let title = format!(
                                            "{} · {}{}",
                                            column.name,
                                            column.data_type,
                                            if column.nullable { " · nullable" } else { "" },
                                        );
                                        view! {
                                            <th scope="col" title=title>{column.name}</th>
                                        }
                                    }).collect_view()}
                                </tr>
                            </thead>
                            <tbody>
                                {move || state.rows.with(|rows| {
                                    rows.iter()
                                        .take(MAX_RENDERED_ROWS)
                                        .map(|row| view! {
                                            <tr>
                                                {row.iter().map(|cell| {
                                                    let text = cell_text(cell);
                                                    let title = text.clone();
                                                    view! {
                                                        <td class=cell_class(cell) title=title>{text}</td>
                                                    }
                                                }).collect_view()}
                                            </tr>
                                        })
                                        .collect_view()
                                })}
                            </tbody>
                        </table>
                    </div>
                </Show>

                <Show when=move || state.rows.with(|rows| rows.len() > MAX_RENDERED_ROWS)>
                    <p class="query-grid__notice">
                        {move || format!(
                            "Mostrando {MAX_RENDERED_ROWS} de {} filas",
                            state.rows.with(Vec::len),
                        )}
                    </p>
                </Show>

                <Show when=move || {
                    state.columns.with(Vec::is_empty)
                        && state.rows.with(Vec::is_empty)
                        && !state.running.get()
                        && state.summary.get().is_none()
                        && state.error.get().is_none()
                }>
                    <p class="query-empty">"Escribe una consulta y pulsa Ejecutar."</p>
                </Show>

                <Show when=move || {
                    state.columns.with(Vec::is_empty)
                        && state.summary.get().is_some_and(|summary| summary.rows == 0)
                }>
                    <p class="query-empty">"Sentencia ejecutada sin filas."</p>
                </Show>

                <div
                    class=move || {
                        let modifier = if state.running.get() {
                            " query-status--running"
                        } else if state.summary.get().is_some_and(|summary| summary.cancelled) {
                            " query-status--cancelled"
                        } else {
                            ""
                        };
                        format!("query-status{modifier}")
                    }
                    aria-live="polite"
                >
                    {move || status_text(state)}
                </div>
            </div>
        </aside>
    }
}
