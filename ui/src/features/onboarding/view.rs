// SPDX-License-Identifier: GPL-3.0-or-later

use crate::features::map::glyphs;
use arka_db_contract::assistant::{AiModelDto, CompleteOnboarding, ListModels, SettingsDto};
use arka_db_contract::connection::Secret;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

use super::model::{AiChoice, ConnectionChoice, Draft, PersistPlan, Step};
use crate::features::map::{Dialog, Workspace};
use crate::features::settings::prefs::{Density, Preferences, Theme};
use crate::features::settings::Shell;
use crate::i18n::{t, tf, Language};
use crate::ipc;

#[derive(Debug, Clone, PartialEq)]
enum AiStatus {
    Busy,
    Failed(String),
}

fn theme_label_key(theme: Theme) -> &'static str {
    match theme {
        Theme::Dark => "common.dark",
        Theme::Light => "common.light",
        Theme::System => "common.system",
    }
}

fn density_label_key(density: Density) -> &'static str {
    match density {
        Density::Comfortable => "common.comfortable",
        Density::Compact => "common.compact",
    }
}

fn language_label_key(language: Language) -> &'static str {
    match language {
        Language::Es => "common.spanish",
        Language::En => "common.english",
    }
}

/// Envía solo los comandos del plan y, al terminar, la marca de onboarding completado.
async fn run_plan(plan: PersistPlan) -> Result<(), String> {
    if let Some(command) = plan.profile {
        ipc::send(command)
            .await
            .map_err(|error| error.message().to_owned())?;
    }
    if let Some(command) = plan.preferences {
        ipc::send(command)
            .await
            .map_err(|error| error.message().to_owned())?;
    }
    if let Some(command) = plan.ai {
        ipc::send(command)
            .await
            .map_err(|error| error.message().to_owned())?;
    }
    if plan.complete {
        ipc::send(CompleteOnboarding)
            .await
            .map_err(|error| error.message().to_owned())?;
    }
    Ok(())
}

fn persist(
    shell: Shell,
    workspace: Workspace,
    original: SettingsDto,
    draft: Draft,
    open_wizard: bool,
    saving: RwSignal<bool>,
    error: RwSignal<Option<String>>,
) {
    if saving.get_untracked() {
        return;
    }
    saving.set(true);
    error.set(None);
    let plan = draft.plan(&original);

    spawn_local(async move {
        // Sin Tauri no hay motor que guardar: cerrar el asistente nunca bloquea la app.
        let outcome = if ipc::is_tauri() {
            run_plan(plan).await
        } else {
            Ok(())
        };
        match outcome {
            Ok(()) => {
                shell.finish_onboarding();
                if open_wizard {
                    workspace.dialog.set(Some(Dialog::New));
                }
            }
            Err(message) => error.set(Some(message)),
        }
        saving.set(false);
    });
}

fn focusable_elements(root: &web_sys::Element) -> Vec<web_sys::HtmlElement> {
    const SELECTOR: &str = "button:not([disabled]),a[href],input:not([disabled]),\
        select:not([disabled]),textarea:not([disabled]),[tabindex]:not([tabindex='-1'])";
    let Ok(list) = root.query_selector_all(SELECTOR) else {
        return Vec::new();
    };
    (0..list.length())
        .filter_map(|index| list.get(index))
        .filter_map(|node| node.dyn_into::<web_sys::HtmlElement>().ok())
        .collect()
}

/// Asistente de primera ejecución (F-13.1): perfil, apariencia, IA opcional, primera conexión
/// y resumen. Se muestra solo cuando `SettingsDto.onboarded` es `false`.
#[component]
pub fn Onboarding() -> impl IntoView {
    let shell = expect_context::<Shell>();
    let workspace = expect_context::<Workspace>();
    let original = StoredValue::new(shell.settings.get_untracked());
    let draft = Draft::from_settings(&original.get_value());

    let step = RwSignal::new(Step::Profile);
    let name = RwSignal::new(draft.name.clone());
    let email = RwSignal::new(draft.email.clone());
    let name_error = RwSignal::new(false);
    let theme = RwSignal::new(draft.theme);
    let density = RwSignal::new(draft.density);
    let reduce_motion = RwSignal::new(draft.reduce_motion);
    let language = RwSignal::new(draft.language);
    let ai_model = RwSignal::new(draft.ai_model.clone());
    let ai_key = RwSignal::new(String::new());
    let ai_choice = RwSignal::new(draft.ai_choice);
    let context_length = RwSignal::new(draft.ai_context_length);
    let connection = RwSignal::new(draft.connection);
    let models = RwSignal::new(Vec::<AiModelDto>::new());
    let filter = RwSignal::new(String::new());
    let ai_status = RwSignal::new(None::<AiStatus>);

    let saving = RwSignal::new(false);
    let save_error = RwSignal::new(None::<String>);
    let last_open = RwSignal::new(false);
    let dialog_ref = NodeRef::<leptos::html::Div>::new();

    let snapshot = move || Draft {
        name: name.get_untracked(),
        email: email.get_untracked(),
        theme: theme.get_untracked(),
        density: density.get_untracked(),
        reduce_motion: reduce_motion.get_untracked(),
        language: language.get_untracked(),
        ai_model: ai_model.get_untracked(),
        ai_key: ai_key.get_untracked(),
        ai_choice: ai_choice.get_untracked(),
        ai_context_length: context_length.get_untracked(),
        connection: connection.get_untracked(),
    };

    // Previsualización en vivo de la apariencia: solo se aplica al DOM, se persiste al final.
    Effect::new(move |_| {
        theme.track();
        density.track();
        reduce_motion.track();
        language.track();
        let preferences = Preferences {
            theme: theme.get(),
            density: density.get(),
            reduce_motion: reduce_motion.get(),
            language: language.get(),
            editor_font_size: original.with_value(|settings| settings.editor_font_size),
            row_limit: original.with_value(|settings| settings.row_limit),
            statement_timeout_ms: original.with_value(|settings| settings.statement_timeout_ms),
        };
        shell.preview(&preferences);
    });

    // Foco inicial y en cada cambio de paso, dentro del diálogo modal.
    Effect::new(move |_| {
        step.track();
        let dialog = dialog_ref.get_untracked();
        request_animation_frame(move || {
            if let Some(dialog) = dialog {
                let _ = dialog.focus();
            }
        });
    });

    let finish = Callback::new(move |open_wizard: bool| {
        last_open.set(open_wizard);
        persist(
            shell,
            workspace,
            original.get_value(),
            snapshot(),
            open_wizard,
            saving,
            save_error,
        );
    });

    let close_anyway = move |_| {
        save_error.set(None);
        shell.close_onboarding();
    };

    let back = move |_| {
        if let Some(previous) = step.get_untracked().previous() {
            step.set(previous);
        }
    };
    let next = move |_| {
        if step.get_untracked() == Step::Profile && name.get_untracked().trim().is_empty() {
            name_error.set(true);
            return;
        }
        name_error.set(false);
        if step.get_untracked() == Step::Ai && ai_choice.get_untracked() != AiChoice::Skipped {
            ai_choice.set(AiChoice::Configured);
        }
        if let Some(next) = step.get_untracked().next() {
            step.set(next);
        }
    };
    let skip_ai = move |_| {
        // Saltar la IA no exige clave ni hace ninguna llamada de red.
        ai_choice.set(AiChoice::Skipped);
        step.set(Step::Connection);
    };
    let skip_connection = move |_| {
        connection.set(ConnectionChoice::Skipped);
        step.set(Step::Summary);
    };
    let create_connection = move |_| {
        connection.set(ConnectionChoice::Created);
        finish.run(true);
    };
    let skip_all = move |_| finish.run(false);
    let start = move |_| finish.run(false);

    let load_models = move |_| {
        let typed = ai_key.get_untracked();
        let api_key = (!typed.trim().is_empty()).then_some(Secret(typed));
        ai_status.set(Some(AiStatus::Busy));
        spawn_local(async move {
            match ipc::send(ListModels { api_key }).await {
                Ok(list) => {
                    models.set(list);
                    ai_status.set(None);
                }
                Err(error) => ai_status.set(Some(AiStatus::Failed(error.message().to_owned()))),
            }
        });
    };

    let visible_models = move || {
        let needle = filter.get().to_lowercase();
        models.with(|list| {
            list.iter()
                .filter(|item| {
                    needle.is_empty()
                        || item.name.to_lowercase().contains(&needle)
                        || item.id.to_lowercase().contains(&needle)
                })
                .cloned()
                .collect::<Vec<_>>()
        })
    };

    let trap = move |event: leptos::ev::KeyboardEvent| match event.key().as_str() {
        "Escape" => {
            event.prevent_default();
            if !saving.get_untracked() {
                finish.run(false);
            }
        }
        "Tab" => {
            let Some(root) = dialog_ref.get_untracked() else {
                return;
            };
            let elements = focusable_elements(root.as_ref());
            if elements.is_empty() {
                event.prevent_default();
                return;
            }
            event.prevent_default();
            let active = web_sys::window()
                .and_then(|window| window.document())
                .and_then(|document| document.active_element());
            let current = active
                .and_then(|active| {
                    elements
                        .iter()
                        .position(|element| active.is_same_node(Some(element.as_ref())))
                })
                .map_or(0, |index| index + 1);
            let index = if event.shift_key() {
                current.checked_sub(1).unwrap_or(elements.len() - 1)
            } else {
                current % elements.len()
            };
            let _ = elements[index].focus();
        }
        _ => {}
    };

    // Contenido por paso. Las señales son `Copy`: cada rama puede capturarlas sin clonar.
    let body = move || match step.get() {
        Step::Profile => view! {
            <section class="onboarding-section" aria-labelledby="onboarding-step-title">
                <p id="onboarding-lead" class="onboarding-lead">
                    {move || t("onboarding.profile.lead")}
                </p>
                <label class="form-field">
                    <span>{move || t("onboarding.profile.name")}</span>
                    <input
                        id="onboarding-name"
                        class="field"
                        maxlength="60"
                        autocomplete="name"
                        prop:value=move || name.get()
                        aria-invalid=move || name_error.get().to_string()
                        aria-describedby="onboarding-name-help"
                        on:input=move |event| {
                            name.set(event_target_value(&event));
                            if name_error.get_untracked() {
                                name_error.set(false);
                            }
                        }
                    />
                </label>
                <p id="onboarding-name-help" class="form-hint">
                    {move || t("onboarding.profile.name_hint")}
                </p>
                {move || name_error.get().then(|| view! {
                    <p class="form-error" role="alert">{move || t("onboarding.error.name")}</p>
                })}
                <label class="form-field">
                    <span>{move || t("onboarding.profile.email")}</span>
                    <input
                        id="onboarding-email"
                        class="field"
                        type="email"
                        autocomplete="email"
                        prop:value=move || email.get()
                        on:input=move |event| email.set(event_target_value(&event))
                    />
                </label>
                <p class="form-hint">{move || t("onboarding.profile.email_hint")}</p>
            </section>
        }
        .into_any(),
        Step::Appearance => view! {
            <section class="onboarding-section" aria-labelledby="onboarding-step-title">
                <p class="onboarding-lead">{move || t("onboarding.appearance.lead")}</p>
                <div class="settings-group">
                    <span class="form-label">{move || t("settings.theme")}</span>
                    <div class="settings-choice" role="radiogroup"
                        aria-label=move || t("settings.theme")>
                        {[(Theme::Dark, "common.dark"), (Theme::Light, "common.light"),
                            (Theme::System, "common.system")]
                            .into_iter()
                            .map(|(value, key)| view! {
                                <label class="settings-option">
                                    <input type="radio" name="onboarding-theme"
                                        prop:checked=move || theme.get() == value
                                        on:change=move |_| theme.set(value) />
                                    <span>{move || t(key)}</span>
                                </label>
                            })
                            .collect_view()}
                    </div>
                </div>
                <div class="settings-group">
                    <span class="form-label">{move || t("settings.density")}</span>
                    <div class="settings-choice" role="radiogroup"
                        aria-label=move || t("settings.density")>
                        {[(Density::Comfortable, "common.comfortable"),
                            (Density::Compact, "common.compact")]
                            .into_iter()
                            .map(|(value, key)| view! {
                                <label class="settings-option">
                                    <input type="radio" name="onboarding-density"
                                        prop:checked=move || density.get() == value
                                        on:change=move |_| density.set(value) />
                                    <span>{move || t(key)}</span>
                                </label>
                            })
                            .collect_view()}
                    </div>
                </div>
                <label class="settings-check">
                    <input
                        type="checkbox"
                        prop:checked=move || reduce_motion.get()
                        on:change=move |event| reduce_motion.set(event_target_checked(&event))
                    />
                    <span>{move || t("settings.reduce_motion")}</span>
                </label>
                <label class="form-field">
                    <span>{move || t("settings.language")}</span>
                    <select
                        id="onboarding-language"
                        class="field"
                        prop:value=move || language.get().code()
                        on:change=move |event| {
                            language.set(Language::from_code(&event_target_value(&event)));
                        }
                    >
                        <option value="es">{move || t("common.spanish")}</option>
                        <option value="en">{move || t("common.english")}</option>
                    </select>
                </label>
                <div class="onboarding-preview" aria-hidden="true">
                    <span class="onboarding-preview__dot"></span>
                    <div class="onboarding-preview__text">
                        <strong>{move || t("onboarding.appearance.preview")}</strong>
                        <span>
                            {move || t(theme_label_key(theme.get()))}
                            " · "
                            {move || t(density_label_key(density.get()))}
                            " · "
                            {move || t(language_label_key(language.get()))}
                        </span>
                    </div>
                </div>
                <p class="form-hint">{move || t("onboarding.appearance.preview_hint")}</p>
            </section>
        }
        .into_any(),
        Step::Ai => view! {
            <section class="onboarding-section" aria-labelledby="onboarding-step-title">
                <p class="onboarding-lead">{move || t("onboarding.ai.lead")}</p>
                <label class="form-field">
                    <span>{move || t("settings.assistant.api_key")}</span>
                    <input
                        id="onboarding-ai-key"
                        class="field"
                        type="password"
                        autocomplete="off"
                        placeholder="sk-or-…"
                        prop:value=move || ai_key.get()
                        on:input=move |event| {
                            ai_key.set(event_target_value(&event));
                            ai_choice.set(AiChoice::Configured);
                        }
                    />
                </label>
                <div class="settings-row">
                    <button type="button" class="button" on:click=load_models>
                        {move || t("settings.assistant.load_models")}
                    </button>
                    <button type="button" class="button button--ghost" on:click=skip_ai>
                        {move || t("onboarding.ai.skip")}
                    </button>
                </div>
                <label class="form-field">
                    <span>{move || t("settings.assistant.model")}</span>
                    <input
                        id="onboarding-ai-model"
                        class="field"
                        placeholder="proveedor/modelo"
                        prop:value=move || ai_model.get()
                        on:input=move |event| {
                            ai_model.set(event_target_value(&event));
                            context_length.set(None);
                            ai_choice.set(AiChoice::Configured);
                        }
                    />
                </label>
                <Show when=move || !models.with(Vec::is_empty)>
                    <input
                        class="field"
                        type="search"
                        aria-label=move || t("settings.assistant.filter_models")
                        placeholder=move || t("settings.assistant.filter_models")
                        on:input=move |event| filter.set(event_target_value(&event))
                    />
                    <div class="model-list" role="listbox"
                        aria-label=move || t("settings.assistant.models")>
                        <For each=visible_models key=|item| item.id.clone() children=move |item| {
                            let (id, selected) = (item.id.clone(), item.id.clone());
                            let context = item.context_length;
                            view! {
                                <button type="button" role="option" class="model-list__item"
                                    aria-selected=move || (ai_model.get() == selected).to_string()
                                    on:click=move |_| {
                                        ai_model.set(id.clone());
                                        context_length.set(context);
                                        ai_choice.set(AiChoice::Configured);
                                    }>
                                    <span>{item.name}</span>
                                    <span class="model-list__size">
                                        {context.map(|tokens| format!("{} k", tokens / 1000))}
                                    </span>
                                </button>
                            }
                        } />
                    </div>
                </Show>
                {move || ai_status.get().map(|status| match status {
                    AiStatus::Busy => view! {
                        <p class="onboarding-status" role="status">{move || t("common.loading")}</p>
                    }
                    .into_any(),
                    AiStatus::Failed(message) => view! {
                        <p class="onboarding-status onboarding-status--error" role="alert">
                            {message}
                        </p>
                    }
                    .into_any(),
                })}
                <p class="form-hint">{move || t("onboarding.ai.hint")}</p>
            </section>
        }
        .into_any(),
        Step::Connection => view! {
            <section class="onboarding-section" aria-labelledby="onboarding-step-title">
                <p class="onboarding-lead">{move || t("onboarding.connection.lead")}</p>
                <div class="onboarding-callout">
                    <p>{move || t("onboarding.connection.hint")}</p>
                    <div class="onboarding-callout__actions">
                        <button type="button" class="button button--primary"
                            disabled=move || saving.get()
                            on:click=create_connection>
                            {move || t("onboarding.connection.create")}
                        </button>
                        <button type="button" class="button button--ghost"
                            disabled=move || saving.get()
                            on:click=skip_connection>
                            {move || t("onboarding.connection.skip")}
                        </button>
                    </div>
                </div>
            </section>
        }
        .into_any(),
        Step::Summary => {
            let name_value = move || {
                let value = name.get();
                if value.trim().is_empty() {
                    "—".to_owned()
                } else {
                    value
                }
            };
            let ai_value = move || {
                if ai_choice.get() == AiChoice::Skipped {
                    return t("onboarding.summary.ai_skipped");
                }
                let configured = snapshot().ai_configured(&original.get_value());
                if configured {
                    t("onboarding.summary.ai_configured")
                } else {
                    t("onboarding.summary.ai_none")
                }
            };
            let connection_value = move || match connection.get() {
                ConnectionChoice::Created => t("onboarding.summary.connection_created"),
                ConnectionChoice::Skipped => t("onboarding.summary.connection_skipped"),
                ConnectionChoice::Unset => t("onboarding.summary.connection_none"),
            };
            view! {
                <section class="onboarding-section" aria-labelledby="onboarding-step-title">
                    <p class="onboarding-lead">{move || t("onboarding.summary.lead")}</p>
                    <dl class="onboarding-summary">
                        <div>
                            <dt>{move || t("onboarding.summary.profile")}</dt>
                            <dd>{name_value}</dd>
                        </div>
                        <div>
                            <dt>{move || t("onboarding.summary.appearance")}</dt>
                            <dd>
                                {move || t(theme_label_key(theme.get()))}
                                " · "
                                {move || t(language_label_key(language.get()))}
                            </dd>
                        </div>
                        <div>
                            <dt>{move || t("onboarding.summary.ai")}</dt>
                            <dd>{ai_value}</dd>
                        </div>
                        <div>
                            <dt>{move || t("onboarding.summary.connection")}</dt>
                            <dd>{connection_value}</dd>
                        </div>
                    </dl>
                </section>
            }
            .into_any()
        }
    };

    let footer = move || {
        let current = step.get();
        let last = current.is_last();
        view! {
            <div class="onboarding-footer">
                <button type="button" class="button button--ghost"
                    disabled=move || saving.get()
                    on:click=skip_all>
                    {move || t("onboarding.skip_all")}
                </button>
                <div class="onboarding-footer__nav">
                    <Show when=move || !last>
                        <button type="button" class="button"
                            disabled=move || saving.get()
                            on:click=back>
                            {glyphs::stroke(glyphs::ARROW_LEFT, 14)}
                            <span>{move || t("common.previous")}</span>
                        </button>
                    </Show>
                    {if current == Step::Connection {
                        ().into_any()
                    } else if last {
                        view! {
                            <button type="button" class="button button--primary"
                                disabled=move || saving.get()
                                on:click=start>
                                {move || t("onboarding.start")}
                            </button>
                        }
                        .into_any()
                    } else {
                        view! {
                            <button type="button" class="button button--primary"
                                disabled=move || saving.get()
                                on:click=next>
                                <span>{move || t("common.next")}</span>
                                {glyphs::stroke(glyphs::ARROW_RIGHT, 14)}
                            </button>
                        }
                        .into_any()
                    }}
                </div>
            </div>
        }
    };

    view! {
        <div class="onboarding-backdrop">
            <div class="onboarding" role="dialog" aria-modal="true"
                aria-labelledby="onboarding-title"
                tabindex="-1" node_ref=dialog_ref on:keydown=trap>
                <header class="onboarding-header">
                    <div class="onboarding-header__titles">
                        <h2 id="onboarding-title">{move || t("onboarding.title")}</h2>
                        <p class="onboarding-progress" role="status">
                            {move || tf("onboarding.progress", &[
                                ("current", &(step.get().index() + 1).to_string()),
                                ("total", &Step::ALL.len().to_string()),
                            ])}
                        </p>
                    </div>
                    <button type="button" class="icon-button"
                        aria-label=move || t("onboarding.close")
                        disabled=move || saving.get()
                        on:click=move |_| finish.run(false)>
                        {crate::features::wizard::dialog::close_icon()}
                    </button>
                    <ol class="onboarding-steps" aria-label=move || t("onboarding.steps_aria")>
                        {Step::ALL.into_iter().map(|item| {
                            let is_on = move || step.get() == item;
                            let is_done = move || step.get().index() > item.index();
                            view! {
                                <li
                                    class:is-on=is_on
                                    class:is-done=is_done
                                    aria-current=move || (step.get() == item).then_some("step")
                                >
                                    <span class="onboarding-steps__index">{format!("{:02}", item.index() + 1)}</span>
                                    <span>{t(item.title_key())}</span>
                                </li>
                            }
                        }).collect_view()}
                    </ol>
                </header>

                <div class="onboarding-body" aria-live="polite">
                    <h3 id="onboarding-step-title" class="onboarding-section-title">
                        {move || t(step.get().title_key())}
                    </h3>
                    {body}
                    {move || save_error.get().map(|message| view! {
                        <div class="onboarding-error" role="alert">
                            <p>
                                {tf("onboarding.error.save", &[("message", &message)])}
                            </p>
                            <div class="onboarding-error__actions">
                                <button type="button" class="button"
                                    disabled=move || saving.get()
                                    on:click=move |_| finish.run(last_open.get_untracked())>
                                    {move || t("common.retry")}
                                </button>
                                <button type="button" class="button button--ghost"
                                    on:click=close_anyway>
                                    {move || t("onboarding.close_anyway")}
                                </button>
                            </div>
                        </div>
                    })}
                </div>

                {footer}
            </div>
        </div>
    }
}
