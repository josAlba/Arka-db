// SPDX-License-Identifier: GPL-3.0-or-later

use arka_db_contract::assistant::{
    AiModelDto, ForgetApiKey, ListModels, SaveAiSettings, SaveProfile,
};
use arka_db_contract::connection::Secret;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

use super::prefs::{self, Density, Preferences, Theme};
use super::profile::{gravatar_url, initials};
use super::{Shell, Tab};
use crate::i18n::{t, tf, Language};
use crate::ipc;

/// Foto de Gravatar sobre las iniciales; si no hay foto quedan las iniciales.
#[component]
pub fn Avatar(name: String, email: String, size: u32) -> impl IntoView {
    let failed = RwSignal::new(false);
    let url = gravatar_url(&email, size * 2);
    view! {
        <span class="avatar" style=format!("--size:{size}px") aria-hidden="true">
            {initials(&name)}
            {url.map(|url| view! {
                <Show when=move || !failed.get()>
                    <img
                        src=url.clone()
                        alt=""
                        referrerpolicy="no-referrer"
                        on:error=move |_| failed.set(true)
                    />
                </Show>
            })}
        </span>
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Status {
    Busy,
    Done(&'static str),
    Failed(String),
}

fn status_view(status: RwSignal<Option<Status>>) -> impl IntoView {
    move || {
        status.get().map(|status| {
            let (class, role, text) = match status {
                Status::Busy => ("form-status", "status", t("common.working").to_owned()),
                Status::Done(key) => ("form-status form-status--ok", "status", t(key).to_owned()),
                Status::Failed(message) => ("form-status form-status--error", "alert", message),
            };
            view! { <p class=class role=role>{text}</p> }
        })
    }
}

fn numeric_error(text: &str, validate: fn(u32) -> Option<&'static str>) -> Option<&'static str> {
    match prefs::parse_required(text) {
        Ok(value) => validate(value),
        Err(key) => Some(key),
    }
}

#[component]
fn GeneralForm() -> impl IntoView {
    let shell = expect_context::<Shell>();
    let current = Preferences::from_settings(&shell.settings.get_untracked());
    let theme = RwSignal::new(current.theme);
    let reduce_motion = RwSignal::new(current.reduce_motion);
    let density = RwSignal::new(current.density);
    let language = RwSignal::new(current.language);
    let status = RwSignal::new(None::<Status>);

    let draft = move || Preferences {
        theme: theme.get(),
        reduce_motion: reduce_motion.get(),
        density: density.get(),
        language: language.get(),
        ..current
    };
    let preview = move || shell.preview(&draft());

    let save = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        let preferences = draft();
        shell.preview(&preferences);
        status.set(Some(Status::Busy));
        spawn_local(async move {
            match ipc::send(preferences.command()).await {
                Ok(()) => {
                    shell.reload();
                    status.set(Some(Status::Done("settings.saved_preferences")));
                }
                Err(error) => status.set(Some(Status::Failed(error.message().to_owned()))),
            }
        });
    };

    view! {
        <form class="settings-form" on:submit=save>
            <section class="settings-section" aria-labelledby="settings-appearance">
                <h3 id="settings-appearance" class="arka-label">{move || t("settings.appearance")}</h3>

                <div class="settings-group">
                    <span class="form-label">{move || t("settings.theme")}</span>
                    <div class="settings-choice" role="radiogroup" aria-label=move || t("settings.theme")>
                        <label class="settings-option">
                            <input
                                type="radio"
                                name="settings-theme"
                                prop:checked=move || theme.get() == Theme::Dark
                                on:change=move |_| {
                                    theme.set(Theme::Dark);
                                    preview();
                                }
                            />
                            <span>{move || t("common.dark")}</span>
                        </label>
                        <label class="settings-option">
                            <input
                                type="radio"
                                name="settings-theme"
                                prop:checked=move || theme.get() == Theme::Light
                                on:change=move |_| {
                                    theme.set(Theme::Light);
                                    preview();
                                }
                            />
                            <span>{move || t("common.light")}</span>
                        </label>
                        <label class="settings-option">
                            <input
                                type="radio"
                                name="settings-theme"
                                prop:checked=move || theme.get() == Theme::System
                                on:change=move |_| {
                                    theme.set(Theme::System);
                                    preview();
                                }
                            />
                            <span>{move || t("common.system")}</span>
                        </label>
                    </div>
                    <p class="form-hint">{move || t("settings.theme.hint")}</p>
                </div>

                <div class="settings-group">
                    <label class="settings-check">
                        <input
                            type="checkbox"
                            prop:checked=move || reduce_motion.get()
                            on:change=move |event| {
                                reduce_motion.set(event_target_checked(&event));
                                preview();
                            }
                        />
                        <span>{move || t("settings.reduce_motion")}</span>
                    </label>
                    <p class="form-hint">{move || t("settings.reduce_motion.hint")}</p>
                </div>

                <div class="settings-group">
                    <span class="form-label">{move || t("settings.density")}</span>
                    <div class="settings-choice" role="radiogroup" aria-label=move || t("settings.density")>
                        <label class="settings-option">
                            <input
                                type="radio"
                                name="settings-density"
                                prop:checked=move || density.get() == Density::Comfortable
                                on:change=move |_| {
                                    density.set(Density::Comfortable);
                                    preview();
                                }
                            />
                            <span>{move || t("common.comfortable")}</span>
                        </label>
                        <label class="settings-option">
                            <input
                                type="radio"
                                name="settings-density"
                                prop:checked=move || density.get() == Density::Compact
                                on:change=move |_| {
                                    density.set(Density::Compact);
                                    preview();
                                }
                            />
                            <span>{move || t("common.compact")}</span>
                        </label>
                    </div>
                    <p class="form-hint">{move || t("settings.density.hint")}</p>
                </div>

                <div class="settings-group">
                    <label class="form-field">
                        <span>{move || t("settings.language")}</span>
                        <select
                            id="settings-language"
                            class="field"
                            prop:value=move || language.get().code()
                            on:change=move |event| {
                                language.set(Language::from_code(&event_target_value(&event)));
                                preview();
                            }
                        >
                            <option value="es">{move || t("common.spanish")}</option>
                            <option value="en">{move || t("common.english")}</option>
                        </select>
                    </label>
                    <p class="form-hint">{move || t("settings.language.hint")}</p>
                </div>
            </section>

            <section class="settings-section" aria-labelledby="settings-onboarding">
                <h3 id="settings-onboarding" class="arka-label">{move || t("settings.onboarding")}</h3>
                <p class="form-hint">{move || t("settings.onboarding.hint")}</p>
                <div class="settings-actions">
                    <button type="button" class="button" on:click=move |_| shell.reset_onboarding()>
                        {move || t("settings.onboarding.reset")}
                    </button>
                </div>
            </section>

            {status_view(status)}
            <div class="settings-actions">
                <button type="submit" class="button button--primary">
                    {move || t("settings.save_preferences")}
                </button>
            </div>
        </form>
    }
}

#[component]
fn EditorForm() -> impl IntoView {
    let shell = expect_context::<Shell>();
    let current = Preferences::from_settings(&shell.settings.get_untracked());
    let font_text = RwSignal::new(current.editor_font_size.to_string());
    let rows_text = RwSignal::new(current.row_limit.to_string());
    let timeout_text = RwSignal::new(current.statement_timeout_ms.to_string());
    let status = RwSignal::new(None::<Status>);

    let draft = move || -> Option<Preferences> {
        let font = prefs::parse_required(&font_text.get()).ok()?;
        let rows = prefs::parse_required(&rows_text.get()).ok()?;
        let timeout = prefs::parse_required(&timeout_text.get()).ok()?;
        if prefs::font_error(font).is_some() || prefs::row_limit_error(rows).is_some() {
            return None;
        }
        Some(Preferences {
            editor_font_size: font,
            row_limit: rows,
            statement_timeout_ms: timeout,
            ..current
        })
    };
    let font_error = move || numeric_error(&font_text.get(), prefs::font_error);
    let rows_error = move || numeric_error(&rows_text.get(), prefs::row_limit_error);
    let timeout_error = move || prefs::parse_required(&timeout_text.get()).err();

    let preview = move || {
        if let Some(preferences) = draft() {
            shell.preview(&preferences);
        }
    };
    let timeout_note = move || {
        let help = t("settings.editor.timeout_hint");
        match prefs::parse_required(&timeout_text.get()) {
            Ok(0) | Err(_) => help.to_owned(),
            Ok(ms) => {
                let seconds = format!("{:.1}", ms as f64 / 1000.0);
                format!(
                    "{help} · {}",
                    tf("settings.editor.seconds", &[("seconds", &seconds)])
                )
            }
        }
    };

    let save = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        let Some(preferences) = draft() else {
            return;
        };
        shell.preview(&preferences);
        status.set(Some(Status::Busy));
        spawn_local(async move {
            match ipc::send(preferences.command()).await {
                Ok(()) => {
                    shell.reload();
                    status.set(Some(Status::Done("settings.saved_preferences")));
                }
                Err(error) => status.set(Some(Status::Failed(error.message().to_owned()))),
            }
        });
    };

    view! {
        <form class="settings-form" on:submit=save>
            <section class="settings-section" aria-labelledby="settings-editor">
                <h3 id="settings-editor" class="arka-label">{move || t("settings.tab.editor")}</h3>

                <label class="form-field">
                    <span>{move || t("settings.editor.font_size")}</span>
                    <input
                        id="editor-font-size"
                        class="field"
                        type="number"
                        min="12"
                        max="24"
                        step="1"
                        inputmode="numeric"
                        prop:value=move || font_text.get()
                        aria-invalid=move || font_error().is_some().to_string()
                        aria-describedby="editor-font-help"
                        on:input=move |event| {
                            font_text.set(event_target_value(&event));
                            preview();
                        }
                    />
                </label>
                <p id="editor-font-help" class="form-hint">{move || t("settings.editor.font_size_hint")}</p>
                {move || font_error().map(|key| view! {
                    <p class="form-error" role="alert">{move || t(key)}</p>
                })}

                <label class="form-field">
                    <span>{move || t("settings.editor.row_limit")}</span>
                    <input
                        id="editor-row-limit"
                        class="field"
                        type="number"
                        min="100"
                        max="100000"
                        step="100"
                        inputmode="numeric"
                        prop:value=move || rows_text.get()
                        aria-invalid=move || rows_error().is_some().to_string()
                        aria-describedby="editor-rows-help"
                        on:input=move |event| {
                            rows_text.set(event_target_value(&event));
                            preview();
                        }
                    />
                </label>
                <p id="editor-rows-help" class="form-hint">{move || t("settings.editor.row_limit_hint")}</p>
                {move || rows_error().map(|key| view! {
                    <p class="form-error" role="alert">{move || t(key)}</p>
                })}

                <label class="form-field">
                    <span>{move || t("settings.editor.timeout")}</span>
                    <input
                        id="editor-timeout"
                        class="field"
                        type="number"
                        min="0"
                        step="1000"
                        inputmode="numeric"
                        prop:value=move || timeout_text.get()
                        aria-invalid=move || timeout_error().is_some().to_string()
                        aria-describedby="editor-timeout-help"
                        on:input=move |event| {
                            timeout_text.set(event_target_value(&event));
                            preview();
                        }
                    />
                </label>
                <p id="editor-timeout-help" class="form-hint">{timeout_note}</p>
                {move || timeout_error().map(|key| view! {
                    <p class="form-error" role="alert">{move || t(key)}</p>
                })}
            </section>

            {status_view(status)}
            <div class="settings-actions">
                <button
                    type="submit"
                    class="button button--primary"
                    disabled=move || draft().is_none()
                >
                    {move || t("settings.save_preferences")}
                </button>
            </div>
        </form>
    }
}

#[component]
fn ProfileForm() -> impl IntoView {
    let shell = expect_context::<Shell>();
    let current = shell.settings.get_untracked();
    let name = RwSignal::new(current.display_name);
    let email = RwSignal::new(current.email);
    let status = RwSignal::new(None::<Status>);

    let save = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        status.set(Some(Status::Busy));
        let message = SaveProfile {
            display_name: name.get_untracked(),
            email: email.get_untracked(),
        };
        spawn_local(async move {
            match ipc::send(message).await {
                Ok(()) => {
                    shell.reload();
                    status.set(Some(Status::Done("settings.profile.saved")));
                }
                Err(error) => status.set(Some(Status::Failed(error.message().to_owned()))),
            }
        });
    };

    view! {
        <form class="settings-form" on:submit=save>
            <div class="settings-avatar">
                {move || view! { <Avatar name=name.get() email=shell.settings.get().email size=56 /> }}
                <p class="form-hint">{move || t("settings.profile.avatar_hint")}</p>
            </div>
            <label class="form-field">
                <span>{move || t("settings.profile.name")}</span>
                <input class="field" maxlength="60" prop:value=move || name.get()
                    on:input=move |event| name.set(event_target_value(&event)) />
            </label>
            <label class="form-field">
                <span>{move || t("settings.profile.email")}</span>
                <input class="field" type="email" prop:value=move || email.get()
                    on:input=move |event| email.set(event_target_value(&event)) />
            </label>
            {status_view(status)}
            <div class="settings-actions">
                <button type="submit" class="button button--primary">
                    {move || t("settings.profile.save")}
                </button>
            </div>
        </form>
    }
}

#[component]
fn AssistantForm() -> impl IntoView {
    let shell = expect_context::<Shell>();
    let current = shell.settings.get_untracked();
    let key = RwSignal::new(String::new());
    let model = RwSignal::new(current.ai_model.unwrap_or_default());
    let models = RwSignal::new(Vec::<AiModelDto>::new());
    let status = RwSignal::new(None::<Status>);
    let has_key = move || shell.settings.with(|settings| settings.has_api_key);
    let typed_key = move || {
        let key = key.get_untracked();
        (!key.trim().is_empty()).then_some(Secret(key))
    };

    let load = move || {
        status.set(Some(Status::Busy));
        let message = ListModels {
            api_key: typed_key(),
        };
        spawn_local(async move {
            match ipc::send(message).await {
                Ok(list) => {
                    models.set(list);
                    status.set(None);
                }
                Err(error) => status.set(Some(Status::Failed(error.message().to_owned()))),
            }
        });
    };

    // Con una clave guardada, la lista se carga sola al abrir Ajustes › Asistente IA.
    Effect::new(move |previous: Option<()>| {
        if previous.is_none() && has_key() && models.with(Vec::is_empty) {
            load();
        }
    });

    let save = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        status.set(Some(Status::Busy));
        let chosen = model.get_untracked();
        let previous = shell.settings.get_untracked();
        // La ventana de contexto sale de la lista; sin lista se conserva la del mismo modelo.
        let context_length = models
            .with_untracked(|list| {
                list.iter()
                    .find(|item| item.id == chosen)
                    .and_then(|item| item.context_length)
            })
            .or_else(|| {
                (previous.ai_model.as_deref() == Some(chosen.as_str()))
                    .then_some(previous.context_length)
                    .flatten()
            });
        let message = SaveAiSettings {
            model: Some(chosen),
            context_length,
            api_key: typed_key(),
        };
        spawn_local(async move {
            match ipc::send(message).await {
                Ok(()) => {
                    key.set(String::new());
                    shell.reload();
                    status.set(Some(Status::Done("settings.assistant.saved")));
                }
                Err(error) => status.set(Some(Status::Failed(error.message().to_owned()))),
            }
        });
    };

    let forget = move |_| {
        spawn_local(async move {
            match ipc::send(ForgetApiKey).await {
                Ok(()) => {
                    shell.reload();
                    status.set(Some(Status::Done("settings.assistant.key_removed")));
                }
                Err(error) => status.set(Some(Status::Failed(error.message().to_owned()))),
            }
        });
    };

    view! {
        <form class="settings-form" on:submit=save>
            <p class="form-hint">{move || t("settings.assistant.hint")}</p>
            <label class="form-field">
                <span>{move || t("settings.assistant.api_key")}</span>
                <input class="field" type="password" autocomplete="off"
                    placeholder=move || if has_key() {
                        t("settings.assistant.api_key_saved")
                    } else {
                        "sk-or-…"
                    }
                    prop:value=move || key.get()
                    on:input=move |event| key.set(event_target_value(&event)) />
            </label>
            <div class="settings-row">
                <button type="button" class="button" on:click=move |_| load()>
                    {move || t("settings.assistant.load_models")}
                </button>
                <Show when=has_key>
                    <button type="button" class="button button--ghost" on:click=forget>
                        {move || t("settings.assistant.forget_key")}
                    </button>
                </Show>
            </div>
            <label class="form-field">
                <span>{move || t("settings.assistant.model")}</span>
                {move || {
                    if models.with(Vec::is_empty) {
                        view! {
                            <input class="field" placeholder="proveedor/modelo"
                                prop:value=move || model.get()
                                on:input=move |event| model.set(event_target_value(&event)) />
                            <span class="form-hint">
                                {move || t("settings.assistant.load_hint")}
                            </span>
                        }
                        .into_any()
                    } else {
                        view! {
                            <select class="field" prop:value=move || model.get()
                                on:change=move |event| model.set(event_target_value(&event))>
                                <option value="">{move || t("settings.assistant.choose_model")}</option>
                                {models.get().into_iter().map(|item| {
                                    let label = match item.context_length {
                                        Some(tokens) => format!("{} · {} k", item.name, tokens / 1000),
                                        None => item.name.clone(),
                                    };
                                    view! { <option value=item.id.clone()>{label}</option> }
                                }).collect_view()}
                            </select>
                        }
                        .into_any()
                    }
                }}
            </label>
            {status_view(status)}
            <div class="settings-actions">
                <button type="submit" class="button button--primary">
                    {move || t("settings.assistant.save")}
                </button>
            </div>
        </form>
    }
}

#[component]
pub fn SettingsDialog() -> impl IntoView {
    let shell = expect_context::<Shell>();
    let dialog_ref = NodeRef::<leptos::html::Div>::new();
    let close = move || {
        shell.dialog.set(None);
        // Descartar la previsualización de controles que no se llegaron a guardar.
        shell.apply_current();
    };
    let escape = window_event_listener(leptos::ev::keydown, move |event| {
        if event.key() == "Escape" {
            close();
        }
    });
    on_cleanup(move || escape.remove());

    // Foco inicial dentro del diálogo; las pestañas se recorren con flechas.
    Effect::new(move |_| {
        request_animation_frame(move || {
            if let Some(dialog) = dialog_ref.try_get_untracked().flatten() {
                let _ = dialog.focus();
            }
        });
    });

    let tab_button = move |tab: Tab| {
        let key = tab.label_key();
        view! {
            <button type="button" role="tab" class="settings-tab"
                id=tab.id()
                aria-controls="settings-panel"
                aria-selected=move || (shell.dialog.get() == Some(tab)).to_string()
                tabindex=move || if shell.dialog.get() == Some(tab) { "0" } else { "-1" }
                on:click=move |_| shell.dialog.set(Some(tab))>
                {move || t(key)}
            </button>
        }
    };
    let tab = Memo::new(move |_| shell.dialog.get().unwrap_or(Tab::General));
    let tab_keys = move |event: leptos::ev::KeyboardEvent| {
        let current = tab.get_untracked();
        let index = Tab::ALL
            .iter()
            .position(|candidate| *candidate == current)
            .unwrap_or(0);
        let last = Tab::ALL.len() - 1;
        let next = match event.key().as_str() {
            "ArrowRight" | "ArrowDown" => Tab::ALL[(index + 1) % Tab::ALL.len()],
            "ArrowLeft" | "ArrowUp" => Tab::ALL[(index + last) % Tab::ALL.len()],
            "Home" => Tab::ALL[0],
            "End" => Tab::ALL[last],
            _ => return,
        };
        event.prevent_default();
        shell.dialog.set(Some(next));
        request_animation_frame(move || {
            let Some(document) = web_sys::window().and_then(|window| window.document()) else {
                return;
            };
            if let Some(element) = document
                .get_element_by_id(next.id())
                .and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok())
            {
                let _ = element.focus();
            }
        });
    };

    view! {
        <div class="wz-backdrop">
            <div class="wz settings-dialog" role="dialog" aria-modal="true"
                tabindex="-1" node_ref=dialog_ref
                on:keydown=crate::features::wizard::dialog::tab_trap(dialog_ref)
                aria-label=move || t("settings.title")>
                <div class="settings-header">
                    <h2>{move || t("settings.title")}</h2>
                    <button type="button" class="icon-button"
                        aria-label=move || t("settings.close") on:click=move |_| close()>
                        {crate::features::wizard::dialog::close_icon()}
                    </button>
                </div>
                <div class="settings-tabs" role="tablist"
                    aria-label=move || t("settings.title") on:keydown=tab_keys>
                    {Tab::ALL.into_iter().map(tab_button).collect_view()}
                </div>
                <div id="settings-panel" role="tabpanel"
                    aria-labelledby=move || tab.get().id()>
                    {move || match tab.get() {
                        Tab::General => view! { <GeneralForm /> }.into_any(),
                        Tab::Editor => view! { <EditorForm /> }.into_any(),
                        Tab::Profile => view! { <ProfileForm /> }.into_any(),
                        Tab::Assistant => view! { <AssistantForm /> }.into_any(),
                    }}
                </div>
            </div>
        </div>
    }
}
