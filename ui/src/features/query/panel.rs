// SPDX-License-Identifier: GPL-3.0-or-later

//! Dock derecho de consulta (F-06 y F-07): editor, ejecución con streaming, cancelación y grid.
//!
//! Todo el estado del panel vive aquí; la ejecución real la hace el motor por `dispatch_stream`
//! y los `RowBatch` se pintan sin esperar al resumen final.

use arka_db_contract::catalog::DatabaseDto;
use arka_db_contract::query::{
    CellValueDto, ColumnMetaDto, QueryPhaseDto, QueryStartedDto, QuerySummaryDto, RowBatchDto,
    StatementKindDto, QUERY_FAILED, QUERY_FINISHED, QUERY_PHASE, QUERY_ROWS, QUERY_STARTED,
};
use arka_db_contract::{ErrorDto, StreamEvent};
use leptos::prelude::*;
use wasm_bindgen_futures::spawn_local;

use super::editor::{EditorState, SqlDialect, SqlEditor};
use super::model::{
    cell_class, cell_text, execution_sql, is_destructive, unlock_confirmation, MAX_RENDERED_ROWS,
};
use super::timeline::{apply_phase, fail_running, finalize, PhaseView, QueryTimeline};
use crate::features::map::Workspace;
use crate::features::tree::model::DbRef;
use crate::ipc;

/// Estado reactivo del panel. Es `Copy` porque solo contiene signals.
#[derive(Clone, Copy)]
struct QueryState {
    sql: RwSignal<String>,
    /// Selección actual del editor, ya recortada por offsets UTF-16.
    selection: RwSignal<String>,
    has_selection: RwSignal<bool>,
    /// Ámbito de la última ejecución: `Selección` o `Consulta completa`.
    scope: RwSignal<Option<&'static str>>,
    running: RwSignal<bool>,
    cancelling: RwSignal<bool>,
    columns: RwSignal<Vec<ColumnMetaDto>>,
    rows: RwSignal<Vec<Vec<CellValueDto>>>,
    summary: RwSignal<Option<QuerySummaryDto>>,
    error: RwSignal<Option<String>>,
    request_id: RwSignal<Option<String>>,
    confirm_pending: RwSignal<bool>,
    /// Fases de la línea de tiempo (F-07.7), en orden canónico.
    phases: RwSignal<Vec<PhaseView>>,
    /// Preferencia local de plegado; se abre al iniciar cada consulta.
    timeline_open: RwSignal<bool>,
    /// `Ctrl/Cmd+Shift+Enter` ejecuta todo; se conserva al confirmar un SQL destructivo.
    pending_all: RwSignal<bool>,
    /// Conexión cuyo catálogo quedó obsoleto tras un DDL; el panel la refresca y la limpia.
    catalog_dirty: RwSignal<Option<String>>,
    /// Desbloqueo de escritura de esta sesión: diálogo, texto y error.
    unlock_open: RwSignal<bool>,
    unlock_name: RwSignal<String>,
    unlock_error: RwSignal<Option<String>>,
    /// Conexión desbloqueada desde esta UI; el banner solo se muestra en ella.
    unlocked: RwSignal<Option<String>>,
}

impl QueryState {
    fn new() -> Self {
        Self {
            sql: RwSignal::new(String::new()),
            selection: RwSignal::new(String::new()),
            has_selection: RwSignal::new(false),
            scope: RwSignal::new(None),
            running: RwSignal::new(false),
            cancelling: RwSignal::new(false),
            columns: RwSignal::new(Vec::new()),
            rows: RwSignal::new(Vec::new()),
            summary: RwSignal::new(None),
            error: RwSignal::new(None),
            request_id: RwSignal::new(None),
            confirm_pending: RwSignal::new(false),
            phases: RwSignal::new(Vec::new()),
            timeline_open: RwSignal::new(true),
            pending_all: RwSignal::new(false),
            catalog_dirty: RwSignal::new(None),
            unlock_open: RwSignal::new(false),
            unlock_name: RwSignal::new(String::new()),
            unlock_error: RwSignal::new(None),
            unlocked: RwSignal::new(None),
        }
    }

    fn reset_results(self) {
        self.columns.set(Vec::new());
        self.rows.set(Vec::new());
        self.summary.set(None);
        self.error.set(None);
        self.confirm_pending.set(false);
        self.phases.set(Vec::new());
    }

    /// Arranca `query.execute`. Si el SQL es destructivo y no hay confirmación, solo avisa.
    fn start(self, db: DbRef, confirm: bool, all: bool) {
        let whole = self.sql.get_untracked();
        let selected = self.selection.get_untracked();
        let (sql, scope) = execution_sql(&whole, &selected, all);
        let sql = sql.to_owned();
        if sql.trim().is_empty() || self.running.get_untracked() {
            return;
        }

        if !ipc::is_tauri() {
            self.error.set(Some(
                "La ejecución SQL solo está disponible dentro de la app Tauri.".to_owned(),
            ));
            return;
        }

        self.pending_all.set(all);
        if is_destructive(&sql) && !confirm {
            self.confirm_pending.set(true);
            return;
        }

        self.reset_results();
        self.scope.set(Some(scope));
        self.running.set(true);
        self.cancelling.set(false);
        self.timeline_open.set(true);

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
                    let message = error.message().to_owned();
                    state.phases.update(|phases| {
                        *phases = fail_running(phases, Some(message.clone()));
                    });
                    state.error.set(Some(message));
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
            QUERY_PHASE => {
                if let Ok(phase) = serde_json::from_value::<QueryPhaseDto>(event.payload) {
                    self.phases.update(|phases| {
                        *phases = apply_phase(phases, phase);
                    });
                }
            }
            QUERY_FINISHED => {
                if let Ok(summary) = serde_json::from_value::<QuerySummaryDto>(event.payload) {
                    // El resumen consolida las fases (F-07.7); las que falten quedan omitidas.
                    self.phases.update(|phases| {
                        *phases = finalize(phases, &summary);
                    });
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
                let message = match serde_json::from_value::<ErrorDto>(event.payload) {
                    // El dominio tiene la última palabra: si detectó destructivo, se confirma aquí.
                    Ok(error) if error.code == "query.confirmation-required" => {
                        self.confirm_pending.set(true);
                        None
                    }
                    Ok(error) => {
                        self.error.set(Some(error.message.clone()));
                        Some(error.message)
                    }
                    Err(_) => {
                        let message = "La consulta falló".to_owned();
                        self.error.set(Some(message.clone()));
                        Some(message)
                    }
                };
                if let Some(message) = message {
                    self.phases.update(|phases| {
                        *phases = fail_running(phases, Some(message));
                    });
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
        self.scope.set(None);
        self.request_id.set(None);
    }
}

fn start_query(workspace: Workspace, state: QueryState, confirm: bool, all: bool) {
    let Some(db) = workspace.open.get_untracked() else {
        return;
    };
    state.start(db, confirm, all);
}

fn status_text(state: QueryState) -> String {
    let received = state.rows.with(Vec::len);
    let scope = state
        .scope
        .get()
        .map(|scope| format!("{scope} · "))
        .unwrap_or_default();

    if state.running.get() {
        let label = if state.cancelling.get() {
            "Cancelando"
        } else {
            "Ejecutando"
        };
        return format!("{scope}{label}… · {received} filas recibidas");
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
        return format!("{scope}{}", parts.join(" · "));
    }

    if state.error.get().is_some() {
        format!("{scope}Error · {received} filas recibidas")
    } else if received > 0 {
        format!("{scope}{received} filas recibidas")
    } else if !scope.is_empty() {
        format!("{scope}Listo")
    } else {
        "Listo".to_owned()
    }
}

#[component]
pub fn QueryPanel() -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let state = QueryState::new();

    // El dialecto del editor arranca en el motor de la conexión y deja de seguirla cuando la
    // persona lo cambia: solo afecta a resaltado y autocompletado, no a la ejecución.
    let engine = Memo::new(move |_| {
        let db = workspace.open.get()?;
        workspace
            .targets
            .with(|targets| targets.get(&db.connection).map(|target| target.engine))
            .or_else(|| {
                workspace
                    .catalogs
                    .with(|catalogs| catalogs.get(&db.connection).map(|catalog| catalog.engine))
            })
    });
    let dialect = RwSignal::new(
        engine
            .get_untracked()
            .map(SqlDialect::from_engine)
            .unwrap_or_default(),
    );
    let dialect_connection = StoredValue::new(None::<String>);
    Effect::new(move |_| {
        let Some(db) = workspace.open.get() else {
            return;
        };
        let Some(engine) = engine.get() else {
            return;
        };
        if dialect_connection.with_value(|last| last.as_deref() != Some(db.connection.as_str())) {
            dialect_connection.set_value(Some(db.connection.clone()));
            dialect.set(SqlDialect::from_engine(engine));
        }
    });

    let database: Memo<Option<DatabaseDto>> = Memo::new(move |_| {
        let db = workspace.open.get()?;
        workspace.catalogs.with(|catalogs| {
            let snapshot = catalogs.get(&db.connection)?;
            snapshot
                .databases
                .iter()
                .find(|database| database.name == db.database)
                .cloned()
        })
    });

    let editor_state = EditorState::new(state.sql, state.selection, state.has_selection, dialect);
    let can_run_selection = move || {
        state.has_selection.get()
            && !state
                .selection
                .with(|selection| selection.trim().is_empty())
    };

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

    // El desbloqueo se recuerda por conexión: el banner solo se pinta en la suya. Al cambiar
    // de base se cierra el diálogo y se limpia el texto, pero no el desbloqueo ya logrado.
    Effect::new(move |_| {
        let _ = workspace.open.get();
        state.unlock_open.set(false);
        state.unlock_name.set(String::new());
        state.unlock_error.set(None);
    });

    let connection_name = Memo::new(move |_| {
        let db = workspace.open.get()?;
        workspace.targets.with(|targets| {
            targets
                .get(&db.connection)
                .map(|target| target.name.clone())
        })
    });

    // Solo las conexiones de producción (solo lectura) necesitan desbloqueo.
    let locked = move || {
        let Some(db) = workspace.open.get() else {
            return false;
        };
        let read_only = workspace.targets.with(|targets| {
            targets
                .get(&db.connection)
                .is_some_and(|target| target.read_only)
        });
        read_only && state.unlocked.get().as_deref() != Some(db.connection.as_str())
    };
    let unlocked_here = move || {
        let Some(db) = workspace.open.get() else {
            return false;
        };
        state.unlocked.get().as_deref() == Some(db.connection.as_str())
    };

    let submit_unlock = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        let Some(db) = workspace.open.get_untracked() else {
            return;
        };
        let Some(name) = workspace.targets.with_untracked(|targets| {
            targets
                .get(&db.connection)
                .map(|target| target.name.clone())
        }) else {
            return;
        };
        let input = state.unlock_name.get_untracked();
        if let Err(message) = unlock_confirmation(&name, &input) {
            state.unlock_error.set(Some(message.to_owned()));
            return;
        }
        state.unlock_error.set(None);
        let connection = db.connection;
        spawn_local(async move {
            match ipc::unlock_connection(connection.clone(), input.trim().to_owned()).await {
                Ok(()) => {
                    state.unlocked.set(Some(connection));
                    state.unlock_open.set(false);
                    state.unlock_name.set(String::new());
                }
                Err(error) => state.unlock_error.set(Some(error.message().to_owned())),
            }
        });
    };

    let valid_confirmation = move || {
        connection_name
            .get()
            .is_some_and(|name| unlock_confirmation(&name, &state.unlock_name.get()).is_ok())
    };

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

            <Show when=move || unlocked_here()>
                <p class="query-unlock-banner" role="status">
                    <span class="query-unlock-banner__icon" aria-hidden="true">"⚠"</span>
                    <span>"Escritura desbloqueada solo en esta sesión"</span>
                </p>
            </Show>

            <Show when=move || locked() && !state.unlock_open.get()>
                <div class="query-unlock">
                    <button
                        type="button"
                        class="button button--ghost query-unlock__open"
                        aria-haspopup="dialog"
                        on:click=move |_| {
                            state.unlock_error.set(None);
                            state.unlock_open.set(true);
                        }
                    >
                        "Desbloquear escritura"
                    </button>
                </div>
            </Show>

            <Show when=move || locked() && state.unlock_open.get()>
                <form class="query-unlock" on:submit=submit_unlock>
                    <label class="query-unlock__label" for="query-unlock-name">
                        {move || format!(
                            "Escribe el nombre exacto de «{}» para habilitar escrituras en esta sesión.",
                            connection_name.get().unwrap_or_default(),
                        )}
                    </label>
                    <div class="query-unlock__row">
                        <input
                            id="query-unlock-name"
                            class="field"
                            type="text"
                            autocomplete="off"
                            spellcheck="false"
                            prop:value=move || state.unlock_name.get()
                            on:input=move |event| state.unlock_name.set(event_target_value(&event))
                        />
                        <button
                            type="submit"
                            class="button button--danger"
                            disabled=move || !valid_confirmation()
                        >
                            "Desbloquear"
                        </button>
                        <button
                            type="button"
                            class="button"
                            on:click=move |_| {
                                state.unlock_open.set(false);
                                state.unlock_error.set(None);
                                state.unlock_name.set(String::new());
                            }
                        >
                            "Cancelar"
                        </button>
                    </div>
                    {move || state.unlock_error.get().map(|message| view! {
                        <p class="query-unlock__error" role="alert">{message}</p>
                    })}
                </form>
            </Show>

            <div class="query-panel__editor">
                <SqlEditor
                    state=editor_state
                    database=database
                    running=Signal::derive(move || state.running.get())
                    confirm_pending=Signal::derive(move || state.confirm_pending.get())
                    on_run=Callback::new(move |all: bool| {
                        start_query(workspace, state, false, all)
                    })
                    on_cancel=Callback::new(move |_: ()| state.cancel())
                    on_clear_confirmation=Callback::new(move |_: ()| {
                        state.confirm_pending.set(false)
                    })
                />
            </div>

            <div class="query-panel__toolbar">
                <button
                    type="button"
                    class="button button--primary"
                    disabled=move || state.running.get()
                    on:click=move |_| start_query(workspace, state, false, false)
                >
                    {move || {
                        if can_run_selection() {
                            "Ejecutar selección"
                        } else {
                            "Ejecutar"
                        }
                    }}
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
                <span class="query-panel__hint">
                    "Ctrl/Cmd + Intro ejecuta · Ctrl/Cmd + Mayús + Intro todo · Esc cancela"
                </span>
            </div>

            <QueryTimeline
                phases=Signal::derive(move || state.phases.get())
                total_ms=Signal::derive(move || {
                    state.summary.get().map(|summary| summary.duration_ms)
                })
                open=state.timeline_open
            />

            <Show when=move || state.confirm_pending.get()>
                <div class="query-warning" role="alert">
                    <p>"Esta sentencia puede destruir datos. Revisa el SQL exacto antes de continuar."</p>
                    <div class="query-warning__actions">
                        <button
                            type="button"
                            class="button button--danger"
                            on:click=move |_| {
                                let all = state.pending_all.get_untracked();
                                start_query(workspace, state, true, all);
                            }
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
