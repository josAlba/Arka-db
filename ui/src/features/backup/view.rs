// SPDX-License-Identifier: GPL-3.0-or-later

//! Diálogo de copias y restauración (F-18).
//!
//! Solo pinta y pide por IPC: no ejecuta dumps ni restores en el cliente, no toca disco ni red.
//! El progreso se sigue con `ReadBackupJob` cada ~700 ms hasta un estado terminal.

use std::collections::HashMap;
use std::time::Duration;

use crate::features::map::glyphs;
use arka_db_contract::backup::{
    BackupArtifactDto, BackupJobDto, BackupJobKindDto, DumpContentDto, DumpFormatDto,
    DumpRequestDto, DumpScopeDto, JobStateDto, RestoreRequestDto,
};
use arka_db_contract::connection::EngineKindDto;
use leptos::html::Div;
use leptos::leptos_dom::helpers::IntervalHandle;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

use super::model::{
    content_label, default_file_name, format_bytes, format_duration, format_label,
    format_timestamp, formats_for, is_tool_missing, job_is_terminal, job_kind_label, job_view,
    parse_tables, scope_label, short_hash, tool_missing_help, validate_dump, validate_restore,
};
use crate::features::map::Workspace;
use crate::i18n::{t, tf};
use crate::ipc;

/// Cadencia del polling del trabajo en segundo plano.
const POLL_MS: u64 = 700;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BackupTab {
    Create,
    Restore,
    History,
}

impl BackupTab {
    const ALL: [BackupTab; 3] = [BackupTab::Create, BackupTab::Restore, BackupTab::History];

    fn label(self) -> &'static str {
        match self {
            BackupTab::Create => t("backup.create"),
            BackupTab::Restore => t("backup.restore"),
            BackupTab::History => t("history.title"),
        }
    }

    fn id(self) -> &'static str {
        match self {
            BackupTab::Create => "backup-tab-create",
            BackupTab::Restore => "backup-tab-restore",
            BackupTab::History => "backup-tab-history",
        }
    }
}

/// Señales del trabajo en curso y del historial. Es `Copy`, así que puede viajar por closures.
#[derive(Clone, Copy)]
pub struct BackupRuntime {
    engine: EngineKindDto,
    seq: RwSignal<u64>,
    job: RwSignal<Option<BackupJobDto>>,
    job_error: RwSignal<Option<String>>,
    job_help: RwSignal<Option<String>>,
    job_busy: RwSignal<bool>,
    history: RwSignal<Option<Vec<BackupArtifactDto>>>,
    history_error: RwSignal<Option<String>>,
    history_loading: RwSignal<bool>,
    timer: StoredValue<Option<IntervalHandle>>,
}

impl BackupRuntime {
    fn new(engine: EngineKindDto) -> Self {
        Self {
            engine,
            seq: RwSignal::new(0),
            job: RwSignal::new(None),
            job_error: RwSignal::new(None),
            job_help: RwSignal::new(None),
            job_busy: RwSignal::new(false),
            history: RwSignal::new(None),
            history_error: RwSignal::new(None),
            history_loading: RwSignal::new(false),
            timer: StoredValue::new(None),
        }
    }

    /// Detiene el polling y descarta respuestas en vuelo.
    fn stop(self) {
        self.seq.update(|seq| *seq = seq.wrapping_add(1));
        if let Some(handle) = self.timer.get_value() {
            handle.clear();
        }
    }

    fn clear_timer(self) {
        if let Some(handle) = self.timer.get_value() {
            handle.clear();
        }
    }

    /// Prepara la UI para un trabajo nuevo y programa el primer sondeo.
    fn begin(self) {
        self.stop();
        self.job.set(None);
        self.job_error.set(None);
        self.job_help.set(None);
        self.job_busy.set(true);
    }

    fn load_history(self, connection: String) {
        if !ipc::is_tauri() {
            self.history_error
                .set(Some(t("backup.history.tauri_only").to_owned()));
            self.history_loading.set(false);
            return;
        }
        self.history_loading.set(true);
        spawn_local(async move {
            match ipc::list_backups(connection).await {
                Ok(list) => {
                    self.history.set(Some(list));
                    self.history_error.set(None);
                }
                Err(error) => {
                    self.history.set(None);
                    self.history_error.set(Some(error.message().to_owned()));
                }
            }
            self.history_loading.set(false);
        });
    }

    /// Sondea `ReadBackupJob` hasta un estado terminal.
    fn poll(self, id: String, connection: String) {
        let sequence = self.seq.get_untracked();
        self.tick(id.clone(), connection.clone(), sequence);
        if let Ok(handle) = set_interval_with_handle(
            move || self.tick(id.clone(), connection.clone(), sequence),
            Duration::from_millis(POLL_MS),
        ) {
            self.timer.set_value(Some(handle));
        }
    }

    fn tick(self, id: String, connection: String, sequence: u64) {
        spawn_local(async move {
            if self.seq.try_get_untracked() != Some(sequence) {
                return;
            }
            match ipc::read_backup_job(id).await {
                Ok(next) => {
                    if self.seq.try_get_untracked() != Some(sequence) {
                        return;
                    }
                    if next.state == JobStateDto::Failed
                        && next.error.as_deref().is_some_and(is_tool_missing)
                    {
                        self.job_help
                            .set(Some(tool_missing_help(self.engine).to_owned()));
                    }
                    if next
                        .error
                        .as_deref()
                        .is_some_and(|error| error.contains("destination-exists"))
                    {
                        self.job_help
                            .set(Some(t("backup.destination_exists_hint").to_owned()));
                    }
                    let terminal = job_is_terminal(next.state);
                    self.job.set(Some(next));
                    self.job_error.set(None);
                    if terminal {
                        self.job_busy.set(false);
                        self.clear_timer();
                        self.load_history(connection);
                    }
                }
                Err(error) => {
                    if self.seq.try_get_untracked() != Some(sequence) {
                        return;
                    }
                    self.job_busy.set(false);
                    self.clear_timer();
                    self.job_error.set(Some(error.message().to_owned()));
                }
            }
        });
    }

    fn job_panel(self) -> AnyView {
        let help = self.job_help.get();
        let error = self.job_error.get();
        let current = self.job.get();
        if help.is_none() && error.is_none() && current.is_none() {
            return ().into_any();
        }

        let help_view = help.map(|help| {
            view! {
                <div class="backup-help" role="alert">
                    <strong>{move || t("backup.tool.missing")}</strong>
                    <span>{help}</span>
                </div>
            }
        });
        let error_view = error.map(|message| {
            view! {
                <div class="backup-job backup-job--failed" role="alert" aria-live="assertive">
                    <div class="backup-job__head">
                        <span class="backup-job__symbol" aria-hidden="true">{glyphs::stroke(glyphs::CLOSE, 14)}</span>
                        <span class="backup-job__state">"Error"</span>
                    </div>
                    <p class="backup-job__detail">{message}</p>
                </div>
            }
        });
        let job_block = current.map(|current| {
            let view = job_view(&current);
            let kind = job_kind_label(current.kind);
            let duration = format_duration(current.duration_ms);
            let artifact = current.artifact.as_ref();
            let artifact_info = artifact.map(|artifact| {
                let path = artifact.path.clone();
                let hash = artifact.sha256.clone();
                let bytes = format_bytes(artifact.bytes);
                let created = format_timestamp(artifact.created_at_unix_ms);
                view! {
                    <dl class="backup-kv">
                        <dt>{move || t("backup.path")}</dt>
                        <dd class="arka-mono">{path.clone()}</dd>
                        <dt>{move || t("health.size")}</dt>
                        <dd class="arka-mono">{bytes}</dd>
                        <dt>"SHA-256"</dt>
                        <dd class="arka-mono" title=hash.clone()>{hash.clone()}</dd>
                        <dt>{move || t("backup.created")}</dt>
                        <dd class="arka-mono">{created}</dd>
                    </dl>
                    <div class="backup-job__actions">
                        <button
                            type="button"
                            class="button button--ghost"
                            on:click=move |_| copy(&path)
                        >
                            {move || t("backup.copy_path")}
                        </button>
                    </div>
                }
            });

            view! {
                <div
                    class=format!("backup-job {}", view.state_class)
                    role="status"
                    aria-live="polite"
                >
                    <div class="backup-job__head">
                        <span class="backup-job__symbol" aria-hidden="true">{glyphs::symbol(view.state_symbol, 14)}</span>
                        <span class="backup-job__kind">{kind}</span>
                        <span class="backup-job__state">{view.state_label}</span>
                        <span class="backup-job__duration arka-mono">{duration}</span>
                    </div>
                    <p class="backup-job__detail">{view.detail}</p>
                    {artifact_info}
                </div>
            }
        });

        view! {
            <div class="backup-jobs">
                {help_view}
                {error_view}
                {job_block}
            </div>
        }
        .into_any()
    }
}

/// Trabajos de copia de la sesión, uno por conexión. Vive con la pantalla, no con el diálogo:
/// cerrarlo no pierde el trabajo en curso y al reabrirlo se ve por dónde va.
#[derive(Clone)]
pub struct BackupJobs {
    owner: Owner,
    runtimes: StoredValue<HashMap<String, BackupRuntime>>,
}

impl BackupJobs {
    /// Se crea en el dueño que debe conservar los trabajos.
    pub fn new() -> Self {
        Self {
            owner: Owner::current().unwrap_or_default(),
            runtimes: StoredValue::new(HashMap::new()),
        }
    }

    fn runtime(&self, connection: &str, engine: EngineKindDto) -> BackupRuntime {
        let known = self
            .runtimes
            .with_value(|runtimes| runtimes.get(connection).copied());
        known.unwrap_or_else(|| {
            let runtime = self.owner.with(|| BackupRuntime::new(engine));
            self.runtimes.update_value(|runtimes| {
                runtimes.insert(connection.to_owned(), runtime);
            });
            runtime
        })
    }
}

impl Default for BackupJobs {
    fn default() -> Self {
        Self::new()
    }
}

fn copy(text: &str) {
    if let Some(window) = web_sys::window() {
        let _ = window.navigator().clipboard().write_text(text);
    }
}

fn submit_dump(runtime: BackupRuntime, request: DumpRequestDto) {
    if !ipc::is_tauri() {
        runtime
            .job_error
            .set(Some(t("backup.tauri_only").to_owned()));
        return;
    }
    runtime.begin();
    let sequence = runtime.seq.get_untracked();
    let connection = request.connection.clone();
    spawn_local(async move {
        match ipc::start_dump(request).await {
            Ok(id) => {
                if runtime.seq.try_get_untracked() != Some(sequence) {
                    return;
                }
                runtime.poll(id.as_str().to_owned(), connection);
            }
            Err(error) => {
                if runtime.seq.try_get_untracked() != Some(sequence) {
                    return;
                }
                runtime.job_busy.set(false);
                if is_tool_missing(error.code()) {
                    runtime
                        .job_help
                        .set(Some(tool_missing_help(runtime.engine).to_owned()));
                }
                let mut message = error.message().to_owned();
                if error.code() == "backup.destination-exists" {
                    message.push('\n');
                    message.push_str(t("backup.destination_exists_hint"));
                }
                runtime.job_error.set(Some(message));
            }
        }
    });
}

fn submit_restore(runtime: BackupRuntime, request: RestoreRequestDto) {
    if !ipc::is_tauri() {
        runtime
            .job_error
            .set(Some(t("backup.restore.tauri_only").to_owned()));
        return;
    }
    runtime.begin();
    let sequence = runtime.seq.get_untracked();
    let connection = request.connection.clone();
    spawn_local(async move {
        match ipc::start_restore(request).await {
            Ok(id) => {
                if runtime.seq.try_get_untracked() != Some(sequence) {
                    return;
                }
                runtime.poll(id.as_str().to_owned(), connection);
            }
            Err(error) => {
                if runtime.seq.try_get_untracked() != Some(sequence) {
                    return;
                }
                runtime.job_busy.set(false);
                if is_tool_missing(error.code()) {
                    runtime
                        .job_help
                        .set(Some(tool_missing_help(runtime.engine).to_owned()));
                }
                let mut message = error.message().to_owned();
                if error.code() == "backup.destination-exists" {
                    message.push('\n');
                    message.push_str(t("backup.destination_exists_hint"));
                }
                runtime.job_error.set(Some(message));
            }
        }
    });
}

/// Grupo de opciones accesible (radio) sobre una señal.
fn choices<T: Copy + PartialEq + Send + Sync + 'static>(
    value: RwSignal<T>,
    label: &'static str,
    options: Vec<(T, &'static str)>,
) -> impl IntoView {
    view! {
        <div class="wz-choice" role="radiogroup" aria-label=label>
            {options
                .into_iter()
                .map(|(option, item)| {
                    let selected = move || value.get() == option;
                    view! {
                        <button
                            type="button"
                            role="radio"
                            aria-checked=move || selected().to_string()
                            class:is-on=selected
                            on:click=move |_| value.set(option)
                        >
                            {item}
                        </button>
                    }
                })
                .collect_view()}
        </div>
    }
}

#[component]
pub fn BackupDialog(
    connection: String,
    name: String,
    engine: EngineKindDto,
    read_only: bool,
) -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let formats = formats_for(engine);
    let default_format = formats.first().copied().unwrap_or(DumpFormatDto::Sql);
    let formats = StoredValue::new(formats);
    let now = js_sys::Date::now() as i64;
    let engine_label = crate::features::icons::engine(engine).1;

    let runtime = expect_context::<BackupJobs>().runtime(&connection, engine);
    // Al reabrir con una restauración en marcha se vuelve a su pestaña.
    let restoring = runtime.job.with_untracked(|job| {
        job.as_ref()
            .is_some_and(|job| job.kind == BackupJobKindDto::Restore)
    });
    let tab = RwSignal::new(if restoring {
        BackupTab::Restore
    } else {
        BackupTab::Create
    });
    let dialog_ref = NodeRef::<Div>::new();

    // Formulario de creación.
    let scope = RwSignal::new(DumpScopeDto::Database);
    let schema = RwSignal::new(String::new());
    let tables = RwSignal::new(String::new());
    let content = RwSignal::new(DumpContentDto::SchemaAndData);
    let dump_format = RwSignal::new(default_format);
    let destination = RwSignal::new(default_file_name(&name, default_format, now));
    let overwrite = RwSignal::new(false);
    let overwrite_confirm = RwSignal::new(false);

    // Formulario de restauración.
    let restore_source = RwSignal::new(String::new());
    let restore_format = RwSignal::new(default_format);
    let restore_destination = RwSignal::new(String::new());
    let confirm_typed = RwSignal::new(String::new());
    let target_name = RwSignal::new(name.clone());

    // Clones para los paneles y los envíos.
    let create_connection = connection.clone();
    let restore_connection = connection.clone();
    let history_connection = connection.clone();
    let initial_connection = connection.clone();
    let effect_name = name.clone();

    // Si el archivo de destino seguía siendo el nombre sugerido, cambia su extensión con el formato.
    let last_format = StoredValue::new(default_format);
    Effect::new(move |_| {
        let current = dump_format.get();
        let previous = last_format.get_value();
        if previous != current {
            let is_default = destination.with_untracked(|value| {
                let value = value.trim();
                value.is_empty() || value == default_file_name(&effect_name, previous, now)
            });
            if is_default {
                destination.set(default_file_name(&effect_name, current, now));
            }
            last_format.set_value(current);
        }
    });

    // Desmarcar «sobrescribir» retira también su confirmación.
    Effect::new(move |_| {
        if !overwrite.get() {
            overwrite_confirm.set(false);
        }
    });

    // El historial se pide al abrir el diálogo.
    Effect::new(move |_| runtime.load_history(initial_connection.clone()));

    let close = move || workspace.dialog.set(None);

    Effect::new(move |_| {
        request_animation_frame(move || {
            if let Some(dialog) = dialog_ref.try_get_untracked().flatten() {
                let _ = dialog.focus();
            }
        });
    });
    let escape = window_event_listener(leptos::ev::keydown, move |event| {
        if event.key() == "Escape" {
            // El diálogo es dueño de `Esc`: el ERD no debe abandonar la base (#65).
            event.prevent_default();
            event.stop_immediate_propagation();
            close();
        }
    });
    on_cleanup(move || escape.remove());

    let target_tab = move |key: &str| -> Option<BackupTab> {
        let current = tab.get_untracked();
        let index = BackupTab::ALL
            .iter()
            .position(|item| *item == current)
            .unwrap_or(0);
        let last = BackupTab::ALL.len() - 1;
        match key {
            "ArrowRight" | "ArrowDown" => Some(BackupTab::ALL[(index + 1) % BackupTab::ALL.len()]),
            "ArrowLeft" | "ArrowUp" => Some(BackupTab::ALL[(index + last) % BackupTab::ALL.len()]),
            "Home" => Some(BackupTab::ALL[0]),
            "End" => Some(BackupTab::ALL[last]),
            _ => None,
        }
    };
    let tab_keys = move |event: leptos::ev::KeyboardEvent| {
        let Some(next) = target_tab(event.key().as_str()) else {
            return;
        };
        event.prevent_default();
        tab.set(next);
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

    let dump_problem = move || {
        validate_dump(
            engine,
            scope.get(),
            &schema.get(),
            &tables.get(),
            dump_format.get(),
            &destination.get(),
            overwrite.get(),
            overwrite_confirm.get(),
        )
        .err()
    };
    let dump_failed = move || {
        runtime.job.get().is_some_and(|job| {
            job.kind == BackupJobKindDto::Dump && job.state == JobStateDto::Failed
        })
    };
    let restore_problem = move || {
        validate_restore(
            engine,
            restore_format.get(),
            &restore_source.get(),
            read_only,
            &target_name.get(),
            &confirm_typed.get(),
        )
        .err()
    };
    let restore_failed = move || {
        runtime.job.get().is_some_and(|job| {
            job.kind == BackupJobKindDto::Restore && job.state == JobStateDto::Failed
        })
    };

    let restore_destination_label = if engine == EngineKindDto::Sqlite {
        t("backup.target_file")
    } else {
        t("backup.target_db")
    };

    let create_panel = move || {
        let create_connection = create_connection.clone();
        let format_options: Vec<_> = formats
            .get_value()
            .iter()
            .map(|format| (*format, format_label(*format)))
            .collect();
        view! {
            <div class="backup-form">
                <div class="wz-field">
                    <span>{move || t("backup.scope")}</span>
                    {choices(scope, t("backup.scope"), vec![
                        (DumpScopeDto::Database, scope_label(DumpScopeDto::Database)),
                        (DumpScopeDto::Schema, scope_label(DumpScopeDto::Schema)),
                        (DumpScopeDto::Tables, scope_label(DumpScopeDto::Tables)),
                    ])}
                </div>
                <Show when=move || scope.get() == DumpScopeDto::Schema>
                    <label class="wz-field">
                        <span>{move || t("schema.tab.schema")}</span>
                        <input
                            class="field"
                            type="text"
                            placeholder="public"
                            autocomplete="off"
                            spellcheck="false"
                            prop:value=move || schema.get()
                            on:input=move |event| schema.set(event_target_value(&event))
                        />
                    </label>
                </Show>
                <Show when=move || scope.get() == DumpScopeDto::Tables>
                    <label class="wz-field">
                        <span>{move || t("backup.tables")}</span>
                        <input
                            class="field"
                            type="text"
                            placeholder="orders, customers, profiles"
                            autocomplete="off"
                            spellcheck="false"
                            prop:value=move || tables.get()
                            on:input=move |event| tables.set(event_target_value(&event))
                        />
                        <small class="wz-hint">{move || t("backup.tables_hint")}</small>
                    </label>
                </Show>
                <div class="wz-field">
                    <span>{move || t("backup.content")}</span>
                    {choices(content, t("backup.content"), vec![
                        (DumpContentDto::Schema, content_label(DumpContentDto::Schema)),
                        (DumpContentDto::Data, content_label(DumpContentDto::Data)),
                        (DumpContentDto::SchemaAndData, content_label(DumpContentDto::SchemaAndData)),
                    ])}
                </div>
                <div class="wz-field">
                    <span>{move || t("backup.format")}</span>
                    {choices(dump_format, t("backup.format_aria"), format_options)}
                </div>
                <label class="wz-field">
                    <span>{move || t("backup.destination")}</span>
                    <input
                        class="field"
                        type="text"
                        autocomplete="off"
                        spellcheck="false"
                        prop:value=move || destination.get()
                        on:input=move |event| destination.set(event_target_value(&event))
                    />
                    <small class="wz-hint">
                        {move || t("backup.destination_hint")}
                    </small>
                </label>
                <label class="wz-toggle">
                    <input
                        type="checkbox"
                        prop:checked=move || overwrite.get()
                        on:change=move |event| overwrite.set(event_target_checked(&event))
                    />
                    <span>{move || t("backup.overwrite")}</span>
                </label>
                <Show when=move || overwrite.get()>
                    <div class="backup-warning" role="alert">
                        <span>
                            {move || t("backup.overwrite_hint")}
                        </span>
                        <label class="wz-toggle">
                            <input
                                type="checkbox"
                                prop:checked=move || overwrite_confirm.get()
                                on:change=move |event| {
                                    overwrite_confirm.set(event_target_checked(&event))
                                }
                            />
                            <span>{move || t("backup.overwrite_confirm")}</span>
                        </label>
                    </div>
                </Show>
                <div class="backup-actions">
                    {move || dump_problem().map(|problem| view! {
                        <span class="backup-problem" role="status">{problem}</span>
                    })}
                    <button
                        type="button"
                        class="button button--primary"
                        disabled=move || runtime.job_busy.get() || dump_problem().is_some()
                        on:click=move |_| {
                            let scope_value = scope.get_untracked();
                            let request = DumpRequestDto {
                                connection: create_connection.clone(),
                                scope: scope_value,
                                schema: (scope_value == DumpScopeDto::Schema)
                                    .then(|| schema.get_untracked().trim().to_owned())
                                    .filter(|value| !value.is_empty()),
                                tables: if scope_value == DumpScopeDto::Tables {
                                    parse_tables(&tables.get_untracked())
                                } else {
                                    Vec::new()
                                },
                                content: content.get_untracked(),
                                format: dump_format.get_untracked(),
                                destination: destination.get_untracked().trim().to_owned(),
                                overwrite: overwrite.get_untracked()
                                    && overwrite_confirm.get_untracked(),
                            };
                            submit_dump(runtime, request);
                        }
                    >
                        {move || {
                            if runtime.job_busy.get() {
                                t("backup.creating")
                            } else if dump_failed() {
                                t("backup.retry")
                            } else {
                                t("backup.create")
                            }
                        }}
                    </button>
                </div>
                {runtime.job_panel()}
            </div>
        }
        .into_any()
    };

    let restore_panel = move || {
        let restore_connection = restore_connection.clone();
        let format_options: Vec<_> = formats
            .get_value()
            .iter()
            .map(|format| (*format, format_label(*format)))
            .collect();
        let expected_name = target_name.get();
        view! {
            <div class="backup-form">
                <label class="wz-field">
                    <span>{move || t("backup.source")}</span>
                    <input
                        class="field"
                        type="text"
                        placeholder="/ruta/a/copia.sql"
                        autocomplete="off"
                        spellcheck="false"
                        prop:value=move || restore_source.get()
                        on:input=move |event| restore_source.set(event_target_value(&event))
                    />
                    <small class="wz-hint">
                        {move || t("backup.source_hint")}
                    </small>
                </label>
                <div class="wz-field">
                    <span>{move || t("backup.format")}</span>
                    {choices(restore_format, t("backup.file_format"), format_options)}
                </div>
                <label class="wz-field">
                    <span>{restore_destination_label}</span>
                    <input
                        class="field"
                        type="text"
                        autocomplete="off"
                        spellcheck="false"
                        prop:value=move || restore_destination.get()
                        on:input=move |event| restore_destination.set(event_target_value(&event))
                    />
                </label>
                <div class="backup-warning" role="alert">
                    <strong>{move || t("backup.restore.destructive")}</strong>
                    <span>
                        {move || t("backup.restore.destructive_hint")}
                    </span>
                </div>
                <Show when=move || read_only>
                    <label class="wz-field">
                        <span>{tf("backup.confirm_prompt", &[("name", &expected_name)])}</span>
                        <input
                            class="field"
                            type="text"
                            autocomplete="off"
                            spellcheck="false"
                            prop:value=move || confirm_typed.get()
                            on:input=move |event| confirm_typed.set(event_target_value(&event))
                        />
                        <small class="wz-hint">
                            {move || t("backup.restore.read_only_hint")}
                        </small>
                    </label>
                </Show>
                <div class="backup-actions">
                    {move || restore_problem().map(|problem| view! {
                        <span class="backup-problem" role="status">{problem}</span>
                    })}
                    <button
                        type="button"
                        class="button button--danger"
                        disabled=move || runtime.job_busy.get() || restore_problem().is_some()
                        on:click=move |_| {
                            let destination_value = restore_destination.get_untracked().trim().to_owned();
                            let request = RestoreRequestDto {
                                connection: restore_connection.clone(),
                                source: restore_source.get_untracked().trim().to_owned(),
                                format: restore_format.get_untracked(),
                                destination: (!destination_value.is_empty()).then_some(destination_value),
                                confirm_typed: read_only
                                    .then(|| confirm_typed.get_untracked().trim().to_owned())
                                    .filter(|value| !value.is_empty()),
                            };
                            submit_restore(runtime, request);
                        }
                    >
                        {move || {
                            if runtime.job_busy.get() {
                                t("backup.restoring")
                            } else if restore_failed() {
                                t("backup.restore.retry")
                            } else {
                                t("backup.restore")
                            }
                        }}
                    </button>
                </div>
                {runtime.job_panel()}
            </div>
        }
        .into_any()
    };

    let history_panel = move || {
        if let Some(message) = runtime.history_error.get() {
            return view! {
                <div class="backup-help" role="alert">
                    <strong>{move || t("history.unavailable")}</strong>
                    <span>{message}</span>
                </div>
            }
            .into_any();
        }
        if runtime.history_loading.get() && runtime.history.get().is_none() {
            return view! {
                <p class="backup-empty" role="status">{move || t("history.loading")}</p>
            }
            .into_any();
        }
        let Some(list) = runtime.history.get() else {
            return view! {
                <p class="backup-empty">{move || t("history.no_data")}</p>
            }
            .into_any();
        };
        if list.is_empty() {
            return view! {
                <p class="backup-empty">{move || t("backup.history.empty")}</p>
            }
            .into_any();
        }

        let refresh_connection = history_connection.clone();
        view! {
            <div class="backup-table__wrap">
                <div class="backup-table__scroll">
                    <table class="backup-table">
                        <thead>
                            <tr>
                                <th scope="col">{move || t("backup.path")}</th>
                                <th scope="col">{move || t("backup.date")}</th>
                                <th scope="col">{move || t("health.size")}</th>
                                <th scope="col">"SHA-256"</th>
                                <th scope="col"><span class="arka-sr-only">{move || t("common.actions")}</span></th>
                            </tr>
                        </thead>
                        <tbody>
                            {list
                                .into_iter()
                                .map(|artifact| {
                                    let path = artifact.path.clone();
                                    let copy_path = path.clone();
                                    let use_path = artifact.path.clone();
                                    let use_format = artifact.format;
                                    view! {
                                        <tr>
                                            <td class="arka-mono backup-table__path" title=path.clone()>
                                                {path.clone()}
                                            </td>
                                            <td class="arka-mono">
                                                {format_timestamp(artifact.created_at_unix_ms)}
                                            </td>
                                            <td class="arka-mono">{format_bytes(artifact.bytes)}</td>
                                            <td
                                                class="arka-mono backup-table__hash"
                                                title=artifact.sha256.clone()
                                            >
                                                {short_hash(&artifact.sha256)}
                                            </td>
                                            <td class="backup-table__actions">
                                                <button
                                                    type="button"
                                                    class="button button--ghost"
                                                    on:click=move |_| copy(&copy_path)
                                                >
                                                    {move || t("backup.copy_path")}
                                                </button>
                                                <button
                                                    type="button"
                                                    class="button button--ghost"
                                                    on:click=move |_| {
                                                        restore_source.set(use_path.clone());
                                                        restore_format.set(use_format);
                                                        tab.set(BackupTab::Restore);
                                                    }
                                                >
                                                    {move || t("backup.use_for_restore")}
                                                </button>
                                            </td>
                                        </tr>
                                    }
                                })
                                .collect_view()}
                        </tbody>
                    </table>
                </div>
                <div class="backup-table__foot">
                    <button
                        type="button"
                        class="button button--ghost"
                        on:click=move |_| runtime.load_history(refresh_connection.clone())
                    >
                        {move || t("backup.history.refresh")}
                    </button>
                </div>
            </div>
        }
        .into_any()
    };

    view! {
        <div class="wz-backdrop">
            <div
                class="backup-dialog"
                role="dialog"
                aria-modal="true"
                aria-labelledby="backup-title"
                tabindex="-1"
                node_ref=dialog_ref
                on:keydown=crate::features::wizard::dialog::tab_trap(dialog_ref)
            >
                <div class="settings-header backup-header">
                    <div>
                        <h2 id="backup-title">
                            {move || t("backup.title_prefix")}<span class="backup-header__connection">{name.clone()}</span>
                        </h2>
                        <p class="backup-subtitle">
                            {engine_label}
                            {read_only.then(|| view! {
                                <span class="backup-badge backup-badge--lock">{move || t("sidebar.read_only")}</span>
                            })}
                        </p>
                    </div>
                    <div class="backup-header__actions">
                        <button
                            type="button"
                            class="icon-button"
                            aria-label=move || t("backup.close")
                            on:click=move |_| close()
                        >
                            {crate::features::wizard::dialog::close_icon()}
                        </button>
                    </div>
                </div>

                <div
                    class="settings-tabs backup-tabs"
                    role="tablist"
                    aria-label=move || t("sidebar.backup")
                    on:keydown=tab_keys
                >
                    {BackupTab::ALL
                        .into_iter()
                        .map(|item| view! {
                            <button
                                type="button"
                                role="tab"
                                class="settings-tab"
                                id=item.id()
                                aria-controls="backup-panel"
                                aria-selected=move || (tab.get() == item).to_string()
                                tabindex=move || if tab.get() == item { "0" } else { "-1" }
                                on:click=move |_| tab.set(item)
                            >
                                {item.label()}
                            </button>
                        })
                        .collect_view()}
                </div>

                <div
                    class="backup-body"
                    id="backup-panel"
                    role="tabpanel"
                    aria-labelledby=move || tab.get().id()
                >
                    {move || match tab.get() {
                        BackupTab::Create => create_panel(),
                        BackupTab::Restore => restore_panel(),
                        BackupTab::History => history_panel(),
                    }}
                </div>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// F-18: el título del diálogo se traduce; antes salía el literal `t("backup.title_prefix")`.
    #[test]
    fn f_18_backup_title_is_translated_not_literal() {
        let source = include_str!("view.rs");
        let production = source.split("#[cfg(test)]").next().unwrap_or_default();
        assert!(
            !production.contains("\n                            t(\"backup.title_prefix\") <span")
        );
        assert!(production.contains("{move || t(\"backup.title_prefix\")}"));
    }

    /// F-18: cerrar el diálogo desmonta su dueño; el trabajo sigue ahí al reabrirlo.
    #[test]
    fn f_18_a_job_survives_the_dialog_that_started_it() {
        let screen = Owner::new();
        let jobs = screen.with(BackupJobs::new);
        let dialog = screen.child();
        dialog.with(|| {
            jobs.runtime("c1", EngineKindDto::Postgres)
                .job_busy
                .set(true)
        });
        dialog.cleanup();
        drop(dialog);
        screen.with(|| {
            assert!(jobs
                .runtime("c1", EngineKindDto::Postgres)
                .job_busy
                .get_untracked());
            assert!(!jobs
                .runtime("c2", EngineKindDto::Postgres)
                .job_busy
                .get_untracked());
        });
    }
}
