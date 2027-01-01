// SPDX-License-Identifier: GPL-3.0-or-later

//! Panel del asistente: conversación, contexto del esquema y círculo de uso.

use crate::features::map::glyphs;
use arka_db_contract::assistant::{
    AskAssistant, ChatMessageDto, ChatRoleDto, ContextPreviewDto, ContextTargetDto, PreviewContext,
};
use leptos::prelude::*;
use wasm_bindgen_futures::spawn_local;

use super::model::{context_usage, segments, Segment};
use crate::features::map::{QueryPlacement, Workspace};
use crate::features::resize::{Edge, PanelLimits, PanelResizer};
use crate::features::settings::{Shell, Tab};
use crate::i18n::{t, tf};
use crate::ipc;

const RING: f64 = 2.0 * std::f64::consts::PI * 9.0;

const ASSISTANT_LIMITS: PanelLimits = PanelLimits {
    min_width: 280.0,
    max_width: 900.0,
    min_height: 160.0,
    max_height: 620.0,
    default_width: 380.0,
    default_height: 240.0,
    width_fraction: 0.72,
    height_fraction: 0.60,
};

fn copy(text: &str) {
    if let Some(window) = web_sys::window() {
        let _ = window.navigator().clipboard().write_text(text);
    }
}

fn answer_view(content: &str) -> impl IntoView {
    segments(content)
        .into_iter()
        .map(|segment| match segment {
            Segment::Text(text) => view! { <p class="chat__text">{text}</p> }.into_any(),
            Segment::Code { language, code } => {
                let source = code.clone();
                view! {
                    <div class="chat__code">
                        <div class="chat__code-bar">
                            <span>{language}</span>
                            <button type="button" on:click=move |_| copy(&source)>{move || t("common.copy")}</button>
                        </div>
                        <pre><code>{code}</code></pre>
                    </div>
                }
                .into_any()
            }
        })
        .collect_view()
}

#[component]
pub fn AssistantPanel() -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let shell = expect_context::<Shell>();
    let messages = RwSignal::new(Vec::<ChatMessageDto>::new());
    let draft = RwSignal::new(String::new());
    let sending = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let preview = RwSignal::new(None::<ContextPreviewDto>);
    // Cambia al empezar de nuevo: las respuestas pendientes se descartan.
    let conversation = RwSignal::new(0_u32);

    let target = Memo::new(move |_| {
        workspace.open.get().map(|db| ContextTargetDto {
            table: workspace.selected.get().map(|table| table.table),
            connection: db.connection,
            database: db.database,
        })
    });
    let configured = Memo::new(move |_| {
        shell
            .settings
            .with(|settings| settings.has_api_key && settings.ai_model.is_some())
    });

    Effect::new(move |_| {
        let (open, wanted) = (shell.assistant_open.get(), target.get());
        preview.set(None);
        if !open || !ipc::is_tauri() {
            return;
        }
        spawn_local(async move {
            let result = ipc::send(PreviewContext {
                target: wanted.clone(),
            })
            .await;
            if target.try_get_untracked().as_ref() != Some(&wanted) {
                return;
            }
            match result {
                Ok(context) => preview.set(Some(context)),
                Err(failure) => error.set(Some(failure.message().to_owned())),
            }
        });
    });

    let usage = Memo::new(move |_| {
        let schema = preview.with(|preview| preview.as_ref().map_or(0, |p| p.estimated_tokens));
        let length = shell.settings.with(|settings| settings.context_length);
        messages.with(|messages| {
            draft.with(|draft| {
                let texts = messages
                    .iter()
                    .map(|message| message.content.as_str())
                    .chain([draft.as_str()]);
                context_usage(schema, texts, length)
            })
        })
    });

    let can_send =
        move || configured.get() && !sending.get() && !draft.with(|d| d.trim().is_empty());
    let submit = move || {
        if !can_send() {
            return;
        }
        let question = draft.get_untracked().trim().to_owned();
        draft.set(String::new());
        error.set(None);
        sending.set(true);
        messages.update(|list| {
            list.push(ChatMessageDto {
                role: ChatRoleDto::User,
                content: question.clone(),
            });
        });
        let request = AskAssistant {
            target: target.get_untracked(),
            messages: messages.get_untracked(),
        };
        let asked_in = conversation.get_untracked();
        spawn_local(async move {
            let result = ipc::send(request).await;
            if conversation.try_get_untracked().as_ref() != Some(&asked_in) {
                return;
            }
            sending.set(false);
            match result {
                Ok(answer) => messages.update(|list| {
                    list.push(ChatMessageDto {
                        role: ChatRoleDto::Assistant,
                        content: answer.text,
                    });
                }),
                Err(failure) => {
                    // La pregunta vuelve al cuadro para reintentar sin reescribirla.
                    messages.update(|list| {
                        list.pop();
                    });
                    draft.set(question);
                    error.set(Some(failure.message().to_owned()));
                }
            }
        });
    };
    let restart = move |_| {
        conversation.update(|n| *n += 1);
        messages.set(Vec::new());
        sending.set(false);
        error.set(None);
    };

    // Acoplado abajo (cuando la consulta va arriba) el separador vive en el borde superior;
    // a la derecha, en el borde izquierdo.
    let bottom = Memo::new(move |_| {
        workspace.open.with(Option::is_some)
            && workspace.query_visible.get()
            && workspace.query_placement.get() == QueryPlacement::Top
    });

    view! {
        <aside
            class="assistant"
            class:assistant--closed=move || !shell.assistant_open.get()
            aria-label=move || t("common.assistant")
            style=move || {
                format!(
                    "--assistant-width:{:.0}px;--assistant-height:{:.0}px",
                    workspace.assistant_width.get(),
                    workspace.assistant_height.get(),
                )
            }
            on:keydown=move |event| {
                if event.key() == "Escape" {
                    event.stop_propagation();
                    shell.assistant_open.set(false);
                }
            }
        >
            <Show when=move || !bottom.get()>
                <PanelResizer
                    edge=Signal::derive(|| Edge::Left)
                    size=workspace.assistant_width
                    limits=ASSISTANT_LIMITS
                    storage_key="arka.layout.assistant-width"
                    label="resize.assistant"
                />
            </Show>
            <Show when=move || bottom.get()>
                <PanelResizer
                    edge=Signal::derive(|| Edge::Top)
                    size=workspace.assistant_height
                    limits=ASSISTANT_LIMITS
                    storage_key="arka.layout.assistant-height"
                    label="resize.assistant"
                />
            </Show>
            <div class="assistant__header">
                <h2>
                    <svg class="assistant__spark" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
                        <path d="M8 1.5 9.4 6.6 14.5 8 9.4 9.4 8 14.5 6.6 9.4 1.5 8 6.6 6.6z" />
                    </svg>
                    {move || t("assistant.title")}
                </h2>
                <span class="assistant__model">{move || shell.settings.get().ai_model}</span>
                <button type="button" class="icon-button" title=move || t("assistant.new") aria-label=move || t("assistant.new") on:click=restart>{glyphs::stroke(glyphs::PLUS, 16)}</button>
                <button type="button" class="icon-button" aria-label=move || t("common.close") on:click=move |_| shell.assistant_open.set(false)>{glyphs::stroke(glyphs::CLOSE, 16)}</button>
            </div>

            <div class="assistant__chat" aria-live="polite">
                <Show when=move || !configured.get()>
                    <div class="assistant__setup">
                        <p>{move || t("assistant.setup")}</p>
                        <button type="button" class="button button--primary" on:click=move |_| shell.dialog.set(Some(Tab::Assistant))>
                            {move || t("assistant.configure")}
                        </button>
                    </div>
                </Show>
                <Show when=move || configured.get() && messages.with(Vec::is_empty)>
                    <p class="assistant__empty">{move || t("assistant.empty")}</p>
                </Show>
                {move || {
                    messages
                        .get()
                        .into_iter()
                        .map(|message| match message.role {
                            ChatRoleDto::User => {
                                view! { <div class="chat chat--user">{message.content}</div> }.into_any()
                            }
                            ChatRoleDto::Assistant => {
                                view! { <div class="chat chat--ai">{answer_view(&message.content)}</div> }.into_any()
                            }
                        })
                        .collect_view()
                }}
                <Show when=move || sending.get()>
                    <p class="assistant__thinking" role="status">{move || t("assistant.thinking")}</p>
                </Show>
                {move || error.get().map(|message| view! { <p class="form-status form-status--error" role="alert">{message}</p> })}
            </div>

            <div class="assistant__composer">
                <div class="assistant__chips">
                    {move || match target.get() {
                        Some(target) => view! {
                            <span class="chip">{target.database}</span>
                            {target.table.map(|table| view! { <span class="chip chip--table">{table}</span> })}
                        }
                        .into_any(),
                        None => view! { <span class="chip chip--muted">{move || t("assistant.no_db")}</span> }.into_any(),
                    }}
                </div>
                {move || preview.get().map(|context| view! {
                    <details class="assistant__preview">
                        <summary>
                            {tf(
                                "assistant.preview",
                                &[
                                    ("included", &context.tables_included.to_string()),
                                    ("total", &context.tables_total.to_string()),
                                ],
                            )}
                        </summary>
                        <pre>{context.text}</pre>
                    </details>
                })}
                <textarea
                    aria-label=move || t("assistant.message_aria")
                    placeholder=move || t("assistant.placeholder")
                    rows="3"
                    prop:value=move || draft.get()
                    on:input=move |event| draft.set(event_target_value(&event))
                    on:keydown=move |event| {
                        if event.key() == "Enter" && (event.ctrl_key() || event.meta_key()) {
                            event.prevent_default();
                            submit();
                        }
                    }
                ></textarea>
                <div class="assistant__actions">
                    <div
                        class=move || format!("context-ring {}", usage.get().level())
                        role="img"
                        title=move || {
                            let u = usage.get();
                            tf(
                                "assistant.context_title",
                                &[("used", &u.used.to_string()), ("limit", &u.limit.to_string())],
                            )
                        }
                        aria-label=move || {
                            tf("assistant.context_aria", &[("percent", &usage.get().percent.to_string())])
                        }
                    >
                        <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true">
                            <circle class="context-ring__track" cx="12" cy="12" r="9" />
                            <circle
                                class="context-ring__fill"
                                cx="12"
                                cy="12"
                                r="9"
                                transform="rotate(-90 12 12)"
                                stroke-dasharray=move || {
                                    format!("{:.2} {RING:.2}", RING * f64::from(usage.get().percent) / 100.0)
                                }
                            />
                        </svg>
                        <span>{move || format!("{} %", usage.get().percent)}</span>
                    </div>
                    <button type="button" class="button button--primary" disabled=move || !can_send() on:click=move |_| submit()>
                        {move || t("assistant.send")}
                    </button>
                </div>
            </div>
        </aside>
    }
}
