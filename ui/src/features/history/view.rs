// SPDX-License-Identifier: GPL-3.0-or-later

//! Diálogo de historial, consultas guardadas y auditoría (F-11.1/F-11.2/F-11.3).
//!
//! Pinta lo que devuelve el contrato y pide por IPC. El SQL que muestra el historial y la
//! auditoría ya llega redactado; «Abrir en el editor» solo deja el texto pendiente y nunca
//! ejecuta la consulta. Las operaciones destructivas piden confirmación explícita.

use std::collections::BTreeMap;

use arka_db_contract::history::{AuditPageDto, HistoryPageDto, SavedQueryDto};
use leptos::html::{Button, Div, Input};
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::{spawn_local, JsFuture};

use super::model::{
    clamp_page, filter_audit, filter_history, filter_saved, format_count, format_duration,
    format_timestamp, history_state_class, history_state_label, history_state_symbol, next_page,
    outcome_class, outcome_label, outcome_symbol, page_offset, page_summary, parse_tags,
    previous_page, risk_class, risk_counts, risk_label, risk_summary, risk_symbol, saveable_sql,
    statement_kind_label, truncate_chars, validate_saved_query, GAP, PAGE_SIZE,
};
use crate::features::map::Workspace;
use crate::i18n::{t, tf};
use crate::ipc;

/// Pestañas del diálogo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HistoryTab {
    History,
    Saved,
    Audit,
}

impl HistoryTab {
    const ALL: [HistoryTab; 3] = [HistoryTab::History, HistoryTab::Saved, HistoryTab::Audit];

    fn label_key(self) -> &'static str {
        match self {
            HistoryTab::History => "history.tab.history",
            HistoryTab::Saved => "history.tab.saved",
            HistoryTab::Audit => "history.tab.audit",
        }
    }

    fn id(self) -> &'static str {
        match self {
            HistoryTab::History => "history-tab-history",
            HistoryTab::Saved => "history-tab-saved",
            HistoryTab::Audit => "history-tab-audit",
        }
    }
}

/// Señales del diálogo. Es `Copy`, así que puede viajar por closures y tareas asíncronas.
#[derive(Clone, Copy)]
struct HistoryRuntime {
    tab: RwSignal<HistoryTab>,
    connection: RwSignal<Option<String>>,
    text: RwSignal<String>,
    page: RwSignal<u32>,
    history: RwSignal<Option<HistoryPageDto>>,
    history_error: RwSignal<Option<String>>,
    history_loading: RwSignal<bool>,
    history_seq: RwSignal<u64>,
    saved: RwSignal<Option<Vec<SavedQueryDto>>>,
    saved_error: RwSignal<Option<String>>,
    saved_loading: RwSignal<bool>,
    saved_seq: RwSignal<u64>,
    audit: RwSignal<Option<AuditPageDto>>,
    audit_error: RwSignal<Option<String>>,
    audit_loading: RwSignal<bool>,
    audit_seq: RwSignal<u64>,
    notice: RwSignal<Option<String>>,
    clear_busy: RwSignal<bool>,
    confirm_clear: RwSignal<bool>,
    confirm_delete: RwSignal<Option<String>>,
    save_open: RwSignal<bool>,
    save_sql: RwSignal<String>,
    save_connection: RwSignal<Option<String>>,
    save_name: RwSignal<String>,
    save_folder: RwSignal<String>,
    save_tags: RwSignal<String>,
    save_error: RwSignal<Option<String>>,
    save_busy: RwSignal<bool>,
}

impl HistoryRuntime {
    fn new(connection: Option<String>) -> Self {
        Self {
            tab: RwSignal::new(HistoryTab::History),
            connection: RwSignal::new(connection),
            text: RwSignal::new(String::new()),
            page: RwSignal::new(0),
            history: RwSignal::new(None),
            history_error: RwSignal::new(None),
            history_loading: RwSignal::new(false),
            history_seq: RwSignal::new(0),
            saved: RwSignal::new(None),
            saved_error: RwSignal::new(None),
            saved_loading: RwSignal::new(false),
            saved_seq: RwSignal::new(0),
            audit: RwSignal::new(None),
            audit_error: RwSignal::new(None),
            audit_loading: RwSignal::new(false),
            audit_seq: RwSignal::new(0),
            notice: RwSignal::new(None),
            clear_busy: RwSignal::new(false),
            confirm_clear: RwSignal::new(false),
            confirm_delete: RwSignal::new(None),
            save_open: RwSignal::new(false),
            save_sql: RwSignal::new(String::new()),
            save_connection: RwSignal::new(None),
            save_name: RwSignal::new(String::new()),
            save_folder: RwSignal::new(String::new()),
            save_tags: RwSignal::new(String::new()),
            save_error: RwSignal::new(None),
            save_busy: RwSignal::new(false),
        }
    }

    fn load_history(self) {
        if !ipc::is_tauri() {
            self.history_error.set(Some(
                "El historial solo está disponible dentro de la app Tauri.".to_owned(),
            ));
            self.history_loading.set(false);
            return;
        }
        let sequence = self.history_seq.get_untracked().wrapping_add(1);
        self.history_seq.set(sequence);
        self.history_loading.set(true);
        let connection = self.connection.get_untracked();
        let page_index = self.page.get_untracked();
        spawn_local(async move {
            let result = ipc::list_history(connection, PAGE_SIZE, page_offset(page_index)).await;
            if self.history_seq.get_untracked() != sequence {
                return;
            }
            match result {
                Ok(next) => {
                    let clamped = clamp_page(page_index, next.total);
                    if clamped != page_index {
                        self.history_error.set(None);
                        self.page.set(clamped);
                    } else {
                        self.history.set(Some(next));
                        self.history_error.set(None);
                    }
                }
                Err(error) => {
                    self.history.set(None);
                    self.history_error.set(Some(error.message().to_owned()));
                }
            }
            self.history_loading.set(false);
        });
    }

    fn load_saved(self) {
        if !ipc::is_tauri() {
            self.saved_error.set(Some(
                "Las consultas guardadas solo están disponibles dentro de la app Tauri.".to_owned(),
            ));
            self.saved_loading.set(false);
            return;
        }
        let sequence = self.saved_seq.get_untracked().wrapping_add(1);
        self.saved_seq.set(sequence);
        self.saved_loading.set(true);
        let connection = self.connection.get_untracked();
        spawn_local(async move {
            let result = ipc::list_saved_queries(connection).await;
            if self.saved_seq.get_untracked() != sequence {
                return;
            }
            match result {
                Ok(list) => {
                    self.saved.set(Some(list));
                    self.saved_error.set(None);
                }
                Err(error) => {
                    self.saved.set(None);
                    self.saved_error.set(Some(error.message().to_owned()));
                }
            }
            self.saved_loading.set(false);
        });
    }

    fn load_audit(self) {
        if !ipc::is_tauri() {
            self.audit_error.set(Some(
                "La auditoría solo está disponible dentro de la app Tauri.".to_owned(),
            ));
            self.audit_loading.set(false);
            return;
        }
        let sequence = self.audit_seq.get_untracked().wrapping_add(1);
        self.audit_seq.set(sequence);
        self.audit_loading.set(true);
        let connection = self.connection.get_untracked();
        let page_index = self.page.get_untracked();
        spawn_local(async move {
            let result = ipc::list_audit(connection, PAGE_SIZE, page_offset(page_index)).await;
            if self.audit_seq.get_untracked() != sequence {
                return;
            }
            match result {
                Ok(next) => {
                    let clamped = clamp_page(page_index, next.total);
                    if clamped != page_index {
                        self.audit_error.set(None);
                        self.page.set(clamped);
                    } else {
                        self.audit.set(Some(next));
                        self.audit_error.set(None);
                    }
                }
                Err(error) => {
                    self.audit.set(None);
                    self.audit_error.set(Some(error.message().to_owned()));
                }
            }
            self.audit_loading.set(false);
        });
    }

    fn clear_history(self) {
        if self.clear_busy.get_untracked() {
            return;
        }
        if !ipc::is_tauri() {
            self.notice.set(Some(
                "Solo se puede limpiar el historial dentro de la app Tauri.".to_owned(),
            ));
            return;
        }
        let connection = self.connection.get_untracked();
        let connection_name = connection.clone();
        self.clear_busy.set(true);
        spawn_local(async move {
            match ipc::clear_history(connection).await {
                Ok(()) => {
                    self.confirm_clear.set(false);
                    self.clear_busy.set(false);
                    self.notice.set(Some(match connection_name {
                        Some(connection) => format!("Historial de «{connection}» limpiado."),
                        None => "Historial completo limpiado.".to_owned(),
                    }));
                    if self.page.get_untracked() == 0 {
                        self.load_history();
                    } else {
                        self.page.set(0);
                    }
                }
                Err(error) => {
                    self.clear_busy.set(false);
                    self.notice
                        .set(Some(format!("No se pudo limpiar: {}", error.message())));
                }
            }
        });
    }

    fn delete_saved(self, id: String) {
        if !ipc::is_tauri() {
            self.notice.set(Some(
                "Solo se pueden borrar consultas guardadas dentro de la app Tauri.".to_owned(),
            ));
            return;
        }
        spawn_local(async move {
            match ipc::delete_saved_query(id).await {
                Ok(()) => {
                    self.confirm_delete.set(None);
                    self.notice
                        .set(Some("Consulta guardada borrada.".to_owned()));
                    self.load_saved();
                }
                Err(error) => {
                    self.notice
                        .set(Some(format!("No se pudo borrar: {}", error.message())));
                }
            }
        });
    }

    fn save_query(self) {
        if self.save_busy.get_untracked() {
            return;
        }
        let sql = self.save_sql.get_untracked();
        let name = match validate_saved_query(&self.save_name.get_untracked(), &sql) {
            Ok(name) => name,
            Err(problem) => {
                self.save_error.set(Some(problem));
                return;
            }
        };
        if !ipc::is_tauri() {
            self.save_error.set(Some(
                "Guardar consultas solo está disponible dentro de la app Tauri.".to_owned(),
            ));
            return;
        }
        let folder = self.save_folder.get_untracked().trim().to_owned();
        let tags = parse_tags(&self.save_tags.get_untracked());
        let connection = self.save_connection.get_untracked();
        self.save_error.set(None);
        self.save_busy.set(true);
        spawn_local(async move {
            match ipc::save_query(
                name,
                (!folder.is_empty()).then_some(folder),
                connection,
                sql,
                tags,
            )
            .await
            {
                Ok(_) => {
                    self.save_busy.set(false);
                    self.save_open.set(false);
                    self.save_error.set(None);
                    self.notice.set(Some("Consulta guardada.".to_owned()));
                    self.load_saved();
                }
                Err(error) => {
                    self.save_busy.set(false);
                    self.save_error.set(Some(error.message().to_owned()));
                }
            }
        });
    }
}

fn copy_text(runtime: HistoryRuntime, text: &str) {
    let Some(window) = web_sys::window() else {
        runtime
            .notice
            .set(Some("No se pudo acceder al portapapeles.".to_owned()));
        return;
    };
    let promise = window.navigator().clipboard().write_text(text);
    spawn_local(async move {
        match JsFuture::from(promise).await {
            Ok(_) => runtime
                .notice
                .set(Some("Consulta copiada al portapapeles.".to_owned())),
            Err(_) => runtime
                .notice
                .set(Some("No se pudo copiar al portapapeles.".to_owned())),
        }
    });
}

fn open_in_editor(workspace: Workspace, runtime: HistoryRuntime, sql: String) {
    if sql.trim().is_empty() {
        return;
    }
    workspace.editor_sql.set(Some(sql));
    if workspace.open.get_untracked().is_some() {
        workspace.history_open.set(false);
    } else {
        runtime.notice.set(Some(
            "El SQL quedará pendiente en el editor hasta que abras una base.".to_owned(),
        ));
    }
}

fn open_save_form(runtime: HistoryRuntime, sql: String, connection: Option<String>) {
    runtime.save_sql.set(sql);
    runtime.save_connection.set(connection);
    runtime.save_name.set(String::new());
    runtime.save_folder.set(String::new());
    runtime.save_tags.set(String::new());
    runtime.save_error.set(None);
    runtime.save_open.set(true);
}

fn connection_name(workspace: Workspace, connection: &str) -> String {
    workspace
        .targets
        .with(|targets| targets.get(connection).map(|target| target.name.clone()))
        .or_else(|| {
            workspace.map.with(|map| {
                map.as_ref()?
                    .servers
                    .iter()
                    .find(|server| server.id == connection)
                    .map(|server| server.name.clone())
            })
        })
        .unwrap_or_else(|| connection.to_owned())
}

/// Conexiones conocidas más las que aparecen en los datos cargados, ordenadas por nombre.
fn connection_options(workspace: Workspace, runtime: HistoryRuntime) -> Vec<(String, String)> {
    let mut options: BTreeMap<String, String> = BTreeMap::new();
    workspace.targets.with(|targets| {
        for target in targets.values() {
            options.insert(target.id.clone(), target.name.clone());
        }
    });
    workspace.map.with(|map| {
        if let Some(map) = map {
            for server in &map.servers {
                options
                    .entry(server.id.clone())
                    .or_insert_with(|| server.name.clone());
            }
        }
    });
    if let Some(page) = runtime.history.get() {
        for entry in page.items {
            options
                .entry(entry.connection.clone())
                .or_insert_with(|| entry.connection);
        }
    }
    if let Some(saved) = runtime.saved.get() {
        for entry in saved {
            if let Some(connection) = entry.connection {
                options
                    .entry(connection.clone())
                    .or_insert_with(|| connection);
            }
        }
    }
    if let Some(page) = runtime.audit.get() {
        for entry in page.items {
            if let Some(connection) = entry.connection {
                options
                    .entry(connection.clone())
                    .or_insert_with(|| connection);
            }
        }
    }
    options.into_iter().collect()
}

#[component]
pub fn HistoryDialog() -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let initial_connection = workspace.open.get_untracked().map(|db| db.connection);
    let runtime = HistoryRuntime::new(initial_connection);
    let dialog_ref = NodeRef::<Div>::new();
    let save_name_ref = NodeRef::<Input>::new();
    let history_tab_ref = NodeRef::<Button>::new();
    let saved_tab_ref = NodeRef::<Button>::new();
    let audit_tab_ref = NodeRef::<Button>::new();

    let close = move || workspace.history_open.set(false);

    // Foco inicial en el diálogo; `Esc` cierra el formulario de guardado o el diálogo.
    Effect::new(move |_| {
        request_animation_frame(move || {
            if let Some(dialog) = dialog_ref.get_untracked() {
                let _ = dialog.focus();
            }
        });
    });
    let escape = window_event_listener(leptos::ev::keydown, move |event| {
        if event.key() == "Escape" {
            // El diálogo es dueño de `Esc`: el ERD no debe abandonar la base (#65).
            event.prevent_default();
            event.stop_immediate_propagation();
            if runtime.save_open.get_untracked() {
                runtime.save_open.set(false);
                runtime.save_error.set(None);
            } else {
                close();
            }
        }
    });
    on_cleanup(move || escape.remove());

    // El formulario de guardado recibe el foco al abrirse.
    Effect::new(move |_| {
        if runtime.save_open.get() {
            request_animation_frame(move || {
                if let Some(input) = save_name_ref.get_untracked() {
                    let _ = input.focus();
                }
            });
        }
    });

    // Cada pestaña pide su primera página al entrar y al cambiar conexión o página.
    Effect::new(move |_| {
        if runtime.tab.get() != HistoryTab::History {
            return;
        }
        let _ = runtime.connection.get();
        let _ = runtime.page.get();
        runtime.load_history();
    });
    Effect::new(move |_| {
        if runtime.tab.get() != HistoryTab::Saved {
            return;
        }
        let _ = runtime.connection.get();
        runtime.load_saved();
    });
    Effect::new(move |_| {
        if runtime.tab.get() != HistoryTab::Audit {
            return;
        }
        let _ = runtime.connection.get();
        let _ = runtime.page.get();
        runtime.load_audit();
    });

    let connection_options = Memo::new(move |_| connection_options(workspace, runtime));

    let tab_keys = move |event: leptos::ev::KeyboardEvent| {
        let current = runtime.tab.get_untracked();
        let index = HistoryTab::ALL
            .iter()
            .position(|tab| *tab == current)
            .unwrap_or(0);
        let last = HistoryTab::ALL.len() - 1;
        let next = match event.key().as_str() {
            "ArrowRight" | "ArrowDown" => HistoryTab::ALL[(index + 1) % HistoryTab::ALL.len()],
            "ArrowLeft" | "ArrowUp" => HistoryTab::ALL[(index + last) % HistoryTab::ALL.len()],
            "Home" => HistoryTab::ALL[0],
            "End" => HistoryTab::ALL[last],
            _ => return,
        };
        event.prevent_default();
        runtime.tab.set(next);
        request_animation_frame(move || {
            let Some(document) = web_sys::window().and_then(|window| window.document()) else {
                return;
            };
            if let Some(element) = document.get_element_by_id(next.id()) {
                if let Ok(element) = element.dyn_into::<web_sys::HtmlElement>() {
                    let _ = element.focus();
                }
            }
        });
    };

    let connection_select = move || {
        let all_selected = runtime.connection.get().is_none();
        view! {
            <label class="history-filter">
                <span class="history-filter__label">"Conexión"</span>
                <select
                    class="field history-filter__select"
                    prop:value=move || runtime.connection.get().unwrap_or_default()
                    on:change=move |event| {
                        let value = event_target_value(&event);
                        runtime.page.set(0);
                        runtime.connection.set((!value.is_empty()).then_some(value));
                    }
                >
                    <option value="" selected=all_selected>{move || t("history.all_connections")}</option>
                    {move || {
                        connection_options
                            .get()
                            .into_iter()
                            .map(|(id, name)| view! {
                                <option value=id.clone()>{name}</option>
                            })
                            .collect_view()
                    }}
                </select>
            </label>
        }
    };

    let text_filter = move |label_key: &'static str, placeholder_key: &'static str| {
        view! {
            <label class="history-filter history-filter--search">
                <span class="history-filter__label">{move || t(label_key)}</span>
                <input
                    class="field"
                    type="search"
                    autocomplete="off"
                    placeholder=move || t(placeholder_key)
                    prop:value=move || runtime.text.get()
                    on:input=move |event| runtime.text.set(event_target_value(&event))
                />
            </label>
        }
    };

    let pager = move |total: u64, page_index: u32| {
        let previous = previous_page(page_index);
        let next = next_page(page_index, total);
        view! {
            <div class="history-pagination">
                <span class="history-pagination__summary arka-mono">
                    {page_summary(page_index, total)}
                </span>
                <div class="history-pager">
                    <button
                        type="button"
                        class="button button--ghost"
                        disabled=previous.is_none()
                        on:click=move |_| {
                            if let Some(previous) = previous {
                                runtime.page.set(previous);
                            }
                        }
                    >
                        {move || t("common.previous")}
                    </button>
                    <button
                        type="button"
                        class="button button--ghost"
                        disabled=next.is_none()
                        on:click=move |_| {
                            if let Some(next) = next {
                                runtime.page.set(next);
                            }
                        }
                    >
                        {move || t("common.next")}
                    </button>
                </div>
            </div>
        }
    };

    let history_panel = move || {
        let toolbar = view! {
            <div class="history-toolbar">
                {connection_select()}
                {text_filter(
                    "history.filter_page",
                    "history.filter_placeholder",
                )}
                <span class="history-toolbar__status" role="status" aria-live="polite">
                    {move || {
                        if runtime.history_loading.get() {
                            t("common.refreshing").to_owned()
                        } else {
                            String::new()
                        }
                    }}
                </span>
                <button
                    type="button"
                    class="button button--ghost"
                    on:click=move |_| runtime.load_history()
                >
                    {move || t("common.refresh")}
                </button>
            </div>
        };

        if let Some(message) = runtime.history_error.get() {
            return view! {
                <div class="history-panel">
                    {toolbar}
                    <div class="history-error" role="alert" aria-live="assertive">
                        <strong>{move || t("history.unavailable")}</strong>
                        <span>{message}</span>
                        <button
                            type="button"
                            class="button button--ghost"
                            on:click=move |_| runtime.load_history()
                        >
                            {move || t("common.retry")}
                        </button>
                    </div>
                </div>
            }
            .into_any();
        }
        if runtime.history_loading.get() && runtime.history.get().is_none() {
            return view! {
                <div class="history-panel">
                    {toolbar}
                    <p class="history-empty" role="status">{move || t("history.loading")}</p>
                </div>
            }
            .into_any();
        }
        let Some(page) = runtime.history.get() else {
            return view! {
                <div class="history-panel">
                    {toolbar}
                    <p class="history-empty">{move || t("history.no_data")}</p>
                </div>
            }
            .into_any();
        };

        let total = page.total;
        let page_index = runtime.page.get_untracked();
        let page_has_items = !page.items.is_empty();
        let entries = filter_history(&page.items, &runtime.text.get());
        let scope = match runtime.connection.get() {
            Some(connection) => tf(
                "history.scope_connection",
                &[("name", &connection_name(workspace, &connection))],
            ),
            None => t("history.scope_all").to_owned(),
        };
        let empty = if !page_has_items {
            t("history.empty").to_owned()
        } else {
            t("history.filter_empty").to_owned()
        };

        let table = if entries.is_empty() {
            view! { <p class="history-empty" role="status">{empty}</p> }.into_any()
        } else {
            view! {
                <div class="history-table__scroll">
                    <table class="history-table">
                        <thead>
                            <tr>
                                <th scope="col">"Fecha"</th>
                                <th scope="col">"Conexión"</th>
                                <th scope="col">"SQL (redactado)"</th>
                                <th scope="col">"Duración"</th>
                                <th scope="col">"Filas"</th>
                                <th scope="col">"Estado"</th>
                                <th scope="col">"Tipo"</th>
                                <th scope="col"><span class="arka-sr-only">"Acciones"</span></th>
                            </tr>
                        </thead>
                        <tbody>
                            {entries
                                .into_iter()
                                .map(|entry| {
                                    let full = entry.sql_redacted.clone();
                                    let short = truncate_chars(&full, 90);
                                    let connection = connection_name(workspace, &entry.connection);
                                    let error = entry.error.clone().unwrap_or_default();
                                    let open_sql = entry.sql_redacted.clone();
                                    let save_sql = entry.sql_redacted.clone();
                                    let save_connection = Some(entry.connection.clone());
                                    let open_label = format!(
                                        "Abrir en el editor: {}",
                                        truncate_chars(&full, 40)
                                    );
                                    let save_label = format!(
                                        "Guardar como consulta: {}",
                                        truncate_chars(&full, 40)
                                    );
                                    let state_class = history_state_class(entry.state);
                                    let state_label = history_state_label(entry.state);
                                    let state_symbol = history_state_symbol(entry.state);
                                    let kind = statement_kind_label(entry.kind);
                                    view! {
                                        <tr>
                                            <td class="arka-mono">
                                                {format_timestamp(entry.started_at_unix_ms)}
                                            </td>
                                            <td class="history-table__connection" title=entry.connection.clone()>
                                                {connection}
                                            </td>
                                            <td class="history-table__sql" title=full>
                                                <code>{short}</code>
                                            </td>
                                            <td class="arka-mono">
                                                {format_duration(entry.duration_ms)}
                                            </td>
                                            <td class="arka-mono">{format_count(entry.rows)}</td>
                                            <td>
                                                <span class=format!("history-state {state_class}") title=error>
                                                    <span aria-hidden="true">{state_symbol}</span>
                                                    {state_label}
                                                </span>
                                            </td>
                                            <td class="history-table__kind">{kind}</td>
                                            <td class="history-table__actions">
                                                <button
                                                    type="button"
                                                    class="button button--ghost"
                                                    aria-label=open_label
                                                    on:click=move |_| open_in_editor(workspace, runtime, open_sql.clone())
                                                >
                                                    "Abrir"
                                                </button>
                                                <button
                                                    type="button"
                                                    class="button button--ghost"
                                                    aria-label=save_label
                                                    on:click=move |_| open_save_form(
                                                        runtime,
                                                        save_sql.clone(),
                                                        save_connection.clone(),
                                                    )
                                                >
                                                    "Guardar…"
                                                </button>
                                            </td>
                                        </tr>
                                    }
                                })
                                .collect_view()}
                        </tbody>
                    </table>
                </div>
            }
            .into_any()
        };

        view! {
            <div class="history-panel">
                {toolbar}
                {table}
                <div class="history-footer">
                    {pager(total, page_index)}
                    {move || {
                        if runtime.confirm_clear.get() {
                            view! {
                                <div class="history-confirm" role="alert">
                                    <span>
                                        {tf("history.clear_confirm", &[("scope", &scope)])}
                                    </span>
                                    <button
                                        type="button"
                                        class="button button--danger"
                                        disabled=move || runtime.clear_busy.get()
                                        on:click=move |_| runtime.clear_history()
                                    >
                                        {move || if runtime.clear_busy.get() {
                                            t("history.clearing")
                                        } else {
                                            t("history.clear_yes")
                                        }}
                                    </button>
                                    <button
                                        type="button"
                                        class="button button--ghost"
                                        on:click=move |_| runtime.confirm_clear.set(false)
                                    >
                                        {move || t("common.cancel")}
                                    </button>
                                </div>
                            }
                            .into_any()
                        } else {
                            view! {
                                <button
                                    type="button"
                                    class="button button--ghost history-danger-button"
                                    disabled=!page_has_items
                                    on:click=move |_| runtime.confirm_clear.set(true)
                                >
                                    "Limpiar historial"
                                </button>
                            }
                            .into_any()
                        }
                    }}
                </div>
            </div>
        }
        .into_any()
    };

    let saved_panel = move || {
        let current_sql = move || workspace.current_sql.with(|sql| saveable_sql(sql));
        let has_current = move || current_sql().is_some();
        let toolbar = view! {
            <div class="history-toolbar">
                {connection_select()}
                {text_filter("history.filter", "history.saved_filter_placeholder")}
                <span class="history-toolbar__status" role="status" aria-live="polite">
                    {move || {
                        if runtime.saved_loading.get() {
                            "Actualizando…".to_owned()
                        } else {
                            String::new()
                        }
                    }}
                </span>
                <button
                    type="button"
                    class="button button--primary"
                    disabled=move || !has_current()
                    title=move || {
                        if has_current() {
                            "Guarda el SQL que hay ahora en el editor"
                        } else {
                            "Abre una base y escribe SQL para guardarlo"
                        }
                    }
                    on:click=move |_| {
                        if let Some(sql) = current_sql() {
                            open_save_form(
                                runtime,
                                sql,
                                workspace.open.get_untracked().map(|db| db.connection),
                            );
                        }
                    }
                >
                    "Guardar consulta actual"
                </button>
                <button
                    type="button"
                    class="button button--ghost"
                    on:click=move |_| runtime.load_saved()
                >
                    "Actualizar"
                </button>
            </div>
        };

        if let Some(message) = runtime.saved_error.get() {
            return view! {
                <div class="history-panel">
                    {toolbar}
                    <div class="history-error" role="alert" aria-live="assertive">
                        <strong>"Consultas guardadas no disponibles"</strong>
                        <span>{message}</span>
                        <button
                            type="button"
                            class="button button--ghost"
                            on:click=move |_| runtime.load_saved()
                        >
                            "Reintentar"
                        </button>
                    </div>
                </div>
            }
            .into_any();
        }
        if runtime.saved_loading.get() && runtime.saved.get().is_none() {
            return view! {
                <div class="history-panel">
                    {toolbar}
                    <p class="history-empty" role="status">"Cargando consultas guardadas…"</p>
                </div>
            }
            .into_any();
        }
        let Some(list) = runtime.saved.get() else {
            return view! {
                <div class="history-panel">
                    {toolbar}
                    <p class="history-empty">"Sin datos de consultas guardadas."</p>
                </div>
            }
            .into_any();
        };

        let entries = filter_saved(&list, &runtime.text.get());
        let empty = if list.is_empty() {
            "Aún no has guardado consultas. Usa «Guardar…» en el historial o guarda el SQL actual."
                .to_owned()
        } else {
            "Ninguna consulta guardada coincide con el filtro.".to_owned()
        };

        let table = if entries.is_empty() {
            view! { <p class="history-empty" role="status">{empty}</p> }.into_any()
        } else {
            view! {
                <div class="history-table__scroll">
                    <table class="history-table">
                        <thead>
                            <tr>
                                <th scope="col">"Nombre"</th>
                                <th scope="col">"Carpeta"</th>
                                <th scope="col">"Conexión"</th>
                                <th scope="col">"Actualizada"</th>
                                <th scope="col">"Etiquetas"</th>
                                <th scope="col"><span class="arka-sr-only">"Acciones"</span></th>
                            </tr>
                        </thead>
                        <tbody>
                            {entries
                                .into_iter()
                                .map(|entry| {
                                    let open_sql = entry.sql.clone();
                                    let copy_sql = entry.sql.clone();
                                    let delete_id = entry.id.clone();
                                    let confirm_id = entry.id.clone();
                                    let is_confirming = runtime
                                        .confirm_delete
                                        .get()
                                        .as_deref()
                                        .is_some_and(|id| id == entry.id);
                                    let folder = entry.folder.clone().unwrap_or_else(|| GAP.to_owned());
                                    let connection = entry
                                        .connection
                                        .as_deref()
                                        .map(|connection| connection_name(workspace, connection))
                                        .unwrap_or_else(|| "Sin conexión".to_owned());
                                    let tags = entry.tags.clone();
                                    let title = format!(
                                        "Creada: {}",
                                        format_timestamp(entry.created_at_unix_ms)
                                    );
                                    let open_label = format!("Abrir en el editor: {}", entry.name);
                                    let copy_label = format!("Copiar la consulta: {}", entry.name);
                                    let delete_label = format!("Borrar la consulta: {}", entry.name);
                                    view! {
                                        <tr>
                                            <td class="history-table__name" title=title>{entry.name}</td>
                                            <td>{folder}</td>
                                            <td class="history-table__connection">{connection}</td>
                                            <td class="arka-mono">
                                                {format_timestamp(entry.updated_at_unix_ms)}
                                            </td>
                                            <td>
                                                {if tags.is_empty() {
                                                    view! { <span class="history-tag history-tag--empty">{GAP}</span> }.into_any()
                                                } else {
                                                    view! {
                                                        <span class="history-tags">
                                                            {tags.into_iter().map(|tag| view! {
                                                                <span class="history-tag">{tag}</span>
                                                            }).collect_view()}
                                                        </span>
                                                    }.into_any()
                                                }}
                                            </td>
                                            <td class="history-table__actions">
                                                {if is_confirming {
                                                    view! {
                                                        <span class="history-confirm__text">"¿Borrar?"</span>
                                                        <button
                                                            type="button"
                                                            class="button button--danger"
                                                            on:click=move |_| runtime.delete_saved(delete_id.clone())
                                                        >
                                                            "Sí, borrar"
                                                        </button>
                                                        <button
                                                            type="button"
                                                            class="button button--ghost"
                                                            on:click=move |_| runtime.confirm_delete.set(None)
                                                        >
                                                            "Cancelar"
                                                        </button>
                                                    }.into_any()
                                                } else {
                                                    view! {
                                                        <button
                                                            type="button"
                                                            class="button button--ghost"
                                                            aria-label=open_label
                                                            on:click=move |_| open_in_editor(workspace, runtime, open_sql.clone())
                                                        >
                                                            "Abrir"
                                                        </button>
                                                        <button
                                                            type="button"
                                                            class="button button--ghost"
                                                            aria-label=copy_label
                                                            on:click=move |_| copy_text(runtime, &copy_sql)
                                                        >
                                                            "Copiar"
                                                        </button>
                                                        <button
                                                            type="button"
                                                            class="button button--ghost history-danger-button"
                                                            aria-label=delete_label
                                                            on:click=move |_| runtime.confirm_delete.set(Some(confirm_id.clone()))
                                                        >
                                                            "Borrar"
                                                        </button>
                                                    }.into_any()
                                                }}
                                            </td>
                                        </tr>
                                    }
                                })
                                .collect_view()}
                        </tbody>
                    </table>
                </div>
            }
            .into_any()
        };

        view! {
            <div class="history-panel">
                {toolbar}
                {table}
            </div>
        }
        .into_any()
    };

    let audit_panel = move || {
        let toolbar = view! {
            <div class="history-toolbar">
                {connection_select()}
                {text_filter("history.filter_page", "history.audit_filter_placeholder")}
                <span class="history-toolbar__status" role="status" aria-live="polite">
                    {move || {
                        if runtime.audit_loading.get() {
                            "Actualizando…".to_owned()
                        } else {
                            String::new()
                        }
                    }}
                </span>
                <button
                    type="button"
                    class="button button--ghost"
                    on:click=move |_| runtime.load_audit()
                >
                    "Actualizar"
                </button>
            </div>
        };

        if let Some(message) = runtime.audit_error.get() {
            return view! {
                <div class="history-panel">
                    {toolbar}
                    <div class="history-error" role="alert" aria-live="assertive">
                        <strong>"Auditoría no disponible"</strong>
                        <span>{message}</span>
                        <button
                            type="button"
                            class="button button--ghost"
                            on:click=move |_| runtime.load_audit()
                        >
                            "Reintentar"
                        </button>
                    </div>
                </div>
            }
            .into_any();
        }
        if runtime.audit_loading.get() && runtime.audit.get().is_none() {
            return view! {
                <div class="history-panel">
                    {toolbar}
                    <p class="history-empty" role="status">"Cargando auditoría…"</p>
                </div>
            }
            .into_any();
        }
        let Some(page) = runtime.audit.get() else {
            return view! {
                <div class="history-panel">
                    {toolbar}
                    <p class="history-empty">"Sin datos de auditoría."</p>
                </div>
            }
            .into_any();
        };

        let total = page.total;
        let page_index = runtime.page.get_untracked();
        let counts = risk_counts(&page.items);
        let entries = filter_audit(&page.items, &runtime.text.get());
        let empty = if page.items.is_empty() {
            "La auditoría está vacía: no hay acciones registradas.".to_owned()
        } else {
            "Ninguna entrada de esta página coincide con el filtro.".to_owned()
        };

        let table = if entries.is_empty() {
            view! { <p class="history-empty" role="status">{empty}</p> }.into_any()
        } else {
            view! {
                <div class="history-table__scroll">
                    <table class="history-table">
                        <thead>
                            <tr>
                                <th scope="col">"Fecha"</th>
                                <th scope="col">"Acción"</th>
                                <th scope="col">"Riesgo"</th>
                                <th scope="col">"Resultado"</th>
                                <th scope="col">"Conexión"</th>
                                <th scope="col">"SQL (redactado)"</th>
                                <th scope="col">"Duración"</th>
                            </tr>
                        </thead>
                        <tbody>
                            {entries
                                .into_iter()
                                .map(|entry| {
                                    let connection = entry
                                        .connection
                                        .as_deref()
                                        .map(|connection| connection_name(workspace, connection))
                                        .unwrap_or_else(|| GAP.to_owned());
                                    let sql = entry.sql_redacted.clone().unwrap_or_else(|| GAP.to_owned());
                                    let short = truncate_chars(&sql, 80);
                                    let risk_class = risk_class(entry.risk);
                                    let risk_label = risk_label(entry.risk);
                                    let risk_symbol = risk_symbol(entry.risk);
                                    let outcome_class = outcome_class(entry.outcome);
                                    let outcome_label = outcome_label(entry.outcome);
                                    let outcome_symbol = outcome_symbol(entry.outcome);
                                    let duration = entry
                                        .duration_ms
                                        .map(format_duration)
                                        .unwrap_or_else(|| GAP.to_owned());
                                    let action_title = entry.action.clone();
                                    view! {
                                        <tr>
                                            <td class="arka-mono">
                                                {format_timestamp(entry.started_at_unix_ms)}
                                            </td>
                                            <td class="history-table__action" title=action_title>
                                                <code>{entry.action}</code>
                                                <span class="history-table__origin">{entry.origin}</span>
                                            </td>
                                            <td>
                                                <span class=format!("history-risk {risk_class}")>
                                                    <span aria-hidden="true">{risk_symbol}</span>
                                                    {risk_label}
                                                </span>
                                            </td>
                                            <td>
                                                <span class=format!("history-state {outcome_class}")>
                                                    <span aria-hidden="true">{outcome_symbol}</span>
                                                    {outcome_label}
                                                </span>
                                            </td>
                                            <td class="history-table__connection">{connection}</td>
                                            <td class="history-table__sql" title=sql>
                                                <code>{short}</code>
                                            </td>
                                            <td class="arka-mono">{duration}</td>
                                        </tr>
                                    }
                                })
                                .collect_view()}
                        </tbody>
                    </table>
                </div>
            }
            .into_any()
        };

        view! {
            <div class="history-panel">
                {toolbar}
                <p class="history-risk-summary" role="status">
                    {format!("Riesgo en esta página: {}", risk_summary(counts))}
                </p>
                {table}
                <div class="history-footer">{pager(total, page_index)}</div>
            </div>
        }
        .into_any()
    };

    let save_form = move || {
        if !runtime.save_open.get() {
            return ().into_any();
        }
        let connection = runtime
            .save_connection
            .get()
            .map(|connection| connection_name(workspace, &connection))
            .unwrap_or_else(|| "Sin conexión asociada".to_owned());
        let problem = validate_saved_query(&runtime.save_name.get(), &runtime.save_sql.get()).err();
        let problem_text = if runtime.save_name.get().trim().is_empty() {
            String::new()
        } else {
            problem.clone().unwrap_or_default()
        };
        view! {
            <section class="history-save" aria-labelledby="history-save-title">
                <div class="history-save__head">
                    <h3 id="history-save-title">"Guardar consulta"</h3>
                    <span class="history-save__scope">{connection}</span>
                </div>
                <div class="history-save__grid">
                    <label class="history-field">
                        <span>"Nombre"</span>
                        <input
                            node_ref=save_name_ref
                            class="field"
                            type="text"
                            autocomplete="off"
                            aria-required="true"
                            prop:value=move || runtime.save_name.get()
                            on:input=move |event| {
                                runtime.save_error.set(None);
                                runtime.save_name.set(event_target_value(&event));
                            }
                        />
                    </label>
                    <label class="history-field">
                        <span>"Carpeta (opcional)"</span>
                        <input
                            class="field"
                            type="text"
                            autocomplete="off"
                            prop:value=move || runtime.save_folder.get()
                            on:input=move |event| runtime.save_folder.set(event_target_value(&event))
                        />
                    </label>
                    <label class="history-field history-field--wide">
                        <span>"Etiquetas (separadas por comas)"</span>
                        <input
                            class="field"
                            type="text"
                            autocomplete="off"
                            placeholder="ventas, semanal"
                            prop:value=move || runtime.save_tags.get()
                            on:input=move |event| runtime.save_tags.set(event_target_value(&event))
                        />
                    </label>
                </div>
                <p class="history-save__hint">
                    "Se guardará el SQL indicado. Guardar no ejecuta la consulta."
                </p>
                {move || runtime.save_error.get().map(|message| view! {
                    <p class="history-save__error" role="alert">{message}</p>
                })}
                <div class="history-save__actions">
                    <button
                        type="button"
                        class="button button--primary"
                        disabled=move || runtime.save_busy.get() || problem.is_some()
                        on:click=move |_| runtime.save_query()
                    >
                        {move || if runtime.save_busy.get() { "Guardando…" } else { "Guardar" }}
                    </button>
                    <button
                        type="button"
                        class="button button--ghost"
                        on:click=move |_| {
                            runtime.save_open.set(false);
                            runtime.save_error.set(None);
                        }
                    >
                        "Cancelar"
                    </button>
                    <span class="history-save__problem" role="status">
                        {problem_text}
                    </span>
                </div>
            </section>
        }
        .into_any()
    };

    view! {
        <div class="wz-backdrop">
            <div
                class="history-dialog"
                role="dialog"
                aria-modal="true"
                aria-labelledby="history-title"
                tabindex="-1"
                node_ref=dialog_ref
                on:keydown=crate::features::wizard::dialog::tab_trap(dialog_ref)
            >
                <div class="settings-header history-header">
                    <div>
                        <h2 id="history-title">{move || t("history.title")}</h2>
                        <p class="history-subtitle">
                            {move || t("history.tabs_aria")}
                        </p>
                    </div>
                    <div class="history-header__actions">
                        <button
                            type="button"
                            class="icon-button"
                            aria-label=move || t("history.close")
                            on:click=move |_| close()
                        >
                            {crate::features::wizard::dialog::close_icon()}
                        </button>
                    </div>
                </div>

                <div
                    class="settings-tabs history-tabs"
                    role="tablist"
                    aria-label=move || t("history.tabs_aria")
                    on:keydown=tab_keys
                >
                    {HistoryTab::ALL
                        .into_iter()
                        .map(|tab| {
                            let node_ref = match tab {
                                HistoryTab::History => history_tab_ref,
                                HistoryTab::Saved => saved_tab_ref,
                                HistoryTab::Audit => audit_tab_ref,
                            };
                            view! {
                                <button
                                    type="button"
                                    role="tab"
                                    class="settings-tab"
                                    id=tab.id()
                                    aria-controls="history-panel"
                                    node_ref=node_ref
                                    aria-selected=move || (runtime.tab.get() == tab).to_string()
                                    tabindex=move || if runtime.tab.get() == tab { "0" } else { "-1" }
                                    on:click=move |_| {
                                        runtime.text.set(String::new());
                                        runtime.page.set(0);
                                        runtime.tab.set(tab);
                                    }
                                >
                                    {move || t(tab.label_key())}
                                </button>
                            }
                        })
                        .collect_view()}
                </div>

                <Show when=move || runtime.notice.get().is_some()>
                    <p class="history-notice" role="status" aria-live="polite">
                        {move || runtime.notice.get().unwrap_or_default()}
                    </p>
                </Show>

                {save_form}

                <div
                    class="history-body"
                    id="history-panel"
                    role="tabpanel"
                    aria-labelledby=move || runtime.tab.get().id()
                >
                    {move || match runtime.tab.get() {
                        HistoryTab::History => history_panel(),
                        HistoryTab::Saved => saved_panel(),
                        HistoryTab::Audit => audit_panel(),
                    }}
                </div>
            </div>
        </div>
    }
}
