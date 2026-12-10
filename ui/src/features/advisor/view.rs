// SPDX-License-Identifier: GPL-3.0-or-later

//! Diálogo del asesor de optimización (F-21).
//!
//! Pinta el informe que devuelve `advisor.optimize`: fuentes, huecos, resumen y hallazgos con
//! evidencia. La UI no ejecuta el SQL propuesto ni inventa métricas; «Abrir en el editor» deja
//! la sentencia en `Workspace.editor_sql` y «Crear migración» espera a F-09.

use arka_db_contract::advisor::{OptimizationFindingDto, OptimizationReportDto, SeverityDto};
use arka_db_contract::health::MetricGapDto;
use leptos::html::Div;
use leptos::prelude::*;
use wasm_bindgen_futures::spawn_local;

use super::model::{
    ai_gap, confidence_label, content_state, finding_source_label, gap_notice, kind_label,
    ordered_findings, report_source_label, severity_class, severity_label, severity_symbol,
    suggested_sql, summarize, table_columns, ContentState, GAP_AI,
};
use crate::features::health::model::{gap_reason_label, Window};
use crate::features::map::Workspace;
use crate::i18n::t;
use crate::ipc;

/// Estado reactivo del informe.
#[derive(Clone, Copy)]
struct AdvisorState {
    report: RwSignal<Option<OptimizationReportDto>>,
    error: RwSignal<Option<String>>,
    loading: RwSignal<bool>,
    window: RwSignal<Window>,
    use_ai: RwSignal<bool>,
    /// Descarta respuestas que ya no representan la ventana o el modo actuales.
    seq: RwSignal<u64>,
}

impl AdvisorState {
    fn new() -> Self {
        Self {
            report: RwSignal::new(None),
            error: RwSignal::new(None),
            loading: RwSignal::new(true),
            window: RwSignal::new(Window::Day),
            use_ai: RwSignal::new(false),
            seq: RwSignal::new(0),
        }
    }

    /// Pide `advisor.optimize` para la base abierta.
    fn load(self, workspace: Workspace) {
        if !ipc::is_tauri() {
            self.error.set(Some(
                "El asesor solo está disponible dentro de la app Tauri.".to_owned(),
            ));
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
        let use_ai = self.use_ai.get_untracked();
        spawn_local(async move {
            let result = ipc::optimize(
                db.connection.clone(),
                db.database.clone(),
                window.minutes(),
                use_ai,
            )
            .await;

            if self.seq.get_untracked() != sequence {
                return;
            }
            // Si la base cambió mientras se generaba el informe, la respuesta ya no aplica.
            let same_database = workspace
                .open
                .get_untracked()
                .is_some_and(|current| current == db);
            if !same_database {
                return;
            }

            match result {
                Ok(report) => {
                    self.report.set(Some(report));
                    self.error.set(None);
                }
                Err(error) => {
                    self.report.set(None);
                    self.error.set(Some(error.message().to_owned()));
                }
            }
            self.loading.set(false);
        });
    }
}

fn copy(text: &str) {
    if let Some(window) = web_sys::window() {
        let _ = window.navigator().clipboard().write_text(text);
    }
}

fn source_chip(source: &str) -> impl IntoView {
    let label = report_source_label(source);
    view! { <span class="advisor-chip advisor-chip--source">{label}</span> }
}

fn gap_row(gap: &MetricGapDto) -> impl IntoView {
    let metric = report_source_label(&gap.metric);
    let reason = gap_reason_label(gap.reason);
    let message = gap.message.clone();
    let title = gap_notice(gap);
    view! {
        <li class="advisor-gap" title=title>
            <span class="advisor-gap__metric">{metric}</span>
            <span class="advisor-gap__reason">{reason}</span>
            <span class="advisor-gap__message">{message}</span>
        </li>
    }
}

fn severity_count(severity: SeverityDto, count: usize) -> impl IntoView {
    let noun = match severity {
        SeverityDto::Critical if count == 1 => "crítica",
        SeverityDto::Critical => "críticas",
        SeverityDto::Warning if count == 1 => "aviso",
        SeverityDto::Warning => "avisos",
        SeverityDto::Info if count == 1 => "informativa",
        SeverityDto::Info => "informativas",
    };
    view! {
        <span class=format!("advisor-severity {}", severity_class(severity))>
            <span class="advisor-severity__symbol" aria-hidden="true">
                {severity_symbol(severity)}
            </span>
            {format!("{count} {noun}")}
        </span>
    }
}

fn summary_card(title: &'static str, value: usize, meta: &'static str) -> impl IntoView {
    view! {
        <article class="advisor-summary__card">
            <h3 class="advisor-summary__title">{title}</h3>
            <p class="advisor-summary__value arka-mono">{value}</p>
            <p class="advisor-summary__meta">{meta}</p>
        </article>
    }
}

/// Una tarjeta de hallazgo. Recibe el hallazgo ya filtrado: siempre tiene evidencia.
fn finding_card(
    workspace: Workspace,
    index: usize,
    finding: OptimizationFindingDto,
    copied: RwSignal<Option<String>>,
) -> AnyView {
    let title_id = format!("advisor-finding-{index}-title");
    let header_id = title_id.clone();
    let kind = kind_label(finding.kind);
    let severity = severity_label(finding.severity);
    let symbol = severity_symbol(finding.severity);
    let tone = severity_class(finding.severity);
    let confidence = confidence_label(finding.confidence);
    let source = finding_source_label(finding.source);
    let explanation = finding.explanation.clone();
    let scope = table_columns(&finding);
    let evidence: Vec<String> = finding
        .evidence
        .iter()
        .map(|item| item.trim().to_owned())
        .filter(|item| !item.is_empty())
        .collect();
    let sql = suggested_sql(&finding);
    let can_sql = sql.is_some();

    let editor_sql = sql.clone();
    let open_editor = move |_| {
        if let Some(sql) = editor_sql.clone() {
            workspace.editor_sql.set(Some(sql));
            workspace.optimize_open.set(false);
        }
    };

    let copy_sql = sql.clone();
    let copy_id = finding.id.clone();
    let copy_click = move |_| {
        if let Some(sql) = copy_sql.clone() {
            copy(&sql);
            copied.set(Some(copy_id.clone()));
        }
    };
    let copy_label_id = finding.id.clone();
    let copy_label = move || {
        if copied.get().as_deref() == Some(copy_label_id.as_str()) {
            "Copiado"
        } else {
            "Copiar SQL"
        }
    };

    let sql_block = sql.map(|sql| {
        view! {
            <div class="advisor-sql">
                <div class="advisor-sql__bar">
                    <span>"SQL propuesto"</span>
                    <span class="advisor-sql__note">"Revisar antes de aplicar · nunca se ejecuta solo"</span>
                </div>
                <pre class="advisor-sql__code"><code>{sql}</code></pre>
            </div>
        }
    });

    view! {
        <li
            class=format!("advisor-finding {tone}")
            tabindex="0"
            aria-labelledby=title_id
        >
            <header class="advisor-finding__header">
                <span class=format!("advisor-severity {tone}")>
                    <span class="advisor-severity__symbol" aria-hidden="true">{symbol}</span>
                    {severity}
                </span>
                <h3 class="advisor-finding__title" id=header_id>{kind}</h3>
                <span class="advisor-confidence" title="Confianza del hallazgo">
                    {format!("Confianza: {confidence}")}
                </span>
                <span class="advisor-source">{source}</span>
            </header>

            {scope.map(|scope| view! {
                <p class="advisor-finding__scope arka-mono">
                    <span class="arka-sr-only">"Tabla y columnas: "</span>
                    {scope}
                </p>
            })}

            <p class="advisor-finding__explanation">{explanation}</p>

            <div class="advisor-evidence">
                <p class="advisor-evidence__title">"Evidencia"</p>
                <ul>
                    {evidence.into_iter().map(|item| view! { <li>{item}</li> }).collect_view()}
                </ul>
            </div>

            {sql_block}

            <div class="advisor-finding__actions">
                <button
                    type="button"
                    class="button button--ghost"
                    disabled=!can_sql
                    title=if can_sql {
                        "Abrir el SQL propuesto en el editor sin ejecutarlo"
                    } else {
                        "Este hallazgo no propone SQL"
                    }
                    on:click=open_editor
                >
                    "Abrir en el editor"
                </button>
                <button
                    type="button"
                    class="button button--ghost"
                    disabled=!can_sql
                    title=if can_sql {
                        "Copiar el SQL propuesto al portapapeles"
                    } else {
                        "Este hallazgo no propone SQL"
                    }
                    on:click=copy_click
                >
                    {copy_label}
                </button>
                <span
                    class="advisor-disabled-action"
                    title="Disponible con DDL/migraciones (F-09)"
                >
                    <button
                        type="button"
                        class="button button--ghost"
                        disabled=true
                        aria-label="Crear migración (disponible con DDL y migraciones, F-09)"
                    >
                        "Crear migración"
                    </button>
                </span>
            </div>
        </li>
    }
    .into_any()
}

#[component]
pub fn OptimizeDialog() -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let state = AdvisorState::new();
    let copied = RwSignal::new(None::<String>);
    let dialog_ref = NodeRef::<Div>::new();

    let close = move || workspace.optimize_open.set(false);

    // Foco inicial en el diálogo; `Esc` lo cierra desde cualquier punto.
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
            close();
        }
    });
    on_cleanup(move || escape.remove());

    // Carga al abrir y cada vez que cambian la ventana o el modo de IA.
    Effect::new(move |_| {
        if workspace.open.get().is_none() {
            close();
            return;
        }
        let _ = state.window.get();
        let _ = state.use_ai.get();
        state.load(workspace);
    });

    let target_label = move || {
        let Some(db) = workspace.open.get() else {
            return "Base".to_owned();
        };
        let connection = workspace
            .targets
            .with(|targets| {
                targets
                    .get(&db.connection)
                    .map(|target| target.name.clone())
            })
            .unwrap_or(db.connection.clone());
        format!("{connection} · {}", db.database)
    };

    let header_meta = move || {
        let Some(report) = state.report.get() else {
            return view! {
                <p class="advisor-subtitle">"Leyendo métricas, esquema y consultas…"</p>
            }
            .into_any();
        };
        let source_count = report.sources.len();
        view! {
            <p class="advisor-subtitle">
                <span class="advisor-subtitle__item">
                    {format!("Ventana {}", state.window.get().label())}
                </span>
                <span class="advisor-subtitle__item">{report.summary}</span>
                <span class="advisor-subtitle__item">
                    {format!("{source_count} fuentes")}
                </span>
            </p>
        }
        .into_any()
    };

    let window_buttons = Window::ALL
        .into_iter()
        .map(|window| {
            view! {
                <button
                    type="button"
                    class="settings-tab"
                    aria-pressed=move || (state.window.get() == window).to_string()
                    on:click=move |_| state.window.set(window)
                >
                    {window.label()}
                </button>
            }
        })
        .collect_view();

    let refresh = move |_| state.load(workspace);
    let refresh_label = move || {
        if state.loading.get() {
            t("common.refreshing")
        } else {
            t("advisor.refresh")
        }
    };

    let body = move || {
        if let Some(message) = state.error.get() {
            return view! {
                <div class="advisor-unavailable" role="alert">
                    <strong>{move || t("advisor.error")}</strong>
                    <span>{message}</span>
                    <button type="button" class="button button--ghost" on:click=refresh>
                        {move || t("advisor.retry")}
                    </button>
                </div>
            }
            .into_any();
        }
        if state.loading.get() && state.report.get().is_none() {
            return view! {
                <p class="advisor-empty" role="status" aria-live="polite">
                    {move || t("advisor.loading")}
                </p>
            }
            .into_any();
        }
        let Some(report) = state.report.get() else {
            return view! {
                <p class="advisor-empty" role="status">{move || t("advisor.empty")}</p>
            }
            .into_any();
        };

        let summary = summarize(&report);
        let status = content_state(&report);
        let sources = report.sources.clone();
        let other_gaps: Vec<MetricGapDto> = report
            .unavailable
            .iter()
            .filter(|gap| gap.metric != GAP_AI)
            .cloned()
            .collect();
        let ai_warning = ai_gap(&report).cloned();
        let visible = ordered_findings(&report);

        let sources_view = if sources.is_empty() {
            view! {
                <span class="advisor-chip advisor-chip--gap">"Sin fuentes"</span>
            }
            .into_any()
        } else {
            view! {
                <div class="advisor-chips">
                    {sources.into_iter().map(|source| source_chip(&source)).collect_view()}
                </div>
            }
            .into_any()
        };

        let gaps_view = if other_gaps.is_empty() {
            view! {
                <p class="advisor-sources__ok">"Todas las fuentes disponibles respondieron."</p>
            }
            .into_any()
        } else {
            view! {
                <ul class="advisor-gaps">
                    {other_gaps.into_iter().map(|gap| gap_row(&gap)).collect_view()}
                </ul>
            }
            .into_any()
        };

        let ai_view = ai_warning.map(|gap| {
            view! {
                <div class="advisor-notice advisor-notice--warn" role="status">
                    <strong>"Análisis con IA no disponible"</strong>
                    <span>{gap.message}</span>
                    <span class="advisor-notice__hint">
                        "El informe de reglas locales sigue siendo válido; no se realizó ninguna llamada de red."
                    </span>
                </div>
            }
        });

        let summary_view = (status != ContentState::Unavailable).then(|| {
            view! {
                <section class="advisor-summary" aria-label="Resumen del informe">
                    <article class="advisor-summary__card">
                        <h3 class="advisor-summary__title">"Hallazgos"</h3>
                        <p class="advisor-summary__value arka-mono">{summary.total}</p>
                        <div class="advisor-summary__breakdown">
                            {severity_count(SeverityDto::Critical, summary.critical)}
                            {severity_count(SeverityDto::Warning, summary.warning)}
                            {severity_count(SeverityDto::Info, summary.info)}
                        </div>
                    </article>
                    {summary_card(
                        "Tablas con seq scans",
                        summary.seq_scan_tables,
                        "En hallazgos de índice ausente",
                    )}
                    {summary_card(
                        "Índices sin uso",
                        summary.unused_indexes,
                        "Con idx_scan=0 en la ventana",
                    )}
                    {summary_card(
                        "Consultas repetidas",
                        summary.repeated_queries,
                        "Según las reglas de consultas",
                    )}
                </section>
            }
        });

        let notice_view = match status {
            ContentState::Unavailable => view! {
                <div class="advisor-unavailable" role="status">
                    <strong>"Ninguna fuente de datos respondió"</strong>
                    <span>
                        "No hay métricas ni esquema suficientes para evaluar reglas. Revisa los huecos y vuelve a intentarlo."
                    </span>
                </div>
            }
            .into_any(),
            ContentState::Empty => view! {
                <div class="advisor-empty" role="status">
                    <strong>"Sin datos suficientes"</strong>
                    <span>
                        "El informe no contiene hallazgos con evidencia en esta ventana."
                    </span>
                </div>
            }
            .into_any(),
            ContentState::Ready => ().into_any(),
        };

        let findings_view = if status == ContentState::Ready {
            view! {
                <ul class="advisor-findings" aria-label="Hallazgos del asesor">
                    {visible
                        .into_iter()
                        .enumerate()
                        .map(|(index, finding)| {
                            finding_card(workspace, index, finding.clone(), copied)
                        })
                        .collect_view()}
                </ul>
            }
            .into_any()
        } else {
            ().into_any()
        };

        view! {
            <div class="advisor-stack">
                <section class="advisor-sources" aria-label="Fuentes y huecos del informe">
                    <div class="advisor-sources__row">
                        <span class="advisor-sources__label">"Fuentes"</span>
                        {sources_view}
                    </div>
                    {gaps_view}
                </section>

                {ai_view}
                {summary_view}
                {notice_view}
                {findings_view}
            </div>
        }
        .into_any()
    };

    view! {
        <div class="wz-backdrop">
            <div
                class="advisor-dialog"
                role="dialog"
                aria-modal="true"
                aria-labelledby="advisor-title"
                tabindex="-1"
                node_ref=dialog_ref
                on:keydown=crate::features::wizard::dialog::tab_trap(dialog_ref)
            >
                <div class="settings-header advisor-header">
                    <div class="advisor-header__main">
                        <h2 id="advisor-title">
                            {move || t("advisor.title")} " · "
                            <span class="advisor-header__target">{target_label}</span>
                        </h2>
                        {header_meta}
                    </div>
                    <div class="advisor-header__actions">
                        <button
                            type="button"
                            class="icon-button"
                            aria-label=move || t("advisor.close")
                            on:click=move |_| close()
                        >
                            {crate::features::wizard::dialog::close_icon()}
                        </button>
                    </div>
                </div>

                <div class="advisor-controls">
                    <div
                        class="settings-tabs advisor-window"
                        role="group"
                        aria-label="Ventana temporal"
                    >
                        {window_buttons}
                    </div>
                    <label class="advisor-ai-toggle">
                        <input
                            type="checkbox"
                            prop:checked=move || state.use_ai.get()
                            on:change=move |event| {
                                state.use_ai.set(event_target_checked(&event))
                            }
                        />
                        <span>"Analizar con IA"</span>
                    </label>
                    <span class="advisor-ai-toggle__hint">
                        "Opcional · las reglas locales siempre se calculan"
                    </span>
                    <button
                        type="button"
                        class="button button--ghost advisor-refresh"
                        on:click=refresh
                    >
                        {refresh_label}
                    </button>
                </div>

                <div class="advisor-body" aria-busy=move || state.loading.get().to_string()>
                    {body}
                </div>

                <p class="arka-sr-only" role="status" aria-live="polite">
                    {move || copied.get().map(|_| "SQL copiado al portapapeles")}
                </p>
            </div>
        </div>
    }
}
