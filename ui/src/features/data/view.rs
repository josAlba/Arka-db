// SPDX-License-Identifier: GPL-3.0-or-later

//! Panel modal de datos de una tabla (F-08).
//!
//! Pide páginas con `data.page`, mantiene un borrador local por fila y aplica los cambios con
//! `data.apply`. El SQL por clave primaria, la transacción, la política de solo lectura y la
//! confirmación tipada son responsabilidad del backend; aquí solo se presentan y se piden.

use crate::features::map::glyphs;
use arka_db_contract::catalog::TableDto;
use arka_db_contract::data::{DataApply, DataApplyResultDto, DataPageDto, DataPageQuery};
use arka_db_contract::query::{CellValueDto, ColumnMetaDto};
use leptos::html::{Div, Input};
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

use super::model::{
    cell_kind, cell_text, cell_tone, confirmation_required, confirmation_satisfied, editability,
    editor_kind, format_count, input_text, known_total, next_sort, page_summary, parse_cell_input,
    previous_page_offset, primary_key, result_label, sort_aria, sort_label, DataIssue, Draft,
    Editability, RowDraft, Sort, PAGE_SIZE,
};
use crate::features::keys::modal_open;
use crate::features::map::Workspace;
use crate::features::settings::Shell;
use crate::features::tree::model::TableRef;
use crate::i18n::{t, tf};
use crate::ipc;

/// Celda que se está editando en este momento.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Editing {
    row: usize,
    column: usize,
}

/// Datos de la conexión que condicionan la edición.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ConnectionInfo {
    name: String,
    read_only: bool,
    production: bool,
}

impl ConnectionInfo {
    fn locked(connection: &str) -> Self {
        Self {
            name: connection.to_owned(),
            read_only: true,
            production: false,
        }
    }
}

/// Señales de la vista. Es `Copy`, así que viaja por closures y tareas asíncronas.
#[derive(Clone, Copy)]
struct DataRuntime {
    page: RwSignal<Option<DataPageDto>>,
    loading: RwSignal<bool>,
    load_error: RwSignal<Option<DataIssue>>,
    offset: RwSignal<u32>,
    sort: RwSignal<Option<Sort>>,
    /// Página y orden pedidos por última vez; `offset` y `sort` son los de las filas visibles, así
    /// que un cambio de página fallido no renumera lo que se ve.
    target: StoredValue<(u32, Option<Sort>)>,
    total: RwSignal<Option<u64>>,
    /// Cambia con la tabla: la respuesta de `data.apply` de otra tabla se ignora.
    table_epoch: StoredValue<u64>,
    /// Texto con el que se abrió la celda; si no ha cambiado no hay nada que perder.
    edit_initial: StoredValue<(String, bool)>,
    seq: RwSignal<u64>,
    draft: RwSignal<Draft>,
    editing: RwSignal<Option<Editing>>,
    edit_text: RwSignal<String>,
    edit_null: RwSignal<bool>,
    edit_error: RwSignal<Option<String>>,
    confirm_delete: RwSignal<Option<usize>>,
    apply_busy: RwSignal<bool>,
    apply_error: RwSignal<Option<DataIssue>>,
    apply_result: RwSignal<Option<DataApplyResultDto>>,
    confirm_typed: RwSignal<String>,
    notice: RwSignal<Option<String>>,
}

impl DataRuntime {
    fn new() -> Self {
        Self {
            page: RwSignal::new(None),
            loading: RwSignal::new(false),
            load_error: RwSignal::new(None),
            offset: RwSignal::new(0),
            sort: RwSignal::new(None),
            target: StoredValue::new((0, None)),
            total: RwSignal::new(None),
            table_epoch: StoredValue::new(0),
            edit_initial: StoredValue::new((String::new(), false)),
            seq: RwSignal::new(0),
            draft: RwSignal::new(Draft::default()),
            editing: RwSignal::new(None),
            edit_text: RwSignal::new(String::new()),
            edit_null: RwSignal::new(false),
            edit_error: RwSignal::new(None),
            confirm_delete: RwSignal::new(None),
            apply_busy: RwSignal::new(false),
            apply_error: RwSignal::new(None),
            apply_result: RwSignal::new(None),
            confirm_typed: RwSignal::new(String::new()),
            notice: RwSignal::new(None),
        }
    }

    /// Vacía todo lo que depende de la tabla seleccionada (borrador incluido).
    fn reset(self) {
        self.page.set(None);
        self.loading.set(false);
        self.load_error.set(None);
        self.offset.set(0);
        self.sort.set(None);
        self.target.set_value((0, None));
        self.total.set(None);
        self.table_epoch
            .update_value(|epoch| *epoch = epoch.wrapping_add(1));
        self.seq.update(|seq| *seq = seq.wrapping_add(1));
        self.draft.update(Draft::clear);
        self.editing.set(None);
        self.edit_text.set(String::new());
        self.edit_null.set(false);
        self.edit_error.set(None);
        self.confirm_delete.set(None);
        self.apply_busy.set(false);
        self.apply_error.set(None);
        self.apply_result.set(None);
        self.confirm_typed.set(String::new());
        self.notice.set(None);
    }

    /// Pide la página actual. Las respuestas viejas se descartan con `seq`.
    fn load(self, workspace: Workspace) {
        let Some(table) = workspace.selected.get_untracked() else {
            return;
        };
        let sequence = self.seq.get_untracked().wrapping_add(1);
        self.seq.set(sequence);
        self.loading.set(true);
        self.load_error.set(None);

        let (offset, sort) = self.target.get_value();
        let query = DataPageQuery {
            connection: table.db.connection.clone(),
            database: table.db.database.clone(),
            schema: table.schema.clone(),
            table: table.table.clone(),
            limit: PAGE_SIZE,
            offset,
            order_by: sort.as_ref().map(|sort| sort.column.clone()),
            descending: sort.as_ref().is_some_and(|sort| sort.descending),
        };

        spawn_local(async move {
            let result = ipc::data_page(query).await;
            if self.seq.try_get_untracked() != Some(sequence) {
                return;
            }
            self.loading.set(false);
            match result {
                Ok(page) => {
                    // Tras borrar la última fila de una página, retrocede en vez de mostrar
                    // un vacío que no existe.
                    if page.rows.is_empty() && offset > 0 {
                        let previous = previous_page_offset(offset).unwrap_or_default();
                        self.target.set_value((previous, sort));
                        self.load(workspace);
                        return;
                    }
                    self.offset.set(offset);
                    self.sort.set(sort);
                    self.total
                        .update(|total| *total = known_total(*total, page.total));
                    self.page.set(Some(page));
                }
                Err(error) => self
                    .load_error
                    .set(Some(DataIssue::new(error.code(), error.message()))),
            }
        });
    }

    fn change_sort(self, workspace: Workspace, column: &str) {
        if self.navigation_locked() {
            self.notice.set(Some(t("data.locked.sort").to_owned()));
            return;
        }
        let next = next_sort(self.sort.get_untracked().as_ref(), column);
        self.target.set_value((0, Some(next)));
        self.load(workspace);
    }

    fn previous_page(self, workspace: Workspace) {
        if self.navigation_locked() {
            self.notice.set(Some(t("data.locked.page").to_owned()));
            return;
        }
        let Some(offset) = previous_page_offset(self.offset.get_untracked()) else {
            return;
        };
        self.target.set_value((offset, self.sort.get_untracked()));
        self.load(workspace);
    }

    fn next_page(self, workspace: Workspace) {
        if self.navigation_locked() {
            self.notice.set(Some(t("data.locked.page").to_owned()));
            return;
        }
        let next = self
            .page
            .with_untracked(|page| page.as_ref().and_then(|page| page.next_offset));
        let Some(next) = next else {
            return;
        };
        self.target.set_value((next, self.sort.get_untracked()));
        self.load(workspace);
    }

    fn refresh(self, workspace: Workspace) {
        if self.navigation_locked() {
            self.notice.set(Some(t("data.locked.refresh").to_owned()));
            return;
        }
        self.apply_result.set(None);
        self.apply_error.set(None);
        self.notice.set(None);
        self.target
            .set_value((self.offset.get_untracked(), self.sort.get_untracked()));
        self.load(workspace);
    }

    /// `true` si salir de la tabla perdería algo: borrador o una celda con texto cambiado.
    fn has_unsaved(self) -> bool {
        let typing = self.editing.with(Option::is_some)
            && self.edit_initial.with_value(|(text, null)| {
                self.edit_text.with(|now| now != text) || self.edit_null.get() != *null
            });
        typing || !self.draft.with(Draft::is_empty)
    }

    fn navigation_locked(self) -> bool {
        !self.draft.with_untracked(|draft| draft.is_empty())
            || self.editing.get_untracked().is_some()
            || self.apply_busy.get_untracked()
    }

    /// Abre el editor de una celda. Si había otra a medias, primero guarda en el borrador lo
    /// escrito; con un valor no válido se queda en ella y muestra el error.
    fn begin_edit(self, workspace: Workspace, row: usize, column: usize, value: &CellValueDto) {
        if self.editing.get_untracked().is_some() {
            self.commit_edit(workspace);
            if self.editing.get_untracked().is_some() {
                return;
            }
        }
        self.edit_initial
            .set_value((input_text(value), matches!(value, CellValueDto::Null)));
        self.edit_text.set(input_text(value));
        self.edit_null.set(matches!(value, CellValueDto::Null));
        self.edit_error.set(None);
        self.editing.set(Some(Editing { row, column }));
    }

    fn cancel_edit(self) {
        self.editing.set(None);
        self.edit_text.set(String::new());
        self.edit_null.set(false);
        self.edit_error.set(None);
    }

    fn commit_edit(self, workspace: Workspace) {
        let Some(editing) = self.editing.get_untracked() else {
            return;
        };
        let Some(page) = self.page.get_untracked() else {
            return;
        };
        let Some(column) = page.columns.get(editing.column).cloned() else {
            self.cancel_edit();
            return;
        };
        let Some(values) = page.rows.get(editing.row).cloned() else {
            self.cancel_edit();
            return;
        };

        let value = if self.edit_null.get_untracked() {
            CellValueDto::Null
        } else {
            match parse_cell_input(
                editor_kind(
                    &column.data_type,
                    values.get(editing.column).unwrap_or(&CellValueDto::Null),
                ),
                &self.edit_text.get_untracked(),
            ) {
                Ok(value) => value,
                Err(message) => {
                    self.edit_error.set(Some(message.to_owned()));
                    return;
                }
            }
        };
        if matches!(value, CellValueDto::Null) && !column.nullable {
            self.edit_error.set(Some(t("data.not_nullable").to_owned()));
            return;
        }

        let Some(table) = workspace.selected.get_untracked() else {
            return;
        };
        let keys = primary_key_of(workspace, &table);
        let columns = page.columns.clone();
        let mut result = Ok(());
        self.draft.update(|draft| {
            result = draft.set_cell(editing.row, &columns, &values, &keys, &column.name, value);
        });
        match result {
            Ok(()) => {
                self.cancel_edit();
                self.notice.set(None);
            }
            Err(error) => self.edit_error.set(Some(error.message().to_owned())),
        }
    }

    fn request_delete(self, row: usize) {
        if self
            .editing
            .get_untracked()
            .is_some_and(|editing| editing.row == row)
        {
            self.cancel_edit();
        }
        self.confirm_delete.set(Some(row));
    }

    fn confirm_delete_row(self, workspace: Workspace) {
        let Some(row) = self.confirm_delete.get_untracked() else {
            return;
        };
        let Some(page) = self.page.get_untracked() else {
            self.confirm_delete.set(None);
            return;
        };
        let Some(values) = page.rows.get(row).cloned() else {
            self.confirm_delete.set(None);
            return;
        };
        let Some(table) = workspace.selected.get_untracked() else {
            self.confirm_delete.set(None);
            return;
        };
        let keys = primary_key_of(workspace, &table);
        let columns = page.columns.clone();
        let mut result = Ok(());
        self.draft.update(|draft| {
            result = draft.delete(row, &columns, &values, &keys);
        });
        match result {
            Ok(()) => {
                self.confirm_delete.set(None);
                self.editing.set(None);
                self.notice.set(Some(t("data.row.marked_live").to_owned()));
            }
            Err(error) => {
                self.confirm_delete.set(None);
                self.notice.set(Some(error.message().to_owned()));
            }
        }
    }

    fn discard(self) {
        self.draft.update(Draft::clear);
        self.cancel_edit();
        self.confirm_delete.set(None);
        self.apply_error.set(None);
        self.notice.set(None);
    }

    fn apply(self, workspace: Workspace) {
        if self.apply_busy.get_untracked() {
            return;
        }
        let Some(table) = workspace.selected.get_untracked() else {
            return;
        };
        if self.editing.get_untracked().is_some() {
            self.notice.set(Some(t("data.apply_cell_first").to_owned()));
            return;
        }
        let changes = self.draft.get_untracked();
        if changes.is_empty() {
            self.apply_error
                .set(Some(DataIssue::new("data.no-changes", "")));
            return;
        }

        let info = connection_info(workspace, &table.db.connection);
        if info.read_only {
            self.apply_error.set(Some(DataIssue::new(
                "data.read-only",
                t("data.read_only_connection"),
            )));
            return;
        }
        let typed = self.confirm_typed.get_untracked();
        if !confirmation_satisfied(info.production, &info.name, &typed) {
            self.apply_error
                .set(Some(DataIssue::new("data.confirmation-required", "")));
            return;
        }

        let message = DataApply {
            connection: table.db.connection.clone(),
            database: table.db.database.clone(),
            schema: table.schema.clone(),
            table: table.table.clone(),
            changes: changes.changes(),
            confirm_typed: info
                .production
                .then(|| typed.trim().to_owned())
                .filter(|typed| !typed.is_empty()),
        };
        let epoch = self.table_epoch.get_value();
        let deleted = changes.summary().deletes as u64;
        self.apply_busy.set(true);
        self.apply_error.set(None);
        self.apply_result.set(None);
        self.notice.set(None);

        spawn_local(async move {
            let result = ipc::data_apply(message).await;
            // Otra tabla (o la vista cerrada): ni su borrador ni su página son de esta respuesta.
            if self.table_epoch.try_get_value() != Some(epoch) {
                return;
            }
            self.apply_busy.set(false);
            match result {
                Ok(result) => {
                    self.apply_result.set(Some(result));
                    self.draft.update(Draft::clear);
                    self.total
                        .update(|total| *total = total.map(|total| total.saturating_sub(deleted)));
                    self.editing.set(None);
                    self.confirm_delete.set(None);
                    self.confirm_typed.set(String::new());
                    self.load(workspace);
                }
                Err(error) => {
                    self.apply_error
                        .set(Some(DataIssue::new(error.code(), error.message())));
                }
            }
        });
    }
}

fn cell_id(row: usize, column: usize) -> String {
    format!("data-cell-{row}-{column}")
}

/// Lleva el foco a una celda cuando el grid ya se ha repintado; fuera de rango no hace nada.
fn focus_cell(row: usize, column: usize) {
    request_animation_frame(move || {
        let cell = document()
            .get_element_by_id(&cell_id(row, column))
            .and_then(|cell| cell.dyn_into::<web_sys::HtmlElement>().ok());
        if let Some(cell) = cell {
            let _ = cell.focus();
        }
    });
}

/// Metadatos de la tabla seleccionada a partir del grafo ya cargado.
fn table_meta(workspace: Workspace, table: &TableRef) -> Option<TableDto> {
    workspace.graphs.with(|graphs| {
        graphs.get(&table.db).and_then(|graph| {
            graph
                .nodes
                .iter()
                .find(|node| node.schema == table.schema && node.table.name == table.table)
                .map(|node| node.table.clone())
        })
    })
}

fn primary_key_of(workspace: Workspace, table: &TableRef) -> Vec<String> {
    table_meta(workspace, table).map_or_else(Vec::new, |table| primary_key(&table))
}

fn connection_info(workspace: Workspace, connection: &str) -> ConnectionInfo {
    let unlocked = workspace.is_unlocked(connection);
    if let Some((name, read_only, environment)) = workspace.targets.with(|targets| {
        targets
            .get(connection)
            .map(|summary| (summary.name.clone(), summary.read_only, summary.environment))
    }) {
        return ConnectionInfo {
            name,
            // El perfil sigue en solo lectura; el desbloqueo de sesión lo anula para escribir.
            read_only: read_only && !unlocked,
            production: confirmation_required(environment),
        };
    }
    if let Some((name, read_only, environment)) = workspace.map.with(|map| {
        map.as_ref().and_then(|map| {
            map.servers
                .iter()
                .find(|server| server.id == connection)
                .map(|server| (server.name.clone(), server.read_only, server.environment))
        })
    }) {
        return ConnectionInfo {
            name,
            read_only: read_only && !unlocked,
            production: confirmation_required(environment),
        };
    }
    ConnectionInfo::locked(connection)
}

/// Valor que hay que pintar en una celda: el borrador manda sobre la página.
fn displayed_value(
    draft: Option<&RowDraft>,
    column: &str,
    value: &CellValueDto,
) -> (CellValueDto, bool) {
    match draft.and_then(|draft| {
        draft
            .changes
            .iter()
            .find(|change| change.column == column)
            .map(|change| change.value.clone())
    }) {
        Some(change) => (change, true),
        None => (value.clone(), false),
    }
}

/// Descripción de la PK de una fila para la confirmación de borrado.
fn primary_key_description(
    keys: &[String],
    columns: &[ColumnMetaDto],
    values: &[CellValueDto],
) -> String {
    keys.iter()
        .filter_map(|key| {
            let index = columns.iter().position(|column| &column.name == key)?;
            let value = values.get(index)?;
            Some(format!("{key} = {}", cell_text(value)))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[component]
pub fn DataSheet(on_close: Callback<()>) -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let shell = expect_context::<Shell>();
    let runtime = DataRuntime::new();
    let dialog_ref = NodeRef::<Div>::new();
    let editor_ref = NodeRef::<Input>::new();

    let info = Memo::new(move |_| {
        workspace.selected.with(|table| {
            table
                .as_ref()
                .map(|table| connection_info(workspace, &table.db.connection))
                .unwrap_or_else(|| ConnectionInfo::locked(""))
        })
    });
    let keys = Memo::new(move |_| {
        workspace.selected.with(|table| {
            table
                .as_ref()
                .map(|table| primary_key_of(workspace, table))
                .unwrap_or_default()
        })
    });
    let access = Memo::new(move |_| editability(info.get().read_only, &keys.get()));

    let close = move || on_close.run(());

    // El espacio de trabajo pregunta antes de navegar si aquí queda algo sin aplicar.
    Effect::new(move |_| workspace.data_dirty.set(runtime.has_unsaved()));
    on_cleanup(move || workspace.data_dirty.set(false));

    // Cambiar de tabla cierra el panel (si no hay selección) o limpia el borrador y recarga.
    let last_table = StoredValue::new(None::<TableRef>);
    Effect::new(move |_| {
        let current = workspace.selected.get();
        if current == last_table.get_value() {
            return;
        }
        last_table.set_value(current.clone());
        runtime.reset();
        match current {
            Some(_) => runtime.load(workspace),
            None => on_close.run(()),
        }
    });

    Effect::new(move |_| {
        request_animation_frame(move || {
            if let Some(dialog) = dialog_ref.try_get_untracked().flatten() {
                let _ = dialog.focus();
            }
        });
    });

    // Al abrir el editor de una celda, el foco va al input; nunca se depende del ratón.
    Effect::new(move |_| {
        if runtime.editing.get().is_some() {
            request_animation_frame(move || {
                if let Some(input) = editor_ref.try_get_untracked().flatten() {
                    let _ = input.focus();
                    input.select();
                }
            });
        }
    });

    let escape = window_event_listener(leptos::ev::keydown, move |event| {
        if event.key() != "Escape"
            || event.default_prevented()
            || modal_open()
            || workspace.overlay_open_untracked()
            || shell.overlay_open_untracked()
        {
            return;
        }
        if runtime.editing.get_untracked().is_some() {
            event.prevent_default();
            event.stop_propagation();
            runtime.cancel_edit();
        } else if runtime.confirm_delete.get_untracked().is_some() {
            event.prevent_default();
            event.stop_propagation();
            runtime.confirm_delete.set(None);
        } else {
            event.prevent_default();
            close();
        }
    });
    on_cleanup(move || escape.remove());

    let copy_sql = move |sql: String| {
        if let Some(window) = web_sys::window() {
            let _ = window.navigator().clipboard().write_text(&sql);
        }
    };

    let can_apply = move || {
        let summary = runtime.draft.get().summary();
        !summary.is_empty()
            && access.get().editable()
            && !runtime.apply_busy.get()
            && runtime.editing.get().is_none()
            && runtime.confirm_delete.get().is_none()
            && confirmation_satisfied(
                info.get().production,
                &info.get().name,
                &runtime.confirm_typed.get(),
            )
    };

    let navigation_locked = move || {
        !runtime.draft.get().is_empty()
            || runtime.editing.get().is_some()
            || runtime.apply_busy.get()
    };

    let permission_banner = move || match access.get() {
        Editability::Writable => None,
        Editability::ReadOnly => {
            Some((t("sidebar.read_only"), Editability::ReadOnly.explanation()))
        }
        Editability::NoPrimaryKey => Some((
            t("data.read_only_no_pk"),
            Editability::NoPrimaryKey.explanation(),
        )),
    };

    let table_body = move || {
        let Some(table) = workspace.selected.get() else {
            return view! {
                <div class="data-state">
                    <p>{move || t("data.no_table")}</p>
                </div>
            }
            .into_any();
        };

        let page = runtime.page.get();
        let draft = runtime.draft.get();
        let editing = runtime.editing.get();
        let keys = keys.get();
        let offset = runtime.offset.get();
        let offset_usize = offset as usize;
        let sort = runtime.sort.get();
        let editable = access.get().editable();
        let applying = runtime.apply_busy.get();

        let issue = runtime.load_error.get();
        let Some(page) = page else {
            if let Some(issue) = issue {
                return view! {
                    <div class="data-state data-state--fill data-state--error" role="alert">
                        <strong>{issue.title()}</strong>
                        <p>{issue.explanation()}</p>
                        <button type="button" class="button" on:click=move |_| runtime.load(workspace)>
                            {move || t("common.retry")}
                        </button>
                    </div>
                }
                .into_any();
            }
            if runtime.loading.get() {
                return view! {
                    <div class="data-state data-state--fill" role="status">
                        <p>{move || t("data.loading")}</p>
                    </div>
                }
                .into_any();
            }
            return view! {
                <div class="data-state data-state--fill">
                    <p>{move || t("data.empty")}</p>
                </div>
            }
            .into_any();
        };

        let error = issue.map(|issue| {
            view! {
                <div class="data-state data-state--error" role="alert">
                    <strong>{issue.title()}</strong>
                    <p>{issue.explanation()}</p>
                    <button type="button" class="button" on:click=move |_| runtime.load(workspace)>
                        {move || t("common.retry")}
                    </button>
                </div>
            }
            .into_any()
        });

        let summary = if runtime.loading.get() {
            t("common.refreshing").to_owned()
        } else {
            page_summary(offset, page.rows.len(), runtime.total.get())
        };

        let columns = page.columns.clone();
        let header = columns
            .iter()
            .map(|column| {
                let name = column.name.clone();
                let is_pk = keys.iter().any(|key| key == &name);
                let aria = sort_aria(sort.as_ref(), &name);
                let label = sort_label(sort.as_ref(), &name);
                let type_label = column.data_type.clone();
                let locked = navigation_locked();
                view! {
                    <th scope="col" aria-sort=aria class="data-grid__th">
                        <button
                            type="button"
                            class="data-grid__sort"
                            aria-label=tf("data.sort_by", &[("name", &name), ("type", &type_label)])
                            title=tf("data.type_title", &[("type", &type_label)])
                            disabled=locked
                            on:click=move |_| runtime.change_sort(workspace, &name)
                        >
                            <span class="data-grid__name">{label}</span>
                            <span class="data-grid__type">{type_label.clone()}</span>
                            {is_pk.then(|| view! {
                                <span class="data-grid__pk" aria-label=move || t("data.primary_key")>"PK"</span>
                            })}
                        </button>
                    </th>
                }
            })
            .collect_view();

        let rows = page
            .rows
            .iter()
            .cloned()
            .enumerate()
            .map(|(row_index, values)| {
                let draft_row = draft.row(row_index).cloned();
                let deleted = draft_row.as_ref().is_some_and(RowDraft::is_delete);
                let dirty = draft_row.is_some() && !deleted;
                let row_editing = editing.is_some_and(|editing| editing.row == row_index);
                let number = offset_usize + row_index + 1;
                let row_class = format!(
                    "data-row{}{}{}",
                    if dirty { " data-row--dirty" } else { "" },
                    if deleted { " data-row--delete" } else { "" },
                    if row_editing {
                        " data-row--editing"
                    } else {
                        ""
                    }
                );
                let selection = dirty || deleted || row_editing;
                let status = if deleted {
                    t("data.row.marked")
                } else if dirty {
                    t("data.row.dirty")
                } else if row_editing {
                    t("data.row.editing")
                } else {
                    t("data.row.clean")
                };

                let cells = columns
                    .iter()
                    .cloned()
                    .enumerate()
                    .map(|(column_index, column)| {
                        let is_pk = keys.iter().any(|key| key == &column.name);
                        let original = values
                            .get(column_index)
                            .cloned()
                            .unwrap_or(CellValueDto::Null);
                        let (value, changed) =
                            displayed_value(draft_row.as_ref(), &column.name, &original);
                        let is_editing = editing
                            == Some(Editing {
                                row: row_index,
                                column: column_index,
                            });
                        let kind = cell_kind(&column.data_type);
                        let editable_cell = editable && !deleted && !is_pk && !applying;
                        let title = if is_pk {
                            t("data.cell.pk").to_owned()
                        } else if !editable {
                            access
                                .get()
                                .explanation()
                                .unwrap_or(t("data.cell.not_editable"))
                                .to_owned()
                        } else if applying {
                            t("data.cell.applying").to_owned()
                        } else if deleted {
                            t("data.cell.deleted").to_owned()
                        } else {
                            tf("data.cell.edit_hint", &[("kind", kind.hint())])
                        };
                        let cell_class = format!(
                            "data-cell {}{}{}",
                            cell_tone(&value),
                            if changed { " is-changed" } else { "" },
                            if is_pk { " is-pk" } else { "" }
                        );
                        if is_editing {
                            let aria = tf(
                                "data.cell.edit_aria",
                                &[
                                    ("column", &column.name),
                                    ("number", &number.to_string()),
                                    ("kind", kind.hint()),
                                ],
                            );
                            let value_for_null = value.clone();
                            view! {
                                <td class="data-cell is-editing">
                                    <div class="data-cell-editor">
                                        <input
                                            node_ref=editor_ref
                                            class="data-cell-editor__input"
                                            type="text"
                                            inputmode=if kind.numeric() { "decimal" } else { "text" }
                                            autocomplete="off"
                                            spellcheck="false"
                                            aria-label=aria
                                            placeholder=kind.hint()
                                            prop:value=move || {
                                                if runtime.edit_null.get() {
                                                    String::new()
                                                } else {
                                                    runtime.edit_text.get()
                                                }
                                            }
                                            on:input=move |event| {
                                                runtime.edit_null.set(false);
                                                runtime
                                                    .edit_text
                                                    .set(event_target_value(&event));
                                                runtime.edit_error.set(None);
                                            }
                                            on:keydown=move |event| {
                                                match event.key().as_str() {
                                                    "Enter" => {
                                                        event.prevent_default();
                                                        event.stop_propagation();
                                                        runtime.commit_edit(workspace);
                                                        if runtime.editing.get_untracked().is_none() {
                                                            focus_cell(row_index, column_index);
                                                        }
                                                    }
                                                    "Escape" => {
                                                        event.prevent_default();
                                                        event.stop_propagation();
                                                        runtime.cancel_edit();
                                                        focus_cell(row_index, column_index);
                                                    }
                                                    _ => {}
                                                }
                                            }
                                        />
                                        <button
                                            type="button"
                                            class="data-cell-editor__null"
                                            aria-pressed=move || runtime.edit_null.get().to_string()
                                            aria-label=move || t("data.cell.null_title")
                                            title=move || t("data.cell.null")
                                            on:click=move |_| {
                                                let next = !runtime.edit_null.get_untracked();
                                                runtime.edit_null.set(next);
                                                runtime.edit_error.set(None);
                                                if next {
                                                    runtime.edit_text.set(String::new());
                                                } else {
                                                    runtime.edit_text.set(input_text(&value_for_null));
                                                }
                                            }
                                        >
                                            "∅"
                                        </button>
                                    </div>
                                    {move || runtime.edit_error.get().map(|message| view! {
                                        <span class="data-cell-editor__error" role="alert">{message}</span>
                                    })}
                                </td>
                            }
                            .into_any()
                        } else {
                            let value_for_edit = value.clone();
                            let value_for_key = value.clone();
                            view! {
                                <td
                                    id=cell_id(row_index, column_index)
                                    class=cell_class
                                    title=title
                                    tabindex=if editable_cell { "0" } else { "-1" }
                                    on:dblclick=move |_| {
                                        if editable_cell {
                                            runtime.begin_edit(workspace, row_index, column_index, &value_for_edit);
                                        }
                                    }
                                    on:keydown=move |event| {
                                        let (row, column) = match event.key().as_str() {
                                            "Enter" | "F2" => {
                                                event.prevent_default();
                                                if editable_cell {
                                                    runtime.begin_edit(workspace, row_index, column_index, &value_for_key);
                                                }
                                                return;
                                            }
                                            "ArrowUp" => (row_index.checked_sub(1), Some(column_index)),
                                            "ArrowDown" => (Some(row_index + 1), Some(column_index)),
                                            "ArrowLeft" => (Some(row_index), column_index.checked_sub(1)),
                                            "ArrowRight" => (Some(row_index), Some(column_index + 1)),
                                            _ => return,
                                        };
                                        event.prevent_default();
                                        if let (Some(row), Some(column)) = (row, column) {
                                            focus_cell(row, column);
                                        }
                                    }
                                >
                                    <span class=if changed {
                                        "data-cell__value is-changed"
                                    } else {
                                        "data-cell__value"
                                    }>
                                        {cell_text(&value)}
                                    </span>
                                    {changed.then(|| view! {
                                        <span class="data-cell__badge" aria-label=move || t("data.cell.changed")>"●"</span>
                                    })}
                                </td>
                            }
                            .into_any()
                        }
                    })
                    .collect_view();

                let request_delete = draft_row.as_ref().is_none_or(|draft| !draft.is_delete());
                view! {
                    <tr class=row_class aria-selected=selection.to_string() aria-label=status>
                        // El estado de la fila va en la celda de número: tinte de fondo más
                        // icono y etiqueta, nunca una barra lateral ni solo color.
                        <th scope="row" class="data-row__number">
                            {deleted.then(|| view! {
                                <span class="data-row__badge data-row__badge--delete">
                                    <svg class="data-row__icon" viewBox="0 0 16 16" width="11" height="11" aria-hidden="true">
                                        <path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.6 8.5h5.8l.6-8.5" />
                                    </svg>
                                    {move || t("data.row.delete_badge")}
                                </span>
                            })}
                            {dirty.then(|| view! {
                                <span class="data-row__badge data-row__badge--dirty">
                                    <svg class="data-row__icon" viewBox="0 0 16 16" width="11" height="11" aria-hidden="true">
                                        <path d="M3 13l1-3.5L11 2.5l2.5 2.5-7 7L3 13z" />
                                    </svg>
                                    {move || t("data.row.dirty_badge")}
                                </span>
                            })}
                            {(row_editing && !dirty && !deleted).then(|| view! {
                                <span class="data-row__badge data-row__badge--editing">
                                    <svg class="data-row__icon" viewBox="0 0 16 16" width="11" height="11" aria-hidden="true">
                                        <path d="M8 3v10M5.5 3h5M5.5 13h5" />
                                    </svg>
                                    {move || t("data.row.editing_badge")}
                                </span>
                            })}
                            <span class="data-row__index">{format_count(number as u64)}</span>
                        </th>
                        {cells}
                        <td class="data-cell data-cell--actions">
                            {if request_delete {
                                view! {
                                    <button
                                        type="button"
                                        class="button button--ghost data-row__action"
                                        disabled=!editable || applying
                                        title=if editable && !applying {
                                            t("data.row.delete_title")
                                        } else {
                                            t("data.row.disabled")
                                        }
                                        aria-label=tf("data.row.delete_aria", &[("number", &number.to_string())])
                                        on:click=move |_| runtime.request_delete(row_index)
                                    >
                                        {move || t("data.delete")}
                                    </button>
                                }
                                .into_any()
                            } else {
                                view! {
                                    <button
                                        type="button"
                                        class="button button--ghost data-row__action"
                                        disabled=applying
                                        title=move || t("data.row.unmark_title")
                                        aria-label=tf("data.row.unmark_aria", &[("number", &number.to_string())])
                                        on:click=move |_| {
                                            runtime.draft.update(|draft| draft.remove_row(row_index));
                                            runtime.notice.set(None);
                                        }
                                    >
                                        {move || t("data.unmark")}
                                    </button>
                                }
                                .into_any()
                            }}
                        </td>
                    </tr>
                }
            })
            .collect_view();

        let empty = page.rows.is_empty().then(|| {
            view! {
                <div class="data-state" role="status">
                    <strong>{move || t("data.page.no_rows")}</strong>
                    <p>{move || t("data.page.empty")}</p>
                    <button type="button" class="button" on:click=move |_| runtime.refresh(workspace)>
                        {move || t("common.refresh")}
                    </button>
                </div>
            }
            .into_any()
        });

        let previous = previous_page_offset(offset);
        let next = page.next_offset;
        let locked = navigation_locked();

        view! {
            <div class="data-body">
                <div class="data-toolbar">
                    <div class="data-toolbar__group">
                        <span class="data-summary arka-mono" role="status" aria-live="polite">
                            {summary}
                        </span>
                        <span class="data-toolbar__db" title=format!("{}.{}", table.db.database, table.schema)>
                            {format!("{}.{}.{}", table.db.database, table.schema, table.table)}
                        </span>
                    </div>
                    <div class="data-toolbar__group">
                        <button
                            type="button"
                            class="button button--ghost"
                            disabled=locked
                            title=if locked {
                                t("data.locked.refresh_title")
                            } else {
                                t("data.refresh_title")
                            }
                            on:click=move |_| runtime.refresh(workspace)
                        >
                            {move || t("common.refresh")}
                        </button>
                        <button
                            type="button"
                            class="button button--ghost"
                            disabled=locked || previous.is_none()
                            aria-label=move || t("data.page.previous_aria")
                            on:click=move |_| runtime.previous_page(workspace)
                        >
                            {glyphs::stroke(glyphs::ARROW_LEFT, 14)}
                            <span>{move || t("data.page.previous")}</span>
                        </button>
                        <button
                            type="button"
                            class="button button--ghost"
                            disabled=locked || next.is_none()
                            aria-label=move || t("data.page.next_aria")
                            on:click=move |_| runtime.next_page(workspace)
                        >
                            <span>{move || t("data.page.next")}</span>
                            {glyphs::stroke(glyphs::ARROW_RIGHT, 14)}
                        </button>
                    </div>
                </div>

                {runtime.notice.get().map(|notice| view! {
                    <p class="data-note" role="status">{notice}</p>
                })}

                {error}
                {empty}
                {(!page.rows.is_empty()).then(|| view! {
                    <div class="data-grid__scroll">
                        <table class="data-grid" aria-label=tf("data.grid_aria", &[("table", &table.table)])>
                            <thead>
                                <tr>
                                    <th scope="col" class="data-grid__th data-grid__th--number">"#"</th>
                                    {header}
                                    <th scope="col" class="data-grid__th data-grid__th--actions">{move || t("common.actions")}</th>
                                </tr>
                            </thead>
                            <tbody>{rows}</tbody>
                        </table>
                    </div>
                })}

                <div class="data-footnote">
                    <span>{tf("data.footnote.page", &[("size", &PAGE_SIZE.to_string())])} {runtime.total.get().map(|total| tf("data.footnote.total", &[("total", &format_count(total))])).unwrap_or_else(|| t("data.footnote.no_total").to_owned())}</span>
                    <span>{move || t("data.footnote.limits")}</span>
                </div>
            </div>
        }
        .into_any()
    };

    let draft_bar = move || {
        let summary = runtime.draft.get().summary();
        let production = info.get().production;
        let name = info.get().name;
        let typed = runtime.confirm_typed.get();
        let confirmed = confirmation_satisfied(production, &name, &typed);
        let apply_error = runtime.apply_error.get().map(|issue| {
            view! {
                <div class="data-apply-error" role="alert">
                    <strong>{issue.title()}</strong>
                    <span>{issue.explanation()}</span>
                </div>
            }
            .into_any()
        });
        let result = runtime.apply_result.get().map(|result| {
            let sql = result.sql_preview.clone();
            view! {
                <div class="data-result" role="status">
                    <div class="data-result__head">
                        <strong>{move || t("data.applied")}</strong>
                        <span>{result_label(result.affected)}</span>
                        <button
                            type="button"
                            class="button button--ghost"
                            on:click=move |_| copy_sql(sql.clone())
                        >
                            {move || t("data.copy_sql")}
                        </button>
                    </div>
                    <pre class="data-result__sql" aria-label=move || t("data.executed_sql")>{result.sql_preview.clone()}</pre>
                    <p class="data-result__hint">
                        {move || t("data.executed_sql_hint")}
                    </p>
                </div>
            }
            .into_any()
        });

        let confirmation = (production && !info.get().read_only).then(|| {
            view! {
                <label class="data-confirm-typed">
                    <span>{tf("migration.typed_prompt", &[("name", &name)])}</span>
                    <input
                        class="field"
                        type="text"
                        autocomplete="off"
                        prop:value=move || runtime.confirm_typed.get()
                        on:input=move |event| runtime.confirm_typed.set(event_target_value(&event))
                    />
                    <span class=if confirmed { "data-confirm-typed__ok" } else { "data-confirm-typed__pending" }>
                        {if confirmed { t("migration.confirm_valid") } else { t("migration.confirm_missing") }}
                    </span>
                </label>
            }
        });

        if summary.is_empty() && result.is_none() && apply_error.is_none() {
            return ().into_any();
        }

        let actions = (!summary.is_empty()).then(|| {
            view! {
                <div class="data-draft__bar">
                    <div class="data-draft__summary">
                        <strong>{summary.label()}</strong>
                        <span class="data-draft__hint">
                            {move || t("data.draft.hint")}
                        </span>
                    </div>
                    {confirmation}
                    <div class="data-draft__actions">
                        <button
                            type="button"
                            class="button button--ghost"
                            disabled=move || runtime.apply_busy.get()
                            on:click=move |_| runtime.discard()
                        >
                            {move || t("query.ai.discard")}
                        </button>
                        <button
                            type="button"
                            class="button button--primary"
                            disabled=move || !can_apply()
                            title=move || {
                                if runtime.apply_busy.get() {
                                    t("data.applying_changes")
                                } else if !confirmed {
                                    t("data.type_name")
                                } else {
                                    t("data.apply_title")
                                }
                            }
                            on:click=move |_| runtime.apply(workspace)
                        >
                            {move || if runtime.apply_busy.get() { t("data.applying") } else { t("data.apply") }}
                        </button>
                    </div>
                </div>
            }
        });

        view! {
            <div class="data-draft" role="region" aria-label=move || t("data.draft.aria")>
                {result}
                {apply_error}
                {actions}
            </div>
        }
        .into_any()
    };

    let delete_confirmation = move || {
        let Some(row) = runtime.confirm_delete.get() else {
            return ().into_any();
        };
        let Some(page) = runtime.page.get() else {
            return ().into_any();
        };
        let Some(values) = page.rows.get(row).cloned() else {
            return ().into_any();
        };
        let description = primary_key_description(&keys.get(), &page.columns, &values);
        view! {
            <div class="data-confirm" role="alertdialog" aria-label=move || t("data.delete.confirm_aria")>
                <div>
                    <strong>{move || t("data.delete.question")}</strong>
                    <p>
                        {if description.is_empty() {
                            t("data.delete.body").to_owned()
                        } else {
                            tf("data.delete.body_with", &[("description", &description)])
                        }}
                    </p>
                </div>
                <div class="data-confirm__actions">
                    <button
                        type="button"
                        class="button button--ghost"
                        on:click=move |_| runtime.confirm_delete.set(None)
                    >
                        {move || t("common.cancel")}
                    </button>
                    <button
                        type="button"
                        class="button button--danger"
                        on:click=move |_| runtime.confirm_delete_row(workspace)
                    >
                        {move || t("data.delete.mark")}
                    </button>
                </div>
            </div>
        }
        .into_any()
    };

    view! {
        // Es la pestaña «Datos», no un modal: el editor SQL sigue utilizable al lado.
        <div class="wz-backdrop data-backdrop">
            <div
                class="data-sheet"
                role="region"
                aria-labelledby="data-sheet-title"
                tabindex="-1"
                node_ref=dialog_ref
            >
                <header class="data-sheet__header">
                    <div class="data-sheet__title">
                        <h2 id="data-sheet-title" class="arka-name">
                            <span class="arka-sr-only">{move || t("data.sheet.title_prefix")}</span>
                            {move || {
                                workspace
                                    .selected
                                    .get()
                                    .map(|table| table.table)
                                    .unwrap_or_else(|| t("schema.tab.data").to_owned())
                            }}
                        </h2>
                        <p>
                            {move || {
                                workspace.selected.get().map(|table| {
                                    format!(
                                        "{} › {}.{}",
                                        info.get().name, table.db.database, table.schema
                                    )
                                })
                            }}
                        </p>
                    </div>
                    <div class="data-sheet__meta">
                        <span class=move || format!(
                            "data-access data-access--{}",
                            if info.get().read_only { "locked" } else { "writable" }
                        )>
                            {move || if info.get().read_only { t("sidebar.read_only") } else { t("data.editing_enabled") }}
                        </span>
                        <span class=move || format!(
                            "data-access data-access--{}",
                            if info.get().production { "prod" } else { "dev" }
                        )>
                            {move || if info.get().production { t("data.production") } else { t("data.not_production") }}
                        </span>
                        <button
                            type="button"
                            class="icon-button"
                            aria-label=move || t("data.close")
                            on:click=move |_| close()
                        >
                            {glyphs::stroke(glyphs::CLOSE, 16)}
                        </button>
                    </div>
                </header>

                {move || permission_banner().map(|(title, explanation)| view! {
                    <div class="data-banner" role="note">
                        <strong>{title}</strong>
                        <span>{explanation.unwrap_or("")}</span>
                    </div>
                })}

                {move || (info.get().production && !info.get().read_only).then(|| view! {
                    <div class="data-banner data-banner--prod" role="note">
                        <strong>{move || t("data.production")}</strong>
                        <span>{move || t("data.production_hint")}</span>
                    </div>
                })}

                <div class="data-sheet__content">{table_body}</div>
                {delete_confirmation}
                {draft_bar}
            </div>
        </div>
    }
}
