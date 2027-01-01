// SPDX-License-Identifier: GPL-3.0-or-later

//! Editor SQL con resaltado por dialecto y autocompletado.
//!
//! El `<textarea>` real es transparente y queda encima de un `<pre>` con los tokens. Así se
//! conserva el cursor, la selección nativa y el teclado, mientras el color lo pone el overlay.

use crate::features::map::glyphs;
use arka_db_contract::catalog::DatabaseDto;
use leptos::html::{Pre, Textarea};
use leptos::prelude::*;
use std::time::Duration;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::HtmlTextAreaElement;

use super::complete::{already_written, apply_suggestion, completion_prefix, suggest, Suggestion};
use super::dialect::SqlDialect;
use super::gutter::{line_class, line_states};
use super::highlight::{apply_statement_marks, highlight, Segment, TokenClass};
use crate::features::query::model::{
    query_escape, statement_state_label, statement_state_symbol, utf16_to_byte, QueryEscape,
    StatementMark,
};
pub use crate::features::query::model::{utf16_len, utf16_slice};
use crate::features::query::sql_text::splice;
use crate::i18n::t;

/// Estado compartido entre el editor y el panel de consulta.
#[derive(Clone, Copy)]
pub struct EditorState {
    pub text: RwSignal<String>,
    pub selection: RwSignal<String>,
    pub has_selection: RwSignal<bool>,
    /// Inicio de la selección en unidades UTF-16; base de las marcas al ejecutar solo eso.
    pub selection_start: RwSignal<usize>,
    pub dialect: RwSignal<SqlDialect>,
    /// Rango UTF-16 que hay que seleccionar y enseñar tras escribir texto desde fuera.
    pub reveal: RwSignal<Option<(usize, usize)>>,
}

impl EditorState {
    pub fn new(
        text: RwSignal<String>,
        selection: RwSignal<String>,
        has_selection: RwSignal<bool>,
        selection_start: RwSignal<usize>,
        dialect: RwSignal<SqlDialect>,
        reveal: RwSignal<Option<(usize, usize)>>,
    ) -> Self {
        Self {
            text,
            selection,
            has_selection,
            selection_start,
            dialect,
            reveal,
        }
    }

    fn clear_selection(self, position: usize) {
        self.has_selection.set(false);
        self.selection.set(String::new());
        self.selection_start.set(position);
    }
}

/// Sustituye `[start, end)` conservando el «deshacer» nativo del navegador.
///
/// `execCommand` está obsoleto, pero es lo único que apila la edición en el historial del
/// `<textarea>`. Devuelve `false` si el motor web no lo admite: quien llama usa `set_value`.
fn native_insert(textarea: &HtmlTextAreaElement, start: usize, end: usize, text: &str) -> bool {
    let Some(document) = textarea.owner_document() else {
        return false;
    };
    if textarea.read_only() {
        return false;
    }
    let _ = textarea.focus();
    let _ = textarea.set_selection_range(start as u32, end as u32);
    let command = if text.is_empty() {
        "delete"
    } else {
        "insertText"
    };
    js_sys::Reflect::get(&document, &JsValue::from_str("execCommand"))
        .ok()
        .and_then(|function| function.dyn_into::<js_sys::Function>().ok())
        .and_then(|function| {
            function
                .call3(
                    &document,
                    &JsValue::from_str(command),
                    &JsValue::FALSE,
                    &JsValue::from_str(text),
                )
                .ok()
        })
        .and_then(|done| done.as_bool())
        .unwrap_or(false)
}

/// Un panel oculto (`display: none`) no puede recibir el foco que `execCommand` necesita.
fn text_is_visible(textarea: &HtmlTextAreaElement) -> bool {
    textarea.offset_parent().is_some()
}

/// Deja el `<textarea>` con `next` tocando solo lo que cambia.
fn write_text(textarea: &HtmlTextAreaElement, next: &str) {
    let current = textarea.value();
    let (start, end, inserted) = splice(&current, next);
    if (start == end && inserted.is_empty()) || !native_insert(textarea, start, end, inserted) {
        textarea.set_value(next);
    }
    // Red de seguridad: el resultado siempre es el texto pedido.
    if textarea.value() != next {
        textarea.set_value(next);
    }
}

#[component]
pub fn SqlEditor(
    state: EditorState,
    database: Memo<Option<DatabaseDto>>,
    running: Signal<bool>,
    confirm_pending: Signal<bool>,
    marks: Signal<Vec<StatementMark>>,
    on_run: Callback<bool>,
    on_cancel: Callback<()>,
    on_clear_confirmation: Callback<()>,
) -> impl IntoView {
    let textarea_ref = NodeRef::<Textarea>::new();
    let highlight_ref = NodeRef::<Pre>::new();
    let gutter_ref = NodeRef::<leptos::html::Div>::new();

    let popup_open = RwSignal::new(false);
    let suggestions = RwSignal::new(Vec::<Suggestion>::new());
    let active = RwSignal::new(0_usize);
    let caret = RwSignal::new(0_usize);

    // NFR-13: por encima de 20 000 caracteres se degrada a texto plano para no bloquear la UI.
    const HIGHLIGHT_LIMIT: usize = 20_000;

    // Retardo del autocompletado automático: escribir rápido no recalcula sugerencias por
    // tecla. `Ctrl/Cmd + Espacio` sigue abriéndolo al instante.
    const COMPLETION_DELAY_MS: u64 = 120;
    let completion_timer = StoredValue::new(None::<TimeoutHandle>);
    let cancel_completion = move || {
        if let Some(handle) = completion_timer.get_value() {
            handle.clear();
        }
        completion_timer.set_value(None);
    };

    // El resaltado depende solo de texto y dialecto: ni el caret ni el estado de las sentencias
    // (que cambia varias veces por ejecución) vuelven a tokenizar el SQL.
    let tokens = Memo::new(move |_| {
        let dialect = state.dialect.get();
        state.text.with(|text| {
            if text.chars().count() > HIGHLIGHT_LIMIT {
                vec![Segment {
                    text: text.clone(),
                    class: TokenClass::Plain,
                    start: 0,
                    end: text.len(),
                    statement: None,
                }]
            } else {
                highlight(text, dialect)
            }
        })
    });
    let segments = Memo::new(move |_| {
        let end = state.text.with(String::len);
        // F-07.8: el estado de cada sentencia colorea el rango exacto del editor.
        let mut segments = state
            .text
            .with(|text| apply_statement_marks(text, tokens.get(), &marks.get()));
        // Mantiene visible la última línea aunque el texto termine en salto de línea.
        segments.push(Segment {
            text: "\u{200b}".to_owned(),
            class: TokenClass::Plain,
            start: end,
            end,
            statement: None,
        });
        segments
    });
    let gutter_lines = Memo::new(move |_| state.text.with(|text| line_states(text, &marks.get())));
    let line_count = Memo::new(move |_| {
        state
            .text
            .with(|text| text.bytes().filter(|byte| *byte == b'\n').count() + 1)
    });

    // `true` mientras el propio editor escribe: ese `input` no abre el autocompletado.
    let writing = StoredValue::new(false);

    // El textarea es la fuente de verdad mientras se escribe. Solo se escribe en el DOM cuando
    // el texto cambia por otra vía (abrir en el editor, IA, otra sesión). La selección anterior
    // era de otro texto: se olvida para que «Ejecutar selección» no lance SQL que ya no está.
    Effect::new(move |mounted: Option<()>| {
        let text = state.text.get();
        let reveal = state.reveal.get();
        let Some(textarea) = textarea_ref.get() else {
            return;
        };
        let external = textarea.value() != text;
        if external {
            if mounted.is_none() || !text_is_visible(&textarea) {
                textarea.set_value(&text);
            } else {
                writing.set_value(true);
                write_text(&textarea, &text);
                writing.set_value(false);
            }
        }
        if external || mounted.is_none() {
            let position = textarea.selection_end().ok().flatten().unwrap_or_default();
            let _ = textarea.set_selection_range(position, position);
            state.clear_selection(position as usize);
            caret.set(position as usize);
        }
        if let Some((start, end)) = reveal {
            state.reveal.set(None);
            let _ = textarea.focus();
            let _ = textarea.set_selection_range(start as u32, end as u32);
            let before = text.encode_utf16().take(start);
            let line = before.filter(|unit| *unit == u16::from(b'\n')).count();
            let lines = text.split('\n').count().max(1);
            let height = f64::from(textarea.scroll_height()) / lines as f64;
            textarea.set_scroll_top(((line as f64 - 1.0).max(0.0) * height) as i32);
            let selected = utf16_slice(&text, start, end);
            state.has_selection.set(!selected.is_empty());
            state.selection.set(selected.to_owned());
            state.selection_start.set(start);
            caret.set(end);
        }
    });

    let close_popup = move || {
        cancel_completion();
        popup_open.set(false);
        suggestions.set(Vec::new());
        active.set(0);
    };

    let sync_selection = move || {
        let Some(textarea) = textarea_ref.try_get_untracked().flatten() else {
            return;
        };
        let start = textarea
            .selection_start()
            .ok()
            .flatten()
            .unwrap_or_default() as usize;
        let end = textarea
            .selection_end()
            .ok()
            .flatten()
            .unwrap_or(start as u32) as usize;
        let text = state.text.get_untracked();
        let selected = utf16_slice(&text, start, end);
        state.has_selection.set(!selected.is_empty());
        state.selection.set(selected.to_owned());
        state.selection_start.set(start);
        caret.set(end);
    };

    let open_completion = move |manual: bool| {
        let sql = state.text.get_untracked();
        if sql.chars().count() > HIGHLIGHT_LIMIT {
            close_popup();
            return;
        }
        let position = caret.get_untracked();
        let prefix = completion_prefix(&sql, position);
        if !manual && prefix.chars().count() < 2 {
            close_popup();
            return;
        }

        let dialect = state.dialect.get_untracked();
        let list = database.with(|database| suggest(&sql, position, database.as_ref(), dialect));
        // Con la palabra ya entera y sin alternativas el popup solo estorbaría.
        let nothing_to_add = !manual
            && list.len() == 1
            && list
                .first()
                .is_some_and(|only| already_written(&sql, position, only));
        if list.is_empty() || nothing_to_add {
            close_popup();
            return;
        }

        suggestions.set(list);
        active.set(0);
        popup_open.set(true);
    };

    // Programa la apertura automática con un debounce corto; el atajo manual no pasa por aquí.
    let schedule_completion = move || {
        cancel_completion();
        if state.text.get_untracked().chars().count() > HIGHLIGHT_LIMIT {
            close_popup();
            return;
        }
        let Ok(handle) = set_timeout_with_handle(
            move || {
                completion_timer.set_value(None);
                open_completion(false);
            },
            Duration::from_millis(COMPLETION_DELAY_MS),
        ) else {
            return;
        };
        completion_timer.set_value(Some(handle));
    };

    on_cleanup(cancel_completion);

    // Escribe un texto nuevo desde el editor (sugerencia o tabulador) y deja el caret en su sitio.
    let write_at = move |textarea: &HtmlTextAreaElement, next: String, position: usize| {
        writing.set_value(true);
        write_text(textarea, &next);
        writing.set_value(false);
        let _ = textarea.set_selection_range(position as u32, position as u32);
        let _ = textarea.focus();
        state.text.set(next);
        caret.set(position);
        state.clear_selection(position);
        close_popup();
    };

    let insert_suggestion = move |suggestion: Suggestion| {
        let Some(textarea) = textarea_ref.try_get_untracked().flatten() else {
            close_popup();
            return;
        };
        let sql = state.text.get_untracked();
        let cursor = textarea.selection_end().ok().flatten().unwrap_or_default() as usize;
        let (next, position) = apply_suggestion(&sql, cursor, &suggestion);

        write_at(&textarea, next, position);
    };

    let insert_text = move |inserted: &str| {
        let Some(textarea) = textarea_ref.try_get_untracked().flatten() else {
            return;
        };
        let sql = state.text.get_untracked();
        let start = textarea
            .selection_start()
            .ok()
            .flatten()
            .unwrap_or_default() as usize;
        let end = textarea
            .selection_end()
            .ok()
            .flatten()
            .unwrap_or(start as u32) as usize;
        let start_byte = utf16_to_byte(&sql, start);
        let end_byte = utf16_to_byte(&sql, end.max(start));

        let mut next = String::with_capacity(sql.len() + inserted.len());
        next.push_str(&sql[..start_byte]);
        next.push_str(inserted);
        next.push_str(&sql[end_byte..]);
        let position = utf16_len(&sql[..start_byte]) + utf16_len(inserted);

        write_at(&textarea, next, position);
    };

    let on_scroll = move |_| {
        let Some(textarea) = textarea_ref.try_get_untracked().flatten() else {
            return;
        };
        let top = textarea.scroll_top();
        let left = textarea.scroll_left();
        if let Some(highlight) = highlight_ref.try_get_untracked().flatten() {
            highlight.set_scroll_top(top);
            highlight.set_scroll_left(left);
        }
        if let Some(gutter) = gutter_ref.try_get_untracked().flatten() {
            gutter.set_scroll_top(top);
        }
    };

    let on_input = move |event: leptos::ev::Event| {
        if writing.get_value() {
            return;
        }
        state.text.set(event_target_value(&event));
        sync_selection();
        schedule_completion();
    };

    let on_keydown = move |event: leptos::ev::KeyboardEvent| {
        let modifier = event.ctrl_key() || event.meta_key();
        let key = event.key();

        if modifier && (key == " " || key == "Space" || key == "Spacebar") {
            event.prevent_default();
            cancel_completion();
            open_completion(true);
            return;
        }

        if modifier && key == "Enter" {
            event.prevent_default();
            on_run.run(event.shift_key());
            return;
        }

        if key == "Escape" {
            // Nunca deja que el atajo global cierre la base desde el editor.
            event.stop_propagation();
            cancel_completion();
            if popup_open.get_untracked() {
                event.prevent_default();
                close_popup();
                return;
            }
            match query_escape(
                false,
                confirm_pending.get_untracked(),
                running.get_untracked(),
            ) {
                Some(QueryEscape::CancelConfirmation) => on_clear_confirmation.run(()),
                Some(QueryEscape::CancelRun) => on_cancel.run(()),
                None => return,
            }
            event.prevent_default();
            return;
        }

        if popup_open.get_untracked() {
            match key.as_str() {
                "ArrowDown" => {
                    event.prevent_default();
                    let length = suggestions.with(Vec::len);
                    if length > 0 {
                        active.update(|index| *index = (*index + 1) % length);
                    }
                }
                "ArrowUp" => {
                    event.prevent_default();
                    let length = suggestions.with(Vec::len);
                    if length > 0 {
                        active.update(|index| *index = (*index + length - 1) % length);
                    }
                }
                "Enter" | "Tab" => {
                    let suggestion =
                        suggestions.with(|list| list.get(active.get_untracked()).cloned());
                    let position = caret.get_untracked();
                    // La palabra ya está escrita: `Enter` es un salto de línea.
                    if key == "Enter"
                        && suggestion.as_ref().is_some_and(|suggestion| {
                            state
                                .text
                                .with_untracked(|sql| already_written(sql, position, suggestion))
                        })
                    {
                        close_popup();
                        return;
                    }
                    event.prevent_default();
                    if let Some(suggestion) = suggestion {
                        insert_suggestion(suggestion);
                    }
                }
                _ => {}
            }
            return;
        }

        if key == "Tab" && !event.shift_key() {
            event.prevent_default();
            insert_text("  ");
        }
    };

    view! {
        <div class="sql-editor">
            <div class="sql-editor__body">
                <div class="sql-editor__gutter" aria-hidden="true" node_ref=gutter_ref>
                    // F-07.8: cada sentencia marca su primera línea con icono y estado; las
                    // líneas que la continúan heredan el tono. El texto llega por la barra de
                    // estado del panel, así que el gutter es decorativo.
                    {move || {
                        let states = gutter_lines.get();
                        (1..=line_count.get())
                            .map(|line| {
                                let entry = states.get(line - 1).copied().unwrap_or_default();
                                let icon = entry
                                    .state
                                    .filter(|_| entry.starts)
                                    .map(statement_state_symbol)
                                    .unwrap_or("");
                                let title = entry
                                    .state
                                    .filter(|_| entry.starts)
                                    .map(statement_state_label)
                                    .unwrap_or("");
                                view! {
                                    <span class=line_class(entry) title=title>
                                        <span class="sql-gutter__icon">
                                            {(!icon.is_empty()).then(|| glyphs::symbol(icon, 11))}
                                        </span>
                                        <span>{line}</span>
                                    </span>
                                }
                            })
                            .collect_view()
                    }}
                </div>

                <div class="sql-editor__surface">
                    <pre
                        class="sql-editor__highlight"
                        aria-hidden="true"
                        node_ref=highlight_ref
                    >
                        {move || {
                            segments
                                .get()
                                .into_iter()
                                .map(|segment| {
                                    let class = segment.css_class();
                                    view! {
                                        <span class=class>
                                            {segment.text}
                                        </span>
                                    }
                                })
                                .collect_view()
                        }}
                    </pre>

                    <Show when=move || state.text.with(String::is_empty)>
                        <span class="sql-editor__empty" aria-hidden="true">
                            "SELECT * FROM …"
                        </span>
                    </Show>

                    <textarea
                        class="sql-editor__input"
                        node_ref=textarea_ref
                        spellcheck="false"
                        autocomplete="off"
                        wrap="off"
                        rows="8"
                        aria-label=move || t("editor.aria")
                        aria-controls="sql-editor-suggestions"
                        aria-autocomplete="list"
                        aria-busy=move || running.get().to_string()
                        readonly=move || running.get()
                        aria-activedescendant=move || {
                            popup_open
                                .get()
                                .then(|| format!("sql-editor-suggestion-{}", active.get()))
                        }
                        prop:value=move || state.text.get_untracked()
                        on:input=on_input
                        on:select=move |_| sync_selection()
                        on:keyup=move |_| sync_selection()
                        on:mouseup=move |_| sync_selection()
                        on:click=move |_| sync_selection()
                        on:scroll=on_scroll
                        on:keydown=on_keydown
                    ></textarea>
                </div>
            </div>

            <Show when=move || popup_open.get()>
                <ul
                    id="sql-editor-suggestions"
                    class="sql-editor__completion"
                    role="listbox"
                    aria-label=move || t("editor.suggestions")
                >
                    {move || {
                        suggestions
                            .get()
                            .into_iter()
                            .enumerate()
                            .map(|(index, suggestion)| {
                                let insert = suggestion.clone();
                                view! {
                                    <li
                                        id=format!("sql-editor-suggestion-{index}")
                                        class="sql-editor__option"
                                        role="option"
                                        aria-selected=move || {
                                            (active.get() == index).to_string()
                                        }
                                        on:mousedown=move |event| {
                                            event.prevent_default();
                                            insert_suggestion(insert.clone());
                                        }
                                        on:mousemove=move |_| active.set(index)
                                    >
                                        <span
                                            class="sql-editor__option-icon"
                                            aria-hidden="true"
                                        >
                                            {suggestion.kind.icon()}
                                        </span>
                                        <span class="sql-editor__option-label">
                                            {suggestion.label}
                                        </span>
                                        <span class="sql-editor__option-detail">
                                            {suggestion.detail}
                                        </span>
                                    </li>
                                }
                            })
                            .collect_view()
                    }}
                </ul>
            </Show>
        </div>
    }
}
