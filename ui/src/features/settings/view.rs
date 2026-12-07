// SPDX-License-Identifier: GPL-3.0-or-later

use arka_db_contract::assistant::{
    AiModelDto, ForgetApiKey, ListModels, SaveAiSettings, SaveProfile,
};
use arka_db_contract::connection::Secret;
use leptos::prelude::*;
use wasm_bindgen_futures::spawn_local;

use super::profile::{gravatar_url, initials};
use super::{Shell, Tab};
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
                Status::Busy => ("form-status", "status", "Un momento…".to_owned()),
                Status::Done(text) => ("form-status form-status--ok", "status", text.to_owned()),
                Status::Failed(message) => ("form-status form-status--error", "alert", message),
            };
            view! { <p class=class role=role>{text}</p> }
        })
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
                    status.set(Some(Status::Done("Perfil guardado")));
                }
                Err(error) => status.set(Some(Status::Failed(error.message().to_owned()))),
            }
        });
    };

    view! {
        <form class="settings-form" on:submit=save>
            <div class="settings-avatar">
                {move || view! { <Avatar name=name.get() email=shell.settings.get().email size=56 /> }}
                <p class="form-hint">
                    "El correo es opcional. Solo si lo rellenas se pide tu foto a Gravatar, enviando un hash del correo."
                </p>
            </div>
            <label class="form-field">
                <span>"Nombre"</span>
                <input class="field" maxlength="60" prop:value=move || name.get()
                    on:input=move |event| name.set(event_target_value(&event)) />
            </label>
            <label class="form-field">
                <span>"Correo (Gravatar)"</span>
                <input class="field" type="email" prop:value=move || email.get()
                    on:input=move |event| email.set(event_target_value(&event)) />
            </label>
            {status_view(status)}
            <div class="settings-actions">
                <button type="submit" class="button button--primary">"Guardar perfil"</button>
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
    let filter = RwSignal::new(String::new());
    let status = RwSignal::new(None::<Status>);
    let has_key = move || shell.settings.with(|settings| settings.has_api_key);
    let typed_key = move || {
        let key = key.get_untracked();
        (!key.trim().is_empty()).then_some(Secret(key))
    };

    let load = move |_| {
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
                    status.set(Some(Status::Done("Asistente guardado")));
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
                    status.set(Some(Status::Done("Clave borrada del llavero")));
                }
                Err(error) => status.set(Some(Status::Failed(error.message().to_owned()))),
            }
        });
    };

    let visible = move || {
        let needle = filter.get().to_lowercase();
        models.with(|list| {
            list.iter()
                .filter(|item| {
                    item.name.to_lowercase().contains(&needle)
                        || item.id.to_lowercase().contains(&needle)
                })
                .cloned()
                .collect::<Vec<_>>()
        })
    };

    view! {
        <form class="settings-form" on:submit=save>
            <p class="form-hint">
                "Opcional. Al preguntar se envían a OpenRouter tu mensaje y los nombres, tipos y claves de las tablas abiertas; nunca filas ni contraseñas de conexión. OpenRouter lo reenvía al proveedor del modelo y puede cobrarte."
            </p>
            <label class="form-field">
                <span>"Clave de API de OpenRouter"</span>
                <input class="field" type="password" autocomplete="off"
                    placeholder=move || if has_key() { "Guardada en el llavero" } else { "sk-or-…" }
                    prop:value=move || key.get()
                    on:input=move |event| key.set(event_target_value(&event)) />
            </label>
            <div class="settings-row">
                <button type="button" class="button" on:click=load>"Cargar modelos"</button>
                <Show when=has_key>
                    <button type="button" class="button button--ghost" on:click=forget>"Quitar clave"</button>
                </Show>
            </div>
            <label class="form-field">
                <span>"Modelo"</span>
                <input class="field" placeholder="proveedor/modelo" prop:value=move || model.get()
                    on:input=move |event| model.set(event_target_value(&event)) />
            </label>
            <Show when=move || !models.with(Vec::is_empty)>
                <input class="field" type="search" placeholder="Filtrar modelos"
                    aria-label="Filtrar modelos"
                    on:input=move |event| filter.set(event_target_value(&event)) />
                <div class="model-list" role="listbox" aria-label="Modelos">
                    <For each=visible key=|item| item.id.clone() children=move |item| {
                        let (id, selected_id) = (item.id.clone(), item.id.clone());
                        view! {
                            <button type="button" role="option" class="model-list__item"
                                aria-selected=move || (model.get() == selected_id).to_string()
                                on:click=move |_| model.set(id.clone())>
                                <span>{item.name}</span>
                                <span class="model-list__size">
                                    {item.context_length.map(|tokens| format!("{} k", tokens / 1000))}
                                </span>
                            </button>
                        }
                    } />
                </div>
            </Show>
            {status_view(status)}
            <div class="settings-actions">
                <button type="submit" class="button button--primary">"Guardar asistente"</button>
            </div>
        </form>
    }
}

#[component]
pub fn SettingsDialog() -> impl IntoView {
    let shell = expect_context::<Shell>();
    let close = move || shell.dialog.set(None);
    let escape = window_event_listener(leptos::ev::keydown, move |event| {
        if event.key() == "Escape" {
            close();
        }
    });
    on_cleanup(move || escape.remove());

    let tab_button = move |tab: Tab, label: &'static str| {
        view! {
            <button type="button" role="tab" class="settings-tab"
                aria-selected=move || (shell.dialog.get() == Some(tab)).to_string()
                on:click=move |_| shell.dialog.set(Some(tab))>
                {label}
            </button>
        }
    };
    let tab = Memo::new(move |_| shell.dialog.get());

    view! {
        <div class="wz-backdrop">
            <div class="wz" role="dialog" aria-modal="true" aria-label="Configuración">
                <div class="settings-header">
                    <h2>"Configuración"</h2>
                    <button type="button" class="icon-button" aria-label="Cerrar" on:click=move |_| close()>"✕"</button>
                </div>
                <div class="settings-tabs" role="tablist">
                    {tab_button(Tab::Profile, "Perfil")}
                    {tab_button(Tab::Assistant, "Asistente IA")}
                </div>
                {move || match tab.get() {
                    Some(Tab::Profile) => Some(view! { <ProfileForm /> }.into_any()),
                    Some(Tab::Assistant) => Some(view! { <AssistantForm /> }.into_any()),
                    None => None,
                }}
            </div>
        </div>
    }
}
