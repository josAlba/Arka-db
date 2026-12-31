// SPDX-License-Identifier: GPL-3.0-or-later

//! Diálogo de salud y consultas del motor (F-15.1/F-15.2).
//!
//! La UI solo pinta lo que devuelve el contrato: refresca la salud cada 15 s, guarda un
//! histórico corto para las sparklines y nunca convierte un hueco de métrica en un cero.

use std::time::Duration;

use crate::features::map::glyphs;
use arka_db_contract::health::{
    HealthSnapshotDto, MetricGapDto, QueryStatOrderDto, QueryStatPageDto,
};
use leptos::html::{Button, Div};
use leptos::prelude::*;
use wasm_bindgen_futures::spawn_local;

use super::model::{
    database_size, format_bytes, format_compact, format_count, format_millis, format_percent,
    format_uptime, gap_for, last_seen_text, metric_or_gap, metric_title, numeric_runs, order_label,
    query_meta, query_title, source_label, sparkline_path, status_class, status_label,
    status_symbol, top_tables, truncate_chars, History, Window, GAP, METRIC_ACTIVITY, METRIC_CACHE,
    METRIC_CONNECTIONS, METRIC_LOCKS, METRIC_SIZES, METRIC_UPTIME, ORDERS,
};
use crate::features::map::Workspace;
use crate::i18n::{t, tf};
use crate::ipc;

/// Cadencia del refresco automático de salud.
const REFRESH_MS: u64 = 15_000;

/// Página de consultas que se pide al motor.
const QUERY_PAGE: u32 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HealthTab {
    Summary,
    Queries,
}

/// Estado reactivo del snapshot de salud.
#[derive(Clone, Copy)]
struct HealthState {
    snapshot: RwSignal<Option<HealthSnapshotDto>>,
    error: RwSignal<Option<String>>,
    loading: RwSignal<bool>,
    history: RwSignal<History>,
    /// Conexión con una lectura en vuelo: el sondeo no apila peticiones sobre un motor lento.
    in_flight: StoredValue<Option<String>>,
}

impl HealthState {
    fn new() -> Self {
        Self {
            snapshot: RwSignal::new(None),
            error: RwSignal::new(None),
            loading: RwSignal::new(true),
            history: RwSignal::new(History::default()),
            in_flight: StoredValue::new(None),
        }
    }

    /// Olvida la conexión anterior: sus cifras no pueden quedar bajo el nombre de otra.
    fn reset(self) {
        self.snapshot.set(None);
        self.error.set(None);
        self.history.set(History::default());
        self.in_flight.set_value(None);
    }

    /// Lee `health.snapshot` y acumula una muestra para las sparklines.
    fn load(self, workspace: Workspace, connection: String) {
        if !ipc::is_tauri() {
            self.error.set(Some(t("health.tauri_only").to_owned()));
            self.loading.set(false);
            return;
        }
        if self
            .in_flight
            .with_value(|current| current.as_deref() == Some(connection.as_str()))
        {
            return;
        }
        self.in_flight.set_value(Some(connection.clone()));
        self.loading.set(true);
        spawn_local(async move {
            let result = ipc::health(connection.clone()).await;
            let current = self
                .in_flight
                .try_update_value(|current| {
                    let mine = current.as_deref() == Some(connection.as_str());
                    if mine {
                        *current = None;
                    }
                    mine
                })
                .unwrap_or(false);
            if !current {
                return;
            }
            // Si la base cambió mientras se leía, la respuesta ya no aplica.
            let same_connection = workspace
                .open
                .try_get_untracked()
                .flatten()
                .is_some_and(|db| db.connection == connection);
            if !same_connection {
                return;
            }
            match result {
                Ok(snapshot) => {
                    self.history.update(|history| {
                        history.push(History::from_snapshot(&snapshot));
                    });
                    self.snapshot.set(Some(snapshot));
                    self.error.set(None);
                }
                Err(error) => self.error.set(Some(error.message().to_owned())),
            }
            self.loading.set(false);
        });
    }
}

/// Estado reactivo de la página de consultas.
#[derive(Clone, Copy)]
struct QueryList {
    page: RwSignal<Option<QueryStatPageDto>>,
    error: RwSignal<Option<String>>,
    loading: RwSignal<bool>,
    window: RwSignal<Window>,
    order: RwSignal<QueryStatOrderDto>,
    /// Descarta respuestas de peticiones que ya no representan la ventana u orden actuales.
    seq: RwSignal<u64>,
}

impl QueryList {
    fn new() -> Self {
        Self {
            page: RwSignal::new(None),
            error: RwSignal::new(None),
            loading: RwSignal::new(false),
            window: RwSignal::new(Window::Hour),
            order: RwSignal::new(QueryStatOrderDto::Recent),
            seq: RwSignal::new(0),
        }
    }

    fn load(self, workspace: Workspace) {
        if !ipc::is_tauri() {
            self.error
                .set(Some(t("health.queries.tauri_only").to_owned()));
            self.loading.set(false);
            return;
        }
        let Some(db) = workspace.open.get_untracked() else {
            return;
        };
        let sequence = self.seq.get_untracked().wrapping_add(1);
        self.seq.set(sequence);
        self.loading.set(true);
        let window = self.window.get_untracked();
        let order = self.order.get_untracked();
        let connection = db.connection;
        spawn_local(async move {
            let result = ipc::query_stats(connection, window.minutes(), order, QUERY_PAGE, 0).await;
            if self.seq.try_get_untracked() != Some(sequence) {
                return;
            }
            match result {
                Ok(page) => {
                    self.page.set(Some(page));
                    self.error.set(None);
                }
                Err(error) => {
                    self.page.set(None);
                    self.error.set(Some(error.message().to_owned()));
                }
            }
            self.loading.set(false);
        });
    }
}

/// Dato en línea: etiqueta en la sans y cifra en mono, separados por reglas finas.
fn metric(label: &'static str, value: String, title: String) -> impl IntoView {
    view! {
        <div class="health-fact">
            <dt>{label}</dt>
            <dd title=title>{numeric(&value)}</dd>
        </div>
    }
}

/// Texto con sus cifras en mono tabular y el resto en la sans («7» + « activas»).
fn numeric(text: &str) -> impl IntoView {
    numeric_runs(text)
        .into_iter()
        .map(|(run, number)| {
            if number {
                view! { <span class="health-num">{run}</span> }.into_any()
            } else {
                run.into_any()
            }
        })
        .collect_view()
}

fn spark_label(label: &str, values: &[f64], format: impl Fn(f64) -> String) -> String {
    let Some(first) = values.first() else {
        return tf("health.spark.empty", &[("label", label)]);
    };
    let mut min = *first;
    let mut max = *first;
    for value in values.iter().skip(1) {
        min = min.min(*value);
        max = max.max(*value);
    }
    let last = values.last().copied().unwrap_or(*first);
    tf(
        "health.spark.summary",
        &[
            ("label", label),
            ("count", &values.len().to_string()),
            ("min", &format(min)),
            ("max", &format(max)),
            ("last", &format(last)),
        ],
    )
}

fn spark_block(label: &'static str, values: Vec<f64>, aria: String) -> impl IntoView {
    let path = sparkline_path(&values, 160.0, 40.0);
    let has_data = !path.is_empty();
    view! {
        <div class="health-spark">
            <div class="health-spark__head">
                <span class="health-spark__label">{label}</span>
                <span class="health-spark__last arka-mono">
                    {values.last().map(|value| format!("{value:.0}")).unwrap_or_else(|| GAP.to_owned())}
                </span>
            </div>
            <svg
                class="sparkline"
                viewBox="0 0 160 40"
                preserveAspectRatio="none"
                role="img"
                aria-label=aria
            >
                {has_data.then(|| view! { <path d=path /> })}
            </svg>
        </div>
    }
}

#[component]
pub fn HealthDialog() -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let state = HealthState::new();
    let queries = QueryList::new();
    let tab = RwSignal::new(HealthTab::Summary);
    let timer = StoredValue::new(None::<leptos::leptos_dom::helpers::IntervalHandle>);
    let dialog_ref = NodeRef::<Div>::new();
    let summary_tab_ref = NodeRef::<Button>::new();
    let queries_tab_ref = NodeRef::<Button>::new();

    let close = move || workspace.health_open.set(false);

    // Foco inicial en el diálogo; `Esc` lo cierra desde cualquier punto.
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

    // Al abrir se carga el snapshot y se refresca cada 15 s; el intervalo se cancela al cerrar.
    // Cambiar de base dentro de la misma conexión no reinicia nada: la salud es del servidor.
    let connection = Memo::new(move |_| {
        workspace
            .open
            .with(|db| Some(db.as_ref()?.connection.clone()))
    });
    Effect::new(move |_| {
        let Some(connection) = connection.get() else {
            close();
            return;
        };
        state.reset();
        state.load(workspace, connection.clone());
        if let Some(handle) = timer.get_value() {
            handle.clear();
        }
        if let Ok(handle) = set_interval_with_handle(
            move || {
                // Con la ventana oculta nadie mira: no se molesta al servidor.
                if !document().hidden() {
                    state.load(workspace, connection.clone());
                }
            },
            Duration::from_millis(REFRESH_MS),
        ) {
            timer.set_value(Some(handle));
        }
    });
    let visible = window_event_listener_untyped("visibilitychange", move |_| {
        if document().hidden() {
            return;
        }
        if let Some(connection) = connection.try_get_untracked().flatten() {
            state.load(workspace, connection);
        }
    });
    on_cleanup(move || visible.remove());
    on_cleanup(move || {
        if let Some(handle) = timer.get_value() {
            handle.clear();
        }
    });

    // Las consultas de otra conexión no pueden seguir a la vista mientras llegan las nuevas.
    Effect::new(move |_| {
        connection.track();
        queries.page.set(None);
        queries.error.set(None);
    });

    // La primera página se pide al entrar en «Consultas» y al cambiar conexión, ventana u orden.
    Effect::new(move |_| {
        connection.track();
        if tab.get() != HealthTab::Queries {
            return;
        }
        let _ = queries.window.get();
        let _ = queries.order.get();
        queries.load(workspace);
    });

    let connection_name = move || {
        let Some(db) = workspace.open.get() else {
            return t("topbar.hit.connection").to_owned();
        };
        workspace
            .targets
            .with(|targets| {
                targets
                    .get(&db.connection)
                    .map(|target| target.name.clone())
            })
            .unwrap_or(db.connection)
    };

    let refresh = move |_| {
        if let Some(db) = workspace.open.get_untracked() {
            state.load(workspace, db.connection);
        }
        if tab.get_untracked() == HealthTab::Queries {
            queries.load(workspace);
        }
    };

    let tab_keys = move |event: leptos::ev::KeyboardEvent| {
        let next = match event.key().as_str() {
            "ArrowRight" | "ArrowDown" => Some(HealthTab::Queries),
            "ArrowLeft" | "ArrowUp" => Some(HealthTab::Summary),
            "Home" => Some(HealthTab::Summary),
            "End" => Some(HealthTab::Queries),
            _ => None,
        };
        let Some(next) = next else {
            return;
        };
        event.prevent_default();
        tab.set(next);
        request_animation_frame(move || {
            let target = if next == HealthTab::Summary {
                summary_tab_ref.try_get_untracked().flatten()
            } else {
                queries_tab_ref.try_get_untracked().flatten()
            };
            if let Some(button) = target {
                let _ = button.focus();
            }
        });
    };

    let order_keys = move |event: leptos::ev::KeyboardEvent| {
        let step = match event.key().as_str() {
            "ArrowRight" | "ArrowDown" => 1_isize,
            "ArrowLeft" | "ArrowUp" => -1,
            _ => return,
        };
        event.prevent_default();
        let current = queries.order.get_untracked();
        let index = ORDERS
            .iter()
            .position(|order| *order == current)
            .unwrap_or(0);
        let next = (index as isize + step).rem_euclid(ORDERS.len() as isize) as usize;
        queries.order.set(ORDERS[next]);
    };

    let query_select = move |event: leptos::ev::Event| {
        let minutes = event_target_value(&event).parse::<u32>().ok();
        if let Some(window) = minutes.and_then(Window::from_minutes) {
            queries.window.set(window);
        }
    };

    let header_status = move || {
        let Some(snapshot) = state.snapshot.get() else {
            return view! {
                <p class="health-subtitle">{move || t("health.loading")}</p>
            }
            .into_any();
        };
        let uptime_gap = gap_for(&snapshot.unavailable, METRIC_UPTIME);
        let raw_uptime = format_uptime(snapshot.uptime_seconds);
        let uptime = metric_or_gap(Some(raw_uptime.clone()), uptime_gap);
        let latency = format_millis(f64::from(snapshot.latency_ms));
        view! {
            <div class="health-subtitle">
                <span class=format!("health-status {}", status_class(snapshot.status))>
                    <span class="health-status__symbol" aria-hidden="true">
                        {glyphs::symbol(status_symbol(snapshot.status), 12)}
                    </span>
                    {status_label(snapshot.status)}
                </span>
                <span class="health-subtitle__item">{snapshot.server_version}</span>
                <span class="health-subtitle__item" title=metric_title(&raw_uptime, uptime_gap)>
                    {numeric(&tf("health.uptime", &[("uptime", &uptime)]))}
                </span>
                <span class="health-subtitle__item">{numeric(&tf("health.latency", &[("latency", &latency)]))}</span>
            </div>
        }
        .into_any()
    };

    let summary = move || {
        if tab.get() != HealthTab::Summary {
            return ().into_any();
        }
        let Some(snapshot) = state.snapshot.get() else {
            return view! {
                <p class="health-empty" role="status">{move || t("health.waiting")}</p>
            }
            .into_any();
        };

        let gaps = snapshot.unavailable.clone();
        let connection_gap = gap_for(&gaps, METRIC_CONNECTIONS);
        let activity_gap = gap_for(&gaps, METRIC_ACTIVITY);
        let sizes_gap = gap_for(&gaps, METRIC_SIZES);
        let locks_gap = gap_for(&gaps, METRIC_LOCKS);
        let cache_gap = gap_for(&gaps, METRIC_CACHE);
        let pair = |raw: String, gap: Option<&MetricGapDto>| {
            (
                metric_or_gap(Some(raw.clone()), gap),
                metric_title(&raw, gap),
            )
        };

        let connections = snapshot.connections;
        let (current, current_title) = pair(connections.current.to_string(), connection_gap);
        let (maximum, maximum_title) = pair(connections.max.to_string(), connection_gap);
        let (active, active_title) = pair(connections.active.to_string(), connection_gap);
        let (idle, idle_title) = pair(connections.idle.to_string(), connection_gap);
        let (idle_tx, idle_tx_title) =
            pair(connections.idle_in_transaction.to_string(), connection_gap);
        let (rejected, rejected_title) = pair(connections.rejected.to_string(), connection_gap);
        let (aborted, aborted_title) = pair(connections.aborted.to_string(), connection_gap);

        let activity = snapshot.activity;
        let (running, running_title) = pair(activity.active.to_string(), activity_gap);
        let (slow, slow_title) = pair(activity.slow.to_string(), activity_gap);
        let (deadlocks, deadlocks_title) = pair(activity.deadlocks.to_string(), activity_gap);
        // Cifras grandes compactas (9,4 G) con la exacta en el `title`: nunca «9.412.0…».
        let compact = |value: u64| {
            (
                metric_or_gap(Some(format_compact(value)), activity_gap),
                metric_title(&format_count(value), activity_gap),
            )
        };
        let (transactions, transactions_title) = compact(activity.transactions);
        let (commits, commits_title) = compact(activity.commits);
        let (rollbacks, rollbacks_title) = compact(activity.rollbacks);
        let (rows_read, rows_read_title) = compact(activity.rows_read);
        let (rows_written, rows_written_title) = compact(activity.rows_written);

        let database = database_size(&snapshot.sizes);
        let size_value = database
            .map(|size| format_bytes(size.bytes))
            .unwrap_or_else(|| GAP.to_owned());
        let (size_value, size_title) = pair(size_value, sizes_gap);
        let tables: Vec<_> = top_tables(&snapshot.sizes, 5)
            .into_iter()
            .map(|size| (size.name.clone(), format_bytes(size.bytes)))
            .collect();

        let lock_count = snapshot.locks.len();
        let locks: Vec<_> = snapshot
            .locks
            .iter()
            .take(6)
            .map(|lock| {
                let relation = lock.relation.clone().unwrap_or_else(|| GAP.to_owned());
                let blocking = match (lock.granted, lock.blocking_pid) {
                    (_, Some(pid)) => tf("health.lock.waits_for", &[("pid", &pid.to_string())]),
                    (true, None) => t("health.lock.granted").to_owned(),
                    (false, None) => t("health.lock.waiting").to_owned(),
                };
                let wait = lock
                    .wait_ms
                    .map(|ms| format!(" · {}", format_millis(ms as f64)))
                    .unwrap_or_default();
                // Cabecera (pid y relación) y detalle en líneas propias: la fila no se corta.
                (
                    format!("pid {} · {relation}", lock.pid),
                    format!("{} · {blocking}{wait}", lock.mode),
                )
            })
            .collect();

        let cache = snapshot.cache.as_ref();
        let cache_value = cache
            .map(|cache| format_percent(cache.hit_ratio))
            .unwrap_or_else(|| GAP.to_owned());
        let (cache_value, cache_title) = pair(cache_value, cache_gap);
        let cache_blocks = if cache_gap.is_some() {
            GAP.to_owned()
        } else {
            cache
                .map(|cache| {
                    tf(
                        "health.cache.blocks",
                        &[
                            ("hits", &format_count(cache.blocks_hit)),
                            ("reads", &format_count(cache.blocks_read)),
                        ],
                    )
                })
                .unwrap_or_else(|| GAP.to_owned())
        };

        let history = state.history.get();
        let latency_samples = history.latency();
        let connection_samples = history.connections();
        let active_samples = history.active();
        let latency_aria = spark_label(t("health.metric.latency"), &latency_samples, format_millis);
        let connection_aria = spark_label(t("sidebar.connections"), &connection_samples, |value| {
            format_count(value as u64)
        });
        let active_aria = spark_label(
            t("health.metric.active_queries"),
            &active_samples,
            |value| format_count(value as u64),
        );

        view! {
            // Lectura operativa: una fila por fuente con reglas finas; la cifra clave en línea
            // y los datos secundarios como pares etiqueta/cifra. Nada de tarjetas-héroe.
            <div class="health-read">
                <section class="health-row" aria-labelledby="health-connections">
                    <h3 class="health-row__title" id="health-connections">{move || t("sidebar.connections")}</h3>
                    <p class="health-row__lead" title=format!("{current_title} · {maximum_title}")>
                        {numeric(&format!("{current} / {maximum}"))}
                    </p>
                    <dl class="health-facts">
                        {metric(t("health.metric.active"), active, active_title)}
                        {metric(t("health.metric.idle"), idle, idle_title)}
                        {metric(t("health.metric.idle_tx"), idle_tx, idle_tx_title)}
                        {metric(t("health.metric.rejected"), rejected, rejected_title)}
                        {metric(t("health.metric.aborted"), aborted, aborted_title)}
                    </dl>
                </section>

                <section class="health-row" aria-labelledby="health-activity">
                    <h3 class="health-row__title" id="health-activity">{move || t("health.source.activity")}</h3>
                    <p class="health-row__lead">
                        <span title=running_title>{numeric(&tf("health.activity.running", &[("running", &running)]))}</span>
                        <span class="health-row__sub" title=slow_title>
                            {numeric(&tf("health.activity.slow", &[("slow", &slow)]))}
                        </span>
                    </p>
                    <dl class="health-facts">
                        {metric(t("wizard.cap.transactions"), transactions, transactions_title)}
                        {metric("Commits", commits, commits_title)}
                        {metric("Rollbacks", rollbacks, rollbacks_title)}
                        {metric("Deadlocks", deadlocks, deadlocks_title)}
                        {metric(t("health.metric.rows_read"), rows_read, rows_read_title)}
                        {metric(t("health.metric.rows_written"), rows_written, rows_written_title)}
                    </dl>
                </section>

                <section class="health-row" aria-labelledby="health-size">
                    <h3 class="health-row__title" id="health-size">{move || t("health.size")}</h3>
                    <p class="health-row__lead" title=size_title>
                        {numeric(&size_value)}
                        <span class="health-row__sub">{move || t("migration.field.database")}</span>
                    </p>
                    {if let Some(gap) = sizes_gap {
                        view! { <p class="health-row__note">{gap.message.clone()}</p> }.into_any()
                    } else if tables.is_empty() {
                        view! { <p class="health-row__note">{move || t("health.no_tables")}</p> }.into_any()
                    } else {
                        view! {
                            <dl class="health-facts">
                                {tables.into_iter().map(|(name, bytes)| view! {
                                    <div class="health-fact">
                                        <dt class="health-fact__name">{name}</dt>
                                        <dd>{numeric(&bytes)}</dd>
                                    </div>
                                }).collect_view()}
                            </dl>
                        }.into_any()
                    }}
                </section>

                <section class="health-row" aria-labelledby="health-locks">
                    <h3 class="health-row__title" id="health-locks">{move || t("health.locks")}</h3>
                    <p
                        class="health-row__lead"
                        class:health-row__lead--gap=locks_gap.is_some()
                        title=metric_title(&lock_count.to_string(), locks_gap)
                    >
                        {numeric(&metric_or_gap(Some(lock_count.to_string()), locks_gap))}
                    </p>
                    {if let Some(gap) = locks_gap {
                        view! { <p class="health-row__note">{gap.message.clone()}</p> }.into_any()
                    } else if locks.is_empty() {
                        view! { <p class="health-row__note">{move || t("health.no_locks")}</p> }.into_any()
                    } else {
                        view! {
                            <ul class="health-locks">
                                {locks.into_iter().map(|(head, detail)| view! {
                                    <li>
                                        <span class="health-lock__head arka-mono">{head}</span>
                                        <span class="health-lock__detail">{detail}</span>
                                    </li>
                                }).collect_view()}
                            </ul>
                        }.into_any()
                    }}
                </section>

                <section class="health-row" aria-labelledby="health-cache">
                    <h3 class="health-row__title" id="health-cache">"Cache hit"</h3>
                    <p class="health-row__lead" title=cache_title>{numeric(&cache_value)}</p>
                    <p class="health-row__note">{numeric(&cache_blocks)}</p>
                </section>

                <section class="health-row health-row--trends" aria-labelledby="health-trends">
                    <h3 class="health-row__title" id="health-trends">
                        {tf("health.trends", &[("count", &history.len().to_string())])}
                    </h3>
                    <div class="health-sparks">
                        {spark_block(t("health.metric.latency"), latency_samples, latency_aria)}
                        {spark_block(t("sidebar.connections"), connection_samples, connection_aria)}
                        {spark_block(t("health.metric.active_queries"), active_samples, active_aria)}
                    </div>
                </section>
            </div>
        }
        .into_any()
    };

    let query_page = move || {
        if tab.get() != HealthTab::Queries {
            return ().into_any();
        }
        if let Some(message) = queries.error.get() {
            return view! {
                <div class="health-unavailable" role="alert" aria-live="assertive">
                    <strong>{move || t("health.unavailable")}</strong>
                    <span>{message}</span>
                    <span class="health-unavailable__hint">
                        {move || t("health.unavailable_hint")}
                    </span>
                </div>
            }
            .into_any();
        }
        if queries.loading.get() && queries.page.get().is_none() {
            return view! {
                <p class="health-empty" role="status">{move || t("health.loading_queries")}</p>
            }
            .into_any();
        }
        let Some(page) = queries.page.get() else {
            return view! {
                <p class="health-empty">{move || t("health.no_query_data")}</p>
            }
            .into_any();
        };
        if page.items.is_empty() {
            return view! {
                <p class="health-empty">{move || t("health.no_queries")}</p>
            }
            .into_any();
        }

        let now = js_sys::Date::now() as i64;
        let total = page.total;
        view! {
            <div class="health-table__wrap">
                <p class="health-card__meta">{tf("health.queries.total", &[("total", &total.to_string())])}</p>
                <div class="health-table__scroll">
                    <table class="health-table">
                        <thead>
                            <tr>
                                <th scope="col">{move || t("health.col.sql")}</th>
                                <th scope="col">{move || t("health.col.calls")}</th>
                                <th scope="col">{move || t("health.col.mean")}</th>
                                <th scope="col">{move || t("health.col.max")}</th>
                                <th scope="col">{move || t("health.order.rows")}</th>
                                <th scope="col">{move || t("health.col.last")}</th>
                                <th scope="col"><span class="arka-sr-only">{move || t("common.actions")}</span></th>
                            </tr>
                        </thead>
                        <tbody>
                            {page.items.into_iter().map(|stat| {
                                let full = query_title(&stat);
                                let short = truncate_chars(&full, 88);
                                let meta = query_meta(&stat);
                                let source = source_label(stat.source);
                                let calls = format_count(stat.calls);
                                let mean = format_millis(stat.mean_ms);
                                let max = format_millis(stat.max_ms);
                                let rows = format_count(stat.rows);
                                let last = last_seen_text(stat.last_seen, now);
                                let sql_for_editor = stat.sql_redacted.clone();
                                let database = stat.database.clone();
                                let open_label = tf("health.queries.open", &[("sql", &truncate_chars(&full, 40))]);
                                view! {
                                    <tr>
                                        <td class="health-table__sql" title=format!("{full}\n{meta}")>
                                            <code>{short}</code>
                                        </td>
                                        <td class="arka-mono">{calls}</td>
                                        <td class="arka-mono">{mean}</td>
                                        <td class="arka-mono">{max}</td>
                                        <td class="arka-mono">{rows}</td>
                                        <td title=source>{last}</td>
                                        <td class="health-table__actions">
                                            <button
                                                type="button"
                                                class="button button--ghost"
                                                aria-label=open_label
                                                on:click=move |_| {
                                                    // La consulta puede ser de otra base del mismo servidor.
                                                    let connection = connection.get_untracked();
                                                    workspace.open_in_editor(connection, database.clone(), sql_for_editor.clone());
                                                    workspace.health_open.set(false);
                                                }
                                            >
                                                {move || t("health.open")}
                                            </button>
                                        </td>
                                    </tr>
                                }
                            }).collect_view()}
                        </tbody>
                    </table>
                </div>
            </div>
        }
        .into_any()
    };

    view! {
        <div class="wz-backdrop">
            <div
                class="health-dialog"
                role="region"
                aria-labelledby="health-title"
                tabindex="-1"
                node_ref=dialog_ref
            >
                <div class="settings-header health-header">
                    <div>
                        <h2 id="health-title">
                            {move || t("health.title")} " · " <span class="health-header__connection">{move || connection_name()}</span>
                        </h2>
                        {header_status}
                    </div>
                    <div class="health-header__actions">
                        <button
                            type="button"
                            class="button button--ghost"
                            title=move || t("common.refresh")
                            on:click=refresh
                        >
                            {move || if state.loading.get() {
                                t("common.refreshing")
                            } else {
                                t("common.refresh")
                            }}
                        </button>
                        <button
                            type="button"
                            class="icon-button"
                            aria-label=move || t("health.close")
                            on:click=move |_| close()
                        >
                            {crate::features::wizard::dialog::close_icon()}
                        </button>
                    </div>
                </div>

                <div class="settings-tabs" role="tablist" aria-label=move || t("health.sections") on:keydown=tab_keys>
                    <button
                        type="button"
                        role="tab"
                        class="settings-tab"
                        id="health-tab-summary"
                        aria-controls="health-panel"
                        node_ref=summary_tab_ref
                        aria-selected=move || (tab.get() == HealthTab::Summary).to_string()
                        tabindex=move || if tab.get() == HealthTab::Summary { "0" } else { "-1" }
                        on:click=move |_| tab.set(HealthTab::Summary)
                    >
                        {move || t("health.summary")}
                    </button>
                    <button
                        type="button"
                        role="tab"
                        class="settings-tab"
                        id="health-tab-queries"
                        aria-controls="health-panel"
                        node_ref=queries_tab_ref
                        aria-selected=move || (tab.get() == HealthTab::Queries).to_string()
                        tabindex=move || if tab.get() == HealthTab::Queries { "0" } else { "-1" }
                        on:click=move |_| tab.set(HealthTab::Queries)
                    >
                        {move || t("health.queries")}
                    </button>
                </div>

                <div
                    class="health-body"
                    id="health-panel"
                    role="tabpanel"
                    aria-labelledby=move || {
                        if tab.get() == HealthTab::Summary {
                            "health-tab-summary"
                        } else {
                            "health-tab-queries"
                        }
                    }
                >
                    {move || state.error.get().map(|message| view! {
                        <div class="health-unavailable" role="alert" aria-live="assertive">
                            <strong>{move || t("health.unavailable")}</strong>
                            <span>{message}</span>
                        </div>
                    })}

                    {summary}

                    {move || if tab.get() == HealthTab::Queries {
                        view! {
                            <div class="health-queries">
                                <div class="health-query-controls">
                                    <label class="health-window">
                                        <span class="health-window__label">{move || t("health.window")}</span>
                                        <select
                                            class="field health-window__select"
                                            prop:value=move || queries.window.get().minutes().to_string()
                                            on:change=query_select
                                        >
                                            {Window::ALL.into_iter().map(|window| view! {
                                                <option value=window.minutes().to_string()>
                                                    {window.label()}
                                                </option>
                                            }).collect_view()}
                                        </select>
                                    </label>
                                    <div
                                        class="settings-tabs health-order-tabs"
                                        role="group"
                                        aria-label=move || t("health.sort")
                                        on:keydown=order_keys
                                    >
                                        {ORDERS.into_iter().map(|order| view! {
                                            <button
                                                type="button"
                                                class="settings-tab"
                                                aria-pressed=move || {
                                                    (queries.order.get() == order).to_string()
                                                }
                                                on:click=move |_| queries.order.set(order)
                                            >
                                                {order_label(order)}
                                            </button>
                                        }).collect_view()}
                                    </div>
                                    <button
                                        type="button"
                                        class="button button--ghost"
                                        on:click=move |_| queries.load(workspace)
                                    >
                                        {move || t("advisor.refresh")}
                                    </button>
                                </div>
                                {query_page}
                            </div>
                        }.into_any()
                    } else {
                        ().into_any()
                    }}
                </div>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_15_1_spark_label_describes_the_series_for_screen_readers() {
        assert_eq!(
            spark_label("Latencia", &[], format_millis),
            "Latencia: sin muestras todavía"
        );
        assert_eq!(
            spark_label("Latencia", &[8.0, 12.0, 10.0], format_millis),
            "Latencia: 3 muestras, mínimo 8 ms, máximo 12 ms, última 10 ms"
        );
    }
}
