// SPDX-License-Identifier: GPL-3.0-or-later

//! Vista Redis (F-10): keyspace por `SCAN`, inspector por tipo y consola con guardias.
//!
//! La UI no habla con Redis: pide páginas a `redis.scan`, inspecciona con `redis.key` y
//! ejecuta con `redis.command`. El modo solo lectura y la confirmación destructiva se
//! comprueban otra vez en el motor; aquí solo se evita enviar lo que no procede.

use crate::features::map::glyphs;
use arka_db_contract::connection::EnvironmentDto;
use arka_db_contract::redis::{
    RedisFieldDto, RedisKeyDto, RedisKeyValueDto, RedisScoreDto, RedisStreamEntryDto, RedisValueDto,
};
use leptos::prelude::*;
use wasm_bindgen_futures::spawn_local;

use super::model::{
    command_is_read_only, format_score, format_size, format_ttl, is_destructive_command,
    kind_class, kind_label, parse_reply, push_history, reply_is_error, submitted_pattern, truncate,
    KeyList, ReplyKind, VALUE_CHARS, VALUE_ROWS,
};
use crate::features::keys::modal_open;
use crate::features::map::Workspace;
use crate::features::settings::Shell;
use crate::features::virtual_rows;
use crate::i18n::{t, tf};
use crate::ipc;

/// Pista de tamaño de página para `SCAN`; el servidor decide cuántas claves devolver.
const SCAN_COUNT: u32 = 100;

/// Alto fijo de una fila de clave: la lista solo monta las visibles.
const KEY_HEIGHT: f64 = 30.0;

/// Entradas de un stream que se pintan; el resto se anuncia como truncado.
const STREAM_ROWS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pane {
    Keys,
    Inspector,
    Console,
}

impl Pane {
    fn label(self) -> &'static str {
        match self {
            Self::Keys => t("redis.pane.keys"),
            Self::Inspector => t("redis.pane.inspector"),
            Self::Console => t("redis.pane.console"),
        }
    }
}

const PANES: [Pane; 3] = [Pane::Keys, Pane::Inspector, Pane::Console];

fn pane_class(active: RwSignal<Pane>, pane: Pane) -> String {
    if active.get() == pane {
        "redis-pane redis-pane--active".to_owned()
    } else {
        "redis-pane".to_owned()
    }
}

#[derive(Clone, Copy)]
struct RedisState {
    pattern: RwSignal<String>,
    list: RwSignal<KeyList>,
    loading: RwSignal<bool>,
    list_error: RwSignal<Option<String>>,
    selected: RwSignal<Option<String>>,
    value: RwSignal<Option<RedisKeyValueDto>>,
    value_error: RwSignal<Option<String>>,
    value_loading: RwSignal<bool>,
    pane: RwSignal<Pane>,
    /// Secuencia del listado; descarta páginas de búsquedas ya abandonadas.
    seq: RwSignal<u64>,
    /// Patrón de la búsqueda enviada: «Cargar más» sigue su cursor, no lo que se esté tecleando.
    submitted: StoredValue<Option<String>>,
    /// Cambia con la conexión; una respuesta de la anterior no se muestra en esta.
    visit: StoredValue<u64>,
    /// Secuencia del inspector; descarta lecturas de claves ya deseleccionadas.
    key_seq: RwSignal<u64>,
    command: RwSignal<String>,
    history: RwSignal<Vec<String>>,
    reply: RwSignal<Option<String>>,
    reply_error: RwSignal<bool>,
    command_error: RwSignal<Option<String>>,
    running: RwSignal<bool>,
    confirmed: RwSignal<bool>,
    force_confirm: RwSignal<bool>,
    /// Nombre de la conexión tecleado para confirmar en producción (#61).
    confirm_typed: RwSignal<String>,
}

impl RedisState {
    fn new() -> Self {
        Self {
            pattern: RwSignal::new("*".to_owned()),
            list: RwSignal::new(KeyList::new()),
            loading: RwSignal::new(false),
            list_error: RwSignal::new(None),
            selected: RwSignal::new(None),
            value: RwSignal::new(None),
            value_error: RwSignal::new(None),
            value_loading: RwSignal::new(false),
            pane: RwSignal::new(Pane::Keys),
            seq: RwSignal::new(0),
            submitted: StoredValue::new(None),
            visit: StoredValue::new(0),
            key_seq: RwSignal::new(0),
            command: RwSignal::new(String::new()),
            history: RwSignal::new(Vec::new()),
            reply: RwSignal::new(None),
            reply_error: RwSignal::new(false),
            command_error: RwSignal::new(None),
            running: RwSignal::new(false),
            confirmed: RwSignal::new(false),
            force_confirm: RwSignal::new(false),
            confirm_typed: RwSignal::new(String::new()),
        }
    }

    /// Entra en una conexión: patrón `*`, sin selección y primera página desde el cursor 0.
    fn enter(self, connection: String) {
        self.visit
            .update_value(|visit| *visit = visit.wrapping_add(1));
        self.pattern.set("*".to_owned());
        self.clear_key();
        self.command.set(String::new());
        self.history.update(Vec::clear);
        self.reply.set(None);
        self.reply_error.set(false);
        self.command_error.set(None);
        self.running.set(false);
        self.confirmed.set(false);
        self.force_confirm.set(false);
        self.confirm_typed.set(String::new());
        self.scan(connection, true);
    }

    /// Pide una página de `SCAN`. `reset` vuelve al cursor 0 y vacía la lista.
    fn scan(self, connection: String, reset: bool) {
        if reset {
            self.clear_key();
            self.submitted
                .set_value(submitted_pattern(&self.pattern.get_untracked()));
            self.list.update(KeyList::clear);
            self.list_error.set(None);
        }

        let sequence = self.seq.get_untracked().wrapping_add(1);
        self.seq.set(sequence);
        let cursor = if reset {
            0
        } else {
            self.list.with_untracked(|list| list.cursor)
        };
        let pattern = self.submitted.get_value();
        self.loading.set(true);

        spawn_local(async move {
            let result = ipc::redis_scan(connection, cursor, pattern, SCAN_COUNT).await;
            if self.seq.try_get_untracked() != Some(sequence) {
                return;
            }
            self.loading.set(false);
            match result {
                Ok(page) => {
                    self.list.update(|list| list.apply(page));
                    self.list_error.set(None);
                }
                Err(error) => {
                    // Un fallo en la primera página no debe dejar «Cargar más» activo.
                    self.list
                        .update(|list| list.done = list.done || list.keys.is_empty());
                    self.list_error.set(Some(error.message().to_owned()));
                }
            }
        });
    }

    /// Lee una clave y la deja seleccionada; las lecturas antiguas se descartan por secuencia.
    ///
    /// `show_inspector` cambia de panel en ancho estrecho al pulsar una clave; con las flechas
    /// se mantiene la lista visible para poder seguir navegando.
    fn select_key(self, connection: String, key: String, show_inspector: bool) {
        self.selected.set(Some(key.clone()));
        self.value.set(None);
        self.value_error.set(None);
        self.value_loading.set(true);
        if show_inspector {
            self.pane.set(Pane::Inspector);
        }

        let sequence = self.key_seq.get_untracked().wrapping_add(1);
        self.key_seq.set(sequence);

        spawn_local(async move {
            let result = ipc::redis_key(connection, key.clone()).await;
            if self.key_seq.try_get_untracked() != Some(sequence) {
                return;
            }
            if self.selected.get_untracked().as_deref() != Some(key.as_str()) {
                return;
            }
            self.value_loading.set(false);
            match result {
                Ok(value) => {
                    self.value.set(Some(value));
                    self.value_error.set(None);
                }
                Err(error) => self.value_error.set(Some(error.message().to_owned())),
            }
        });
    }

    /// Limpia la selección e invalida cualquier lectura en vuelo.
    fn clear_key(self) {
        self.key_seq
            .update(|sequence| *sequence = sequence.wrapping_add(1));
        self.selected.set(None);
        self.value.set(None);
        self.value_error.set(None);
        self.value_loading.set(false);
    }

    /// Ejecuta el comando de la consola con las guardias de la UI.
    fn run(self, workspace: Workspace) {
        let command = self.command.get_untracked().trim().to_owned();
        if command.is_empty() {
            return;
        }
        let Some(db) = workspace.open.get_untracked() else {
            return;
        };

        self.command_error.set(None);
        let (read_only, production) = workspace.targets.with_untracked(|targets| {
            targets
                .get(&db.connection)
                .map_or((false, false), |summary| {
                    (
                        summary.read_only,
                        summary.environment == EnvironmentDto::Prod,
                    )
                })
        });
        let read_only = read_only && !workspace.is_unlocked_untracked(&db.connection);

        if read_only && !command_is_read_only(&command) {
            self.command_error
                .set(Some(t("redis.read_only_blocked").to_owned()));
            return;
        }

        let destructive = is_destructive_command(&command) || self.force_confirm.get_untracked();
        let confirmed = self.confirmed.get_untracked();
        if destructive && !confirmed {
            self.command_error
                .set(Some(t("redis.destructive_confirm").to_owned()));
            return;
        }

        self.history
            .update(|history| push_history(history, &command));
        self.running.set(true);
        self.reply.set(None);
        self.reply_error.set(false);
        self.confirmed.set(false);
        let typed = (destructive && production)
            .then(|| self.confirm_typed.get_untracked().trim().to_owned());
        self.confirm_typed.set(String::new());

        let visit = self.visit.get_value();
        spawn_local(async move {
            let result =
                ipc::redis_command(db.connection, command.clone(), destructive, typed).await;
            if self.visit.try_get_value() != Some(visit) {
                return;
            }
            self.running.set(false);
            match result {
                Ok(reply) => {
                    if self.command.get_untracked() == command {
                        self.command.set(String::new());
                    }
                    self.force_confirm.set(false);
                    self.reply_error.set(reply_is_error(&reply.text));
                    self.reply.set(Some(reply.text));
                }
                Err(error) if error.code() == "redis.confirmation-required" => {
                    self.force_confirm.set(true);
                    self.command_error
                        .set(Some(t("redis.engine_confirm").to_owned()));
                }
                Err(error) if error.code() == "redis.read-only" => {
                    self.command_error
                        .set(Some(t("redis.read_only_rejected").to_owned()));
                }
                Err(error) => {
                    self.reply_error.set(true);
                    self.reply.set(Some(error.message().to_owned()));
                }
            }
        });
    }
}

fn reply_class(kind: ReplyKind) -> &'static str {
    match kind {
        ReplyKind::Error => "error",
        ReplyKind::Nil => "nil",
        ReplyKind::Integer => "integer",
        ReplyKind::Text => "text",
    }
}

fn hidden_note(hidden: usize, singular: &'static str, plural: &'static str) -> Option<String> {
    let key = if hidden == 1 { singular } else { plural };
    (hidden > 0).then(|| tf(key, &[("count", &hidden.to_string())]))
}

fn field_rows(fields: &[RedisFieldDto], limit: usize) -> (Vec<(String, String)>, usize) {
    let hidden = fields.len().saturating_sub(limit);
    let rows = fields
        .iter()
        .take(limit)
        .map(|field| (field.field.clone(), truncate(&field.value, VALUE_CHARS)))
        .collect();
    (rows, hidden)
}

fn value_block(value: &RedisValueDto) -> AnyView {
    match value {
        RedisValueDto::String(text) => view! {
            <pre class="redis-value__string">{truncate(text, VALUE_CHARS * 20)}</pre>
        }
        .into_any(),
        RedisValueDto::Hash(fields) => {
            let (rows, hidden) = field_rows(fields, VALUE_ROWS);
            let body = rows
                .into_iter()
                .map(|(field, value)| {
                    view! {
                        <tr>
                            <th scope="row" class="redis-table__field arka-mono">{field}</th>
                            <td class="redis-table__value arka-mono">{value}</td>
                        </tr>
                    }
                })
                .collect_view();
            view! {
                <div class="redis-value">
                    <table class="redis-table">
                        <caption class="arka-sr-only">{move || t("redis.hash_aria")}</caption>
                        <thead>
                            <tr><th scope="col">{move || t("redis.field")}</th><th scope="col">{move || t("redis.value")}</th></tr>
                        </thead>
                        <tbody>{body}</tbody>
                    </table>
                    {hidden_note(hidden, "redis.hidden.field", "redis.hidden.fields")
                        .map(|note| view! { <p class="redis-value__more">{note}</p> })}
                </div>
            }
            .into_any()
        }
        RedisValueDto::List(items) => {
            let hidden = items.len().saturating_sub(VALUE_ROWS);
            let body = items
                .iter()
                .take(VALUE_ROWS)
                .enumerate()
                .map(|(index, item)| {
                    view! {
                        <tr>
                            <th scope="row" class="redis-table__index arka-mono">{format!("{index}")}</th>
                            <td class="redis-table__value arka-mono">{truncate(item, VALUE_CHARS)}</td>
                        </tr>
                    }
                })
                .collect_view();
            view! {
                <div class="redis-value">
                    <table class="redis-table">
                        <caption class="arka-sr-only">{move || t("redis.list_aria")}</caption>
                        <thead>
                            <tr><th scope="col">{move || t("redis.index")}</th><th scope="col">{move || t("redis.value")}</th></tr>
                        </thead>
                        <tbody>{body}</tbody>
                    </table>
                    {hidden_note(hidden, "redis.hidden.item", "redis.hidden.items")
                        .map(|note| view! { <p class="redis-value__more">{note}</p> })}
                </div>
            }
            .into_any()
        }
        RedisValueDto::Set(items) => {
            let hidden = items.len().saturating_sub(VALUE_ROWS);
            let chips = items
                .iter()
                .take(VALUE_ROWS)
                .map(|item| view! { <li class="redis-chip arka-mono">{truncate(item, VALUE_CHARS)}</li> })
                .collect_view();
            view! {
                <div class="redis-value">
                    <ul class="redis-chips">{chips}</ul>
                    {hidden_note(hidden, "redis.hidden.member", "redis.hidden.members")
                        .map(|note| view! { <p class="redis-value__more">{note}</p> })}
                </div>
            }
            .into_any()
        }
        RedisValueDto::ZSet(entries) => {
            let hidden = entries.len().saturating_sub(VALUE_ROWS);
            let body = entries
                .iter()
                .take(VALUE_ROWS)
                .map(|RedisScoreDto { member, score }| {
                    view! {
                        <tr>
                            <th scope="row" class="redis-table__index arka-mono">{format_score(*score)}</th>
                            <td class="redis-table__value arka-mono">{truncate(member, VALUE_CHARS)}</td>
                        </tr>
                    }
                })
                .collect_view();
            view! {
                <div class="redis-value">
                    <table class="redis-table">
                        <caption class="arka-sr-only">{move || t("redis.zset_aria")}</caption>
                        <thead>
                            <tr><th scope="col">"Score"</th><th scope="col">{move || t("redis.member")}</th></tr>
                        </thead>
                        <tbody>{body}</tbody>
                    </table>
                    {hidden_note(hidden, "redis.hidden.member", "redis.hidden.members")
                        .map(|note| view! { <p class="redis-value__more">{note}</p> })}
                </div>
            }
            .into_any()
        }
        RedisValueDto::Stream(entries) => {
            let hidden = entries.len().saturating_sub(STREAM_ROWS);
            let blocks = entries
                .iter()
                .take(STREAM_ROWS)
                .map(|RedisStreamEntryDto { id, fields }| {
                    let id = id.clone();
                    let (rows, hidden_fields) = field_rows(fields, 50);
                    let body = rows
                        .into_iter()
                        .map(|(field, value)| {
                            view! {
                                <tr>
                                    <th scope="row" class="redis-table__field arka-mono">{field}</th>
                                    <td class="redis-table__value arka-mono">{value}</td>
                                </tr>
                            }
                        })
                        .collect_view();
                    view! {
                        <div class="redis-stream-entry">
                            <code class="redis-stream-entry__id arka-mono">{id}</code>
                            <table class="redis-table">
                                <caption class="arka-sr-only">{move || t("redis.entry_fields")}</caption>
                                <tbody>{body}</tbody>
                            </table>
                            {hidden_note(hidden_fields, "redis.hidden.field", "redis.hidden.fields")
                                .map(|note| view! { <p class="redis-value__more">{note}</p> })}
                        </div>
                    }
                })
                .collect_view();
            view! {
                <div class="redis-value">
                    {blocks}
                    {hidden_note(hidden, "redis.hidden.entry", "redis.hidden.entries")
                        .map(|note| view! { <p class="redis-value__more">{note}</p> })}
                </div>
            }
            .into_any()
        }
        RedisValueDto::None => view! {
            <p class="redis-inspector__empty">{move || t("redis.key_missing")}</p>
        }
        .into_any(),
    }
}

fn key_row(state: RedisState, connection: String, index: usize, key: RedisKeyDto) -> impl IntoView {
    let RedisKeyDto {
        key,
        kind,
        ttl_ms,
        size_bytes,
        encoding: _,
    } = key;
    let label = format!(
        "{key}, {}, TTL {}, {}",
        kind_label(&kind),
        format_ttl(ttl_ms),
        format_size(size_bytes)
    );
    let display = key.clone();
    let selected_name = key.clone();
    let click_key = key.clone();
    let title = key.clone();
    let click_connection = connection.clone();

    view! {
        <button
            type="button"
            role="option"
            style=format!("top:{}px;height:{KEY_HEIGHT}px", index as f64 * KEY_HEIGHT)
            aria-setsize=move || state.list.with(|list| list.keys.len()).to_string()
            aria-posinset=(index + 1).to_string()
            id=format!("redis-key-{index}")
            class="redis-key"
            tabindex="-1"
            aria-label=label
            aria-selected=move || {
                (state.selected.get().as_deref() == Some(selected_name.as_str())).to_string()
            }
            on:click=move |_| state.select_key(click_connection.clone(), click_key.clone(), true)
        >
            <span class="redis-key__name arka-mono" title=title>{display}</span>
            <span class=format!("redis-badge {}", kind_class(&kind))>{kind_label(&kind)}</span>
            <span class="redis-key__ttl">{format_ttl(ttl_ms)}</span>
            <span class="redis-key__size">{format_size(size_bytes)}</span>
        </button>
    }
}

#[component]
pub fn RedisView() -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let shell = expect_context::<Shell>();
    let state = RedisState::new();

    // Al entrar o cambiar de base Redis se reinicia el keyspace. `open` es la única
    // dependencia: escribir patrones o seleccionar claves no repite el `SCAN`.
    Effect::new(move |_| {
        if let Some(db) = workspace.open.get() {
            state.enter(db.connection);
        }
    });

    /* Lista virtualizada: puede haber miles de claves cargadas. */
    let key_list = NodeRef::<leptos::html::Div>::new();
    let viewport = RwSignal::new((0.0_f64, 900.0_f64));
    let measure = move || {
        if let Some(element) = key_list.try_get_untracked().flatten() {
            let next = (
                f64::from(element.scroll_top()),
                f64::from(element.client_height()).max(KEY_HEIGHT),
            );
            if viewport.get_untracked() != next {
                viewport.set(next);
            }
        }
    };
    let resized = window_event_listener(leptos::ev::resize, move |_| measure());
    on_cleanup(move || resized.remove());
    let key_offsets = Memo::new(move |_| {
        virtual_rows::offsets(std::iter::repeat_n(
            KEY_HEIGHT,
            state.list.with(|list| list.keys.len()),
        ))
    });
    let selected_index = Memo::new(move |_| {
        let selected = state.selected.get()?;
        state.list.with(|list| list.position(&selected))
    });
    let mounted_keys = Memo::new(move |_| {
        let (top, height) = viewport.get();
        key_offsets.with(|offsets| {
            virtual_rows::mounted(
                virtual_rows::visible(offsets, top, height),
                selected_index.get(),
            )
        })
    });
    // La clave seleccionada con las flechas se lleva a la vista.
    Effect::new(move |_| {
        let Some(index) = selected_index.get() else {
            return;
        };
        measure();
        let (top, height) = viewport.get_untracked();
        let target = key_offsets
            .with_untracked(|offsets| virtual_rows::scroll_to(offsets, index, top, height));
        if let (Some(target), Some(element)) = (target, key_list.get_untracked()) {
            element.set_scroll_top(target.round() as i32);
            measure();
        }
    });

    // Escape limpia la selección; en esta vista no se sale al mapa (eso es «← Mapa»).
    let escape = window_event_listener(leptos::ev::keydown, move |event| {
        if event.key() != "Escape" {
            return;
        }
        let dialog_open = workspace.dialog.with_untracked(Option::is_some)
            || shell.dialog.with_untracked(Option::is_some);
        if dialog_open || event.default_prevented() || modal_open() {
            return;
        }
        if state.selected.get_untracked().is_some() {
            state.clear_key();
        }
    });
    on_cleanup(move || escape.remove());

    let read_only = Memo::new(move |_| {
        workspace.open.get().is_some_and(|db| {
            let locked = workspace.targets.with(|targets| {
                targets
                    .get(&db.connection)
                    .is_some_and(|summary| summary.read_only)
            });
            locked && !workspace.is_unlocked(&db.connection)
        })
    });
    let production = Memo::new(move |_| {
        workspace.open.get().is_some_and(|db| {
            workspace.targets.with(|targets| {
                targets
                    .get(&db.connection)
                    .is_some_and(|summary| summary.environment == EnvironmentDto::Prod)
            })
        })
    });

    let selected_meta = move || {
        let selected = state.selected.get()?;
        state.list.with(|list| {
            list.position(&selected)
                .map(|index| list.keys[index].clone())
        })
    };

    let requires_confirm = Memo::new(move |_| {
        is_destructive_command(&state.command.get()) || state.force_confirm.get()
    });

    let status = move || {
        if state.loading.get() {
            return t("redis.searching").to_owned();
        }
        state.list.with(|list| {
            let scanned = if list.done {
                t("redis.scan.complete").to_owned()
            } else {
                tf("redis.scan.cursor", &[("cursor", &list.cursor.to_string())])
            };
            let duplicates = if list.duplicates > 0 {
                tf(
                    "redis.scan.duplicates",
                    &[("count", &list.duplicates.to_string())],
                )
            } else {
                String::new()
            };
            tf(
                "redis.scan.status",
                &[
                    ("keys", &list.keys.len().to_string()),
                    ("scanned", &list.scanned.to_string()),
                    ("state", &scanned),
                    ("duplicates", &duplicates),
                ],
            )
        })
    };

    let list_meta = move || {
        state.list.with(|list| {
            let mut meta = tf(
                "redis.scan.meta",
                &[
                    ("keys", &list.keys.len().to_string()),
                    ("scanned", &list.scanned.to_string()),
                ],
            );
            if list.duplicates > 0 {
                meta.push_str(&tf(
                    "redis.scan.discarded",
                    &[("count", &list.duplicates.to_string())],
                ));
            }
            if !list.done {
                meta.push_str(t("redis.scan.more"));
            }
            meta
        })
    };

    let output = move || {
        let Some(text) = state.reply.get() else {
            return view! {
                <p class="redis-console__placeholder">{move || t("redis.response_placeholder")}</p>
            }
            .into_any();
        };
        let is_error = state.reply_error.get();
        let lines = parse_reply(&text)
            .into_iter()
            .map(|line| {
                view! {
                    <span class=format!("redis-reply redis-reply--{}", reply_class(line.kind))>
                        {format!("{}\n", line.text)}
                    </span>
                }
            })
            .collect_view();
        view! {
            <pre
                class="redis-console__output"
                class:redis-console__output--error=is_error
                role=if is_error { "alert" } else { "status" }
                aria-live="polite"
            >{lines}</pre>
        }
        .into_any()
    };

    let history = move || {
        state.history.with(|history| {
            if history.is_empty() {
                return view! {
                    <p class="redis-history__empty">{move || t("redis.no_commands")}</p>
                }
                .into_any();
            }
            history
                .iter()
                .rev()
                .map(|command| {
                    let command = command.clone();
                    let title = command.clone();
                    view! {
                        <button
                            type="button"
                            class="redis-history__item arka-mono"
                            title=title
                            on:click=move |_| {
                                state.command.set(command.clone());
                                state.confirmed.set(false);
                                state.force_confirm.set(false);
                                state.command_error.set(None);
                            }
                        >{truncate(&command, 48)}</button>
                    }
                })
                .collect_view()
                .into_any()
        })
    };

    view! {
        <div class="redis-layout">
            <header class="er-header">
                <div class="er-header__group">
                    <button type="button" class="button" on:click=move |_| workspace.leave()>
                        {glyphs::stroke(glyphs::ARROW_LEFT, 14)}
                        <span>{move || t("redis.back")}</span>
                    </button>
                    <strong
                        class="er-header__database"
                        title=move || workspace.open.get().map(|db| db.database).unwrap_or_default()
                    >
                        {move || workspace.open.get().map(|db| db.database)}
                    </strong>
                    <span class="redis-engine" aria-label=move || t("redis.engine")>
                        <span class="redis-engine__dot" aria-hidden="true"></span>
                        "Redis"
                    </span>
                </div>
                <div class="er-header__group er-header__group--end">
                    <span class="er-status" role="status">{status}</span>
                </div>
            </header>

            <div class="redis-tabs" role="group" aria-label=move || t("redis.panes")>
                {PANES.into_iter().map(|pane| view! {
                    <button
                        type="button"
                        class="redis-tabs__tab"
                        aria-pressed=move || (state.pane.get() == pane).to_string()
                        on:click=move |_| state.pane.set(pane)
                    >{pane.label()}</button>
                }).collect_view()}
            </div>

            <div class="redis-main">
                <section
                    class=move || pane_class(state.pane, Pane::Keys)
                    aria-label=move || t("redis.keys_aria")
                >
                    <form
                        class="redis-keys__search"
                        role="search"
                        on:submit=move |event| {
                            event.prevent_default();
                            if let Some(db) = workspace.open.get_untracked() {
                                state.scan(db.connection, true);
                            }
                        }
                    >
                        <input
                            type="search"
                            class="redis-input"
                            aria-label=move || t("redis.pattern")
                            placeholder="*"
                            spellcheck="false"
                            autocapitalize="off"
                            prop:value=move || state.pattern.get()
                            on:input=move |event| state.pattern.set(event_target_value(&event))
                        />
                        <button type="submit" class="button button--primary">{move || t("redis.search")}</button>
                        <button
                            type="button"
                            class="button"
                            aria-label=move || t("redis.refresh_title")
                            disabled=move || state.loading.get()
                            on:click=move |_| {
                                if let Some(db) = workspace.open.get_untracked() {
                                    state.scan(db.connection, true);
                                }
                            }
                        >{move || t("advisor.refresh")}</button>
                    </form>

                    <p class="redis-keys__meta" role="status">{list_meta}</p>

                    {move || state.list_error.get().map(|message| view! {
                        <p class="redis-empty redis-empty--error" role="alert">
                            {message}
                            <button
                                type="button"
                                class="button redis-empty__retry"
                                on:click=move |_| {
                                    if let Some(db) = workspace.open.get_untracked() {
                                        state.scan(db.connection, true);
                                    }
                                }
                            >{move || t("common.retry")}</button>
                        </p>
                    })}

                    <Show when=move || {
                        state.loading.get()
                            && state.list.with(|list| list.keys.is_empty())
                            && state.list_error.get().is_none()
                    }>
                        <p class="redis-empty" role="status">{move || t("redis.searching")}</p>
                    </Show>

                    <Show when=move || {
                        !state.loading.get()
                            && state.list_error.get().is_none()
                            && state.list.with(|list| list.keys.is_empty())
                    }>
                        <p class="redis-empty">
                            {move || t("redis.no_keys")}
                        </p>
                    </Show>

                    <div class="redis-keys__head" aria-hidden="true">
                        <span>{move || t("redis.key")}</span>
                        <span>{move || t("migration.filter.kind")}</span>
                        <span>"TTL"</span>
                        <span>{move || t("health.size")}</span>
                    </div>

                    <div
                        class="redis-key-list"
                        node_ref=key_list
                        on:scroll=move |_| measure()
                        role="listbox"
                        aria-label=move || t("redis.keys_aria")
                        tabindex="0"
                        aria-activedescendant=move || {
                            selected_index
                                .get()
                                .map(|index| format!("redis-key-{index}"))
                                .unwrap_or_default()
                        }
                        on:keydown=move |event| {
                            let key = match event.key().as_str() {
                                "ArrowDown" | "ArrowUp" => event.key(),
                                _ => return,
                            };
                            let Some(db) = workspace.open.get_untracked() else { return };
                            let current = selected_index.get_untracked();
                            let next = state.list.with_untracked(|list| {
                                let last = list.keys.len().checked_sub(1)?;
                                let index = if key == "ArrowDown" {
                                    current.map_or(0, |index| (index + 1).min(last))
                                } else {
                                    current.map_or(0, |index| index.saturating_sub(1))
                                };
                                Some(list.keys[index].key.clone())
                            });
                            event.prevent_default();
                            if let Some(next) = next {
                                state.select_key(db.connection, next, false);
                            }
                        }
                    >
                        <div
                            class="redis-key-canvas"
                            role="presentation"
                            style=move || format!(
                                "height:{}px",
                                key_offsets.with(|offsets| offsets.last().copied().unwrap_or_default())
                            )
                        >
                            <For
                                each=move || {
                                    let mounted = mounted_keys.get();
                                    state.list.with(|list| {
                                        mounted
                                            .into_iter()
                                            .filter_map(|index| Some((index, list.keys.get(index)?.clone())))
                                            .collect::<Vec<_>>()
                                    })
                                }
                                key=|(index, key)| (*index, key.key.clone())
                                children=move |(index, key)| key_row(
                                    state,
                                    workspace.open.get_untracked().map(|db| db.connection).unwrap_or_default(),
                                    index,
                                    key,
                                )
                            />
                        </div>
                    </div>

                    <Show when=move || {
                        !state.loading.get()
                            && state.list.with(|list| list.can_load_more() && !list.keys.is_empty())
                    }>
                        <div class="redis-more">
                            <button
                                type="button"
                                class="button"
                                disabled=move || state.loading.get()
                                on:click=move |_| {
                                    if let Some(db) = workspace.open.get_untracked() {
                                        state.scan(db.connection, false);
                                    }
                                }
                            >{move || t("redis.load_more")}</button>
                        </div>
                    </Show>
                </section>

                <section
                    class=move || pane_class(state.pane, Pane::Inspector)
                    aria-label=move || t("redis.inspector_aria")
                >
                    {move || {
                        if let Some(message) = state.value_error.get() {
                            return view! {
                                <p class="redis-inspector__error" role="alert">{message}</p>
                            }.into_any();
                        }
                        if state.value_loading.get() {
                            return view! {
                                <p class="redis-inspector__empty" role="status">{move || t("redis.reading_key")}</p>
                            }.into_any();
                        }
                        let Some(selected) = state.selected.get() else {
                            return view! {
                                <div class="redis-inspector__empty">
                                    <p>{move || t("redis.select_key")}</p>
                                </div>
                            }.into_any();
                        };
                        let Some(value) = state.value.get() else {
                            return view! {
                                <p class="redis-inspector__empty">{move || t("redis.no_value")}</p>
                            }.into_any();
                        };
                        let meta = selected_meta();
                        let ttl = value.ttl_ms;
                        let kind = value.kind.clone();
                        let key_name = selected.clone();
                        let size = meta.as_ref().and_then(|meta| meta.size_bytes);
                        let encoding = meta.as_ref().and_then(|meta| meta.encoding.clone());
                        view! {
                            <header class="redis-inspector__head">
                                <strong class="redis-inspector__key arka-mono" title=selected>
                                    {key_name}
                                </strong>
                                <span class=format!("redis-badge {}", kind_class(&kind))>
                                    {kind_label(&kind)}
                                </span>
                            </header>
                            <dl class="redis-meta">
                                <div><dt>{move || t("migration.filter.kind")}</dt><dd>{kind_label(&kind)}</dd></div>
                                <div><dt>"TTL"</dt><dd>{format_ttl(ttl)}</dd></div>
                                <div><dt>{move || t("health.size")}</dt><dd>{format_size(size)}</dd></div>
                                <div>
                                    <dt>"Encoding"</dt>
                                    <dd class="arka-mono">{encoding.unwrap_or_else(|| "—".to_owned())}</dd>
                                </div>
                            </dl>
                            {value_block(&value.value)}
                        }
                        .into_any()
                    }}
                </section>

                <section
                    class=move || pane_class(state.pane, Pane::Console)
                    aria-label=move || t("redis.console_aria")
                >
                    <Show when=move || read_only.get()>
                        <p class="redis-banner" role="status">
                            <svg
                                class="redis-banner__icon"
                                viewBox="0 0 24 24"
                                width="14"
                                height="14"
                                aria-hidden="true"
                            >
                                <path d="M7 11V8a5 5 0 0 1 10 0v3" />
                                <rect x="5" y="11" width="14" height="9" rx="2" />
                            </svg>
                            <span>{move || t("redis.read_only_profile")}</span>
                        </p>
                    </Show>

                    <div class="redis-console__history" aria-label=move || t("redis.command_history")>
                        {history}
                    </div>

                    <div class="redis-console__output-wrap">{output}</div>

                    {move || state.command_error.get().map(|message| view! {
                        <p class="redis-console__error" role="alert">{message}</p>
                    })}

                    <form
                        class="redis-console__form"
                        on:submit=move |event| {
                            event.prevent_default();
                            state.run(workspace);
                        }
                    >
                        <div class="redis-console__row">
                            <input
                                type="text"
                                class="redis-input arka-mono"
                                aria-label=move || t("redis.command")
                                placeholder=move || t("redis.command_placeholder")
                                autocomplete="off"
                                spellcheck="false"
                                prop:value=move || state.command.get()
                                disabled=move || state.running.get()
                                on:input=move |event| {
                                    state.command.set(event_target_value(&event));
                                    state.confirmed.set(false);
                                    state.force_confirm.set(false);
                                    state.command_error.set(None);
                                }
                            />
                            <button
                                type="submit"
                                class=move || if requires_confirm.get() {
                                    "button button--danger"
                                } else {
                                    "button button--primary"
                                }
                                disabled=move || {
                                    state.running.get()
                                        || state.command.get().trim().is_empty()
                                        || (read_only.get()
                                            && !command_is_read_only(&state.command.get()))
                                        || (requires_confirm.get() && !state.confirmed.get())
                                }
                            >{move || t("query.execute")}</button>
                        </div>
                        <Show when=move || {
                            read_only.get()
                                && !state.command.get().trim().is_empty()
                                && !command_is_read_only(&state.command.get())
                        }>
                            <p class="redis-console__hint redis-console__hint--warn" role="status">
                                {move || t("redis.read_only_command")}
                            </p>
                        </Show>
                        <Show when=move || requires_confirm.get()>
                            <label class="redis-confirm">
                                <input
                                    type="checkbox"
                                    prop:checked=move || state.confirmed.get()
                                    on:change=move |event| {
                                        state.confirmed.set(event_target_checked(&event))
                                    }
                                />
                                <span>
                                    {move || t("redis.confirm_destructive")}
                                </span>
                            </label>
                            <Show when=move || production.get()>
                                <label class="redis-confirm">
                                    <span>{move || t("redis.type_name")}</span>
                                    <input
                                        type="text"
                                        prop:value=move || state.confirm_typed.get()
                                        on:input=move |event| {
                                            state.confirm_typed.set(event_target_value(&event))
                                        }
                                    />
                                </label>
                            </Show>
                        </Show>
                        <div class="redis-console__footer">
                            <span class="redis-console__hint">
                                {move || t("redis.console_hint")}
                            </span>
                            <button
                                type="button"
                                class="button button--ghost"
                                disabled=move || state.history.with(Vec::is_empty)
                                on:click=move |_| state.history.set(Vec::new())
                            >{move || t("history.clear")}</button>
                        </div>
                    </form>
                </section>
            </div>
        </div>
    }
}
