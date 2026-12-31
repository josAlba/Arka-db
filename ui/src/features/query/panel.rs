// SPDX-License-Identifier: GPL-3.0-or-later

//! Dock derecho de consulta (F-06 y F-07): editor, ejecución con streaming, cancelación y grid.
//!
//! El estado de cada base vive en una sesión que sobrevive al panel (#55); la ejecución real la
//! hace el motor por `dispatch_stream` y los `RowBatch` se pintan sin esperar al resumen final.

use crate::features::map::glyphs;
use arka_db_contract::assistant::SettingsDto;
use arka_db_contract::assistant::SqlRewriteSuggestionDto;
use arka_db_contract::catalog::DatabaseDto;
use arka_db_contract::query::{
    CellValueDto, ColumnMetaDto, QueryConfirmationDto, QueryPhaseDto, QueryPreviewDto,
    QueryStartedDto, QueryStatementDto, QuerySummaryDto, RowBatchDto, StatementKindDto,
    QUERY_FAILED, QUERY_FINISHED, QUERY_PHASE, QUERY_ROWS, QUERY_STARTED, QUERY_STATEMENT,
};
use arka_db_contract::{ErrorDto, StreamEvent};
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

use super::ai::{apply_rewrite, diff_lines, summarize, AiIssue, AppliedChange, ApplyTarget};
use super::editor::{EditorState, SqlDialect, SqlEditor};
use super::export::{download, export_rows, results_filename, ExportFormat};
use super::grid::{
    aria_sort, copy_text, drag_column_width, fit_column_width, grid_column_widths, grid_statement,
    grid_table_width, is_numeric_type, move_cell, next_sort, result_tabs, row_tsv, run_outcome,
    sort_order, statement_failure, truncated_rows, GridSort, SortDir,
};
use super::model::{
    cell_class, cell_text, confirmation_for, consolidate_statements, execution_sql,
    fail_current_statement, measured_viewport, query_escape, settle_cancelled_statements,
    statement_kind_label, statement_marks, statement_state_label, statement_state_symbol,
    statement_status, unlock_confirmation, upsert_statement, visible_range, ActiveRun, QueryEscape,
    RowBuffer, StatementMark, OVERSCAN_ROWS, ROW_HEIGHT, SCOPE_SCRIPT, SCOPE_SELECTION,
};
use super::session::{SessionStore, MAX_QUERY_SESSIONS};
use super::sql_text::{append_sql, from_table, live_selection};
use super::timeline::{
    apply_phase, fail_running, finalize, format_duration, PhaseView, QueryTimeline,
};
use crate::features::data::model::format_count;
use crate::features::keys::{modal_open, on_document_keydown};
use crate::features::map::plate::{database_code, server_code};
use crate::features::map::{QueryPlacement, Workspace};
use crate::features::resize::{Edge, PanelLimits, PanelResizer};
use crate::features::settings::{Preferences, Shell, Tab};
use crate::features::tree::model::DbRef;
use crate::i18n::{t, tf};
use crate::ipc;

/// Límites del panel de consulta (F-06).
const QUERY_LIMITS: PanelLimits = PanelLimits {
    min_width: 320.0,
    max_width: 900.0,
    min_height: 180.0,
    max_height: 560.0,
    default_width: 620.0,
    default_height: 320.0,
    width_fraction: 0.70,
    height_fraction: 0.60,
};

/// Estado reactivo del panel. Es `Copy` porque solo contiene signals.
#[derive(Clone, Copy)]
struct QueryState {
    sql: RwSignal<String>,
    /// Selección actual del editor, ya recortada por offsets UTF-16.
    selection: RwSignal<String>,
    has_selection: RwSignal<bool>,
    selection_start: RwSignal<usize>,
    /// Rango que el editor debe seleccionar y enseñar tras recibir SQL de fuera.
    reveal: RwSignal<Option<(usize, usize)>>,
    /// Tabla del `FROM` del resultado visible, para exportar `INSERT` (F-16).
    result_table: RwSignal<Option<Vec<String>>>,
    /// Ámbito de la última ejecución: `Selección` o `Script entero`.
    scope: RwSignal<Option<&'static str>>,
    running: RwSignal<bool>,
    cancelling: RwSignal<bool>,
    columns: RwSignal<Vec<ColumnMetaDto>>,
    rows: RwSignal<Vec<Vec<CellValueDto>>>,
    /// Filas recibidas que aún no se han volcado al grid: se aplican una vez por frame
    /// para que 40 lotes no provoquen 40 re-render completos (NFR-14/NFR-15).
    pending_rows: StoredValue<RowBuffer>,
    /// `requestAnimationFrame` programado para volcar el buffer; se cancela al reiniciar.
    flush_handle: StoredValue<Option<AnimationFrameRequestHandle>>,
    summary: RwSignal<Option<QuerySummaryDto>>,
    error: RwSignal<Option<String>>,
    /// Ejecución activa; los eventos de otra petición se descartan (#50).
    run: RwSignal<ActiveRun>,
    /// Panel de confirmación firmada abierto (F-07.8).
    confirm_pending: RwSignal<bool>,
    /// Estado de cada sentencia del script, actualizado por `query.statement`.
    statements: RwSignal<Vec<QueryStatementDto>>,
    /// SQL que se ejecutó; sus rangos de bytes se convierten a UTF-16 para el editor.
    run_sql: RwSignal<Option<String>>,
    /// Inicio de la ejecución en UTF-16: 0 si fue todo, `selectionStart` si fue una selección.
    run_offset_utf16: RwSignal<usize>,
    /// Interruptor «continuar en error» de la barra del editor.
    continue_on_error: RwSignal<bool>,
    /// Vista previa del dominio con sentencias y token de confirmación.
    preview: RwSignal<Option<QueryPreviewDto>>,
    typed_confirmation: RwSignal<String>,
    /// SQL y ámbito pendientes de confirmar; se ejecutan exactamente como se previsualizaron.
    pending_sql: RwSignal<Option<String>>,
    pending_scope: RwSignal<Option<&'static str>>,
    pending_offset_utf16: RwSignal<usize>,
    /// Conexión del preview: la confirmación ejecuta en la misma aunque se cambie de base.
    pending_connection: RwSignal<Option<String>>,
    /// Base abierta al pedir la vista previa; se conserva hasta ejecutar la confirmación.
    pending_database: RwSignal<Option<String>>,
    /// Secuencia de previews para descartar respuestas de peticiones ya abandonadas.
    preview_seq: RwSignal<u64>,
    /// Caja de IA (F-20): plegada, instrucción, carga, error, propuesta y diff base.
    ai_open: RwSignal<bool>,
    ai_instruction: RwSignal<String>,
    ai_busy: RwSignal<bool>,
    ai_error: RwSignal<Option<AiIssue>>,
    ai_suggestion: RwSignal<Option<SqlRewriteSuggestionDto>>,
    /// SQL exacto que se envió; el diff se calcula contra él, no contra ediciones posteriores.
    ai_base_sql: RwSignal<Option<String>>,
    /// Secuencia de peticiones de IA; una respuesta vieja no pisa a la nueva.
    ai_seq: RwSignal<u64>,
    /// Último cambio aplicado al editor para ofrecer «Deshacer» una vez.
    ai_applied: RwSignal<Option<AppliedChange>>,
    /// Fases de la línea de tiempo (F-07.7), en orden canónico.
    phases: RwSignal<Vec<PhaseView>>,
    /// Preferencia local de plegado; se abre al iniciar cada consulta.
    timeline_open: RwSignal<bool>,
    /// Conexión cuyo catálogo quedó obsoleto tras un DDL; el panel la refresca y la limpia.
    catalog_dirty: RwSignal<Option<String>>,
    /// Desbloqueo de escritura de esta sesión: diálogo, texto y error.
    unlock_open: RwSignal<bool>,
    unlock_name: RwSignal<String>,
    unlock_error: RwSignal<Option<String>>,
    /// Ajustes guardados: aportan «Límite de filas» y «Timeout de sentencia» (#46).
    settings: Option<RwSignal<SettingsDto>>,
}

impl QueryState {
    fn new() -> Self {
        Self {
            sql: RwSignal::new(String::new()),
            selection: RwSignal::new(String::new()),
            has_selection: RwSignal::new(false),
            selection_start: RwSignal::new(0),
            reveal: RwSignal::new(None),
            result_table: RwSignal::new(None),
            scope: RwSignal::new(None),
            running: RwSignal::new(false),
            cancelling: RwSignal::new(false),
            columns: RwSignal::new(Vec::new()),
            rows: RwSignal::new(Vec::new()),
            pending_rows: StoredValue::new(RowBuffer::default()),
            flush_handle: StoredValue::new(None),
            summary: RwSignal::new(None),
            error: RwSignal::new(None),
            run: RwSignal::new(ActiveRun::default()),
            confirm_pending: RwSignal::new(false),
            statements: RwSignal::new(Vec::new()),
            run_sql: RwSignal::new(None),
            run_offset_utf16: RwSignal::new(0),
            continue_on_error: RwSignal::new(false),
            preview: RwSignal::new(None),
            typed_confirmation: RwSignal::new(String::new()),
            pending_sql: RwSignal::new(None),
            pending_scope: RwSignal::new(None),
            pending_offset_utf16: RwSignal::new(0),
            pending_connection: RwSignal::new(None),
            pending_database: RwSignal::new(None),
            preview_seq: RwSignal::new(0),
            ai_open: RwSignal::new(false),
            ai_instruction: RwSignal::new(String::new()),
            ai_busy: RwSignal::new(false),
            ai_error: RwSignal::new(None),
            ai_suggestion: RwSignal::new(None),
            ai_base_sql: RwSignal::new(None),
            ai_seq: RwSignal::new(0),
            ai_applied: RwSignal::new(None),
            phases: RwSignal::new(Vec::new()),
            timeline_open: RwSignal::new(true),
            catalog_dirty: RwSignal::new(None),
            unlock_open: RwSignal::new(false),
            unlock_name: RwSignal::new(String::new()),
            unlock_error: RwSignal::new(None),
            settings: use_context::<Shell>().map(|shell| shell.settings),
        }
    }

    fn reset_results(self) {
        // Las filas pendientes de otra consulta nunca deben caer en esta.
        self.discard_pending_rows();
        self.columns.set(Vec::new());
        self.rows.set(Vec::new());
        self.summary.set(None);
        self.error.set(None);
        self.confirm_pending.set(false);
        self.statements.set(Vec::new());
        self.run_sql.set(None);
        self.run_offset_utf16.set(0);
        self.preview.set(None);
        self.typed_confirmation.set(String::new());
        self.phases.set(Vec::new());
        self.result_table.set(None);
    }

    /// Añade SQL de fuera al final del editor y lo deja seleccionado; no ejecuta nada.
    fn append_external(self, sql: &str) {
        let added = self.sql.with_untracked(|current| append_sql(current, sql));
        self.reveal.set(Some((added.start, added.end)));
        self.sql.set(added.text);
    }

    /// Sin SQL escrito, sin consulta en marcha y sin confirmación: se puede soltar.
    fn is_disposable(self) -> bool {
        !self.running.get_untracked()
            && !self.confirm_pending.get_untracked()
            && self.sql.with_untracked(|sql| sql.trim().is_empty())
    }

    /// Tabla de origen de la sentencia cuyas filas enseña el grid.
    fn resolve_result_table(self) {
        let table = self.run_sql.with_untracked(|sql| {
            let sql = sql.as_deref()?;
            let range = self.statements.with_untracked(|statements| {
                statements
                    .iter()
                    .filter(|statement| statement.rows.is_some())
                    .max_by_key(|statement| statement.index)
                    .map(|statement| statement.start..statement.end)
            });
            from_table(range.and_then(|range| sql.get(range)).unwrap_or(sql))
        });
        self.result_table.set(table);
    }

    /// Acumula un lote y programa un único volcado por frame; el orden de llegada se conserva.
    fn enqueue_rows(self, batch: Vec<Vec<CellValueDto>>) {
        let should_schedule = self
            .pending_rows
            .try_update_value(|pending| pending.push(batch))
            .unwrap_or(false);
        if !should_schedule {
            return;
        }

        let state = self;
        match request_animation_frame_with_handle(move || state.flush_rows()) {
            Ok(handle) => self.flush_handle.set_value(Some(handle)),
            // Sin `requestAnimationFrame` (entorno raro) se pinta ya, sin perder filas.
            Err(_) => self.flush_rows(),
        }
    }

    /// Vuelca el buffer pendiente en una sola actualización reactiva del grid.
    ///
    /// También cancela el frame programado: se usa al cerrar la consulta para que el resumen y
    /// las filas visibles coincidan aunque la ventana esté en segundo plano.
    fn flush_rows(self) {
        if let Some(handle) = self.flush_handle.get_value() {
            handle.cancel();
        }
        self.flush_handle.set_value(None);
        let rows = self
            .pending_rows
            .try_update_value(RowBuffer::drain)
            .unwrap_or_default();
        if rows.is_empty() {
            return;
        }
        self.rows.update(|current| current.extend(rows));
    }

    /// Descarta las filas pendientes y cancela el frame de volcado.
    fn discard_pending_rows(self) {
        if let Some(handle) = self.flush_handle.get_value() {
            handle.cancel();
        }
        self.flush_handle.set_value(None);
        self.pending_rows.update_value(RowBuffer::clear);
    }

    /// Marcas UTF-16 del editor para las sentencias de la última ejecución.
    fn marks(self) -> Vec<StatementMark> {
        let offset = self.run_offset_utf16.get();
        self.run_sql.with(|sql| {
            let Some(sql) = sql.as_deref() else {
                return Vec::new();
            };
            self.statements
                .with(|statements| statement_marks(sql, offset, statements))
        })
    }

    /// Pide `query.preview` y decide entre ejecutar o pedir confirmación (F-07.8).
    ///
    /// La UI nunca evalúa por su cuenta si el SQL es destructivo: el dominio divide el script,
    /// emite el token y exige (o no) el nombre tipado.
    fn start(self, connection: String, database: Option<String>, all: bool) {
        let whole = self.sql.get_untracked();
        let selected = self.selection.get_untracked();
        let selected = live_selection(&whole, self.selection_start.get_untracked(), &selected);
        let (sql, scope) = execution_sql(&whole, selected, all);
        let sql = sql.to_owned();
        if sql.trim().is_empty() || self.running.get_untracked() {
            return;
        }

        if !ipc::is_tauri() {
            self.error.set(Some(t("query.tauri_only").to_owned()));
            return;
        }

        let offset = if scope == SCOPE_SELECTION {
            self.selection_start
                .get_untracked()
                .min(whole.encode_utf16().count())
        } else {
            0
        };
        self.pending_sql.set(Some(sql.clone()));
        self.pending_scope.set(Some(scope));
        self.pending_offset_utf16.set(offset);
        self.pending_connection.set(Some(connection.clone()));
        self.pending_database.set(database.clone());
        self.preview.set(None);
        self.confirm_pending.set(false);
        self.typed_confirmation.set(String::new());
        let sequence = self.preview_seq.get_untracked().wrapping_add(1);
        self.preview_seq.set(sequence);

        let state = self;
        spawn_local(async move {
            match ipc::preview_query(connection, database, sql).await {
                Ok(preview) if state.preview_seq.try_get_untracked() == Some(sequence) => {
                    if preview.requires_confirmation {
                        state.preview.set(Some(preview));
                        state.typed_confirmation.set(String::new());
                        state.confirm_pending.set(true);
                    } else {
                        state.execute(None);
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    if state.preview_seq.try_get_untracked() == Some(sequence) {
                        state.pending_sql.set(None);
                        state.error.set(Some(error.message().to_owned()));
                    }
                }
            }
        });
    }

    /// Vuelve a pedir la vista previa cuando el token caducó o el dominio lo exige.
    fn refresh_preview(self, connection: String) {
        let Some(sql) = self.pending_sql.get_untracked() else {
            return;
        };
        let database = self.pending_database.get_untracked();
        let sequence = self.preview_seq.get_untracked().wrapping_add(1);
        self.preview_seq.set(sequence);
        self.preview.set(None);
        self.confirm_pending.set(false);
        self.typed_confirmation.set(String::new());

        spawn_local(async move {
            match ipc::preview_query(connection, database, sql).await {
                Ok(preview) if self.preview_seq.try_get_untracked() == Some(sequence) => {
                    if preview.requires_confirmation {
                        self.preview.set(Some(preview));
                        self.confirm_pending.set(true);
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    if self.preview_seq.try_get_untracked() == Some(sequence) {
                        self.error.set(Some(error.message().to_owned()));
                    }
                }
            }
        });
    }

    /// Ejecuta el SQL pendiente con la confirmación firmada (o sin ella si no es destructivo).
    fn execute(self, confirmation: Option<QueryConfirmationDto>) {
        let Some(sql) = self.pending_sql.get_untracked() else {
            return;
        };
        let Some(connection) = self.pending_connection.get_untracked() else {
            return;
        };
        let database = self.pending_database.get_untracked();
        let scope = self.pending_scope.get_untracked().unwrap_or(SCOPE_SCRIPT);
        let offset = self.pending_offset_utf16.get_untracked();

        self.reset_results();
        self.scope.set(Some(scope));
        self.run_sql.set(Some(sql.clone()));
        self.run_offset_utf16.set(offset);
        self.running.set(true);
        self.cancelling.set(false);
        self.timeline_open.set(true);

        let mut request_id = String::new();
        self.run
            .update(|run| request_id = run.begin(js_sys::Date::now() as u64));
        let continue_on_error = self.continue_on_error.get_untracked();
        let (max_rows, statement_timeout_ms) = self
            .settings
            .map(|settings| Preferences::from_settings(&settings.get_untracked()))
            .unwrap_or_default()
            .execution_limits();

        let state = self;
        let event_connection = connection.clone();
        let event_request = request_id.clone();
        spawn_local(async move {
            let result = ipc::execute_query_stream(
                request_id.clone(),
                connection,
                database,
                sql,
                max_rows,
                statement_timeout_ms,
                continue_on_error,
                confirmation,
                move |event| state.on_event(&event_request, event_connection.clone(), event),
            )
            .await;

            // Si el motor no cerró con un evento, el comando sí terminó: libera el panel.
            // Solo si sigue siendo la ejecución activa y el panel no se ha desmontado.
            if state.finish_run(&request_id) {
                state.running.set(false);
                state.cancelling.set(false);
                if let Err(error) = result {
                    let message = error.message().to_owned();
                    state.phases.update(|phases| {
                        *phases = fail_running(phases, Some(message.clone()));
                    });
                    state.error.set(Some(message));
                }
            }
        });
    }

    /// `true` si la petición es la activa (y el panel sigue vivo).
    fn is_active_run(self, request_id: &str) -> bool {
        self.run
            .try_with_untracked(|run| run.accepts(request_id))
            .unwrap_or(false)
    }

    /// Cierra la ejecución si es la activa; devuelve si la cerró.
    fn finish_run(self, request_id: &str) -> bool {
        self.run
            .try_update(|run| run.finish(request_id))
            .unwrap_or(false)
    }

    fn on_event(self, request_id: &str, connection: String, event: StreamEvent) {
        // Un evento de otra ejecución (vieja o ya cerrada) nunca toca el estado actual (#50).
        if !self.is_active_run(request_id) {
            return;
        }
        match event.kind.as_str() {
            QUERY_STARTED => {
                if let Some(started) = self.decode::<QueryStartedDto>(event) {
                    // Nueva ejecución: nada de lo pendiente de otra consulta puede colarse.
                    self.discard_pending_rows();
                    self.columns.set(started.columns);
                    self.rows.set(Vec::new());
                }
            }
            QUERY_ROWS => {
                if let Some(batch) = self.decode::<RowBatchDto>(event) {
                    self.enqueue_rows(batch.rows);
                }
            }
            QUERY_PHASE => {
                if let Some(phase) = self.decode::<QueryPhaseDto>(event) {
                    self.phases.update(|phases| {
                        *phases = apply_phase(phases, phase);
                    });
                }
            }
            QUERY_STATEMENT => {
                if let Some(statement) = self.decode::<QueryStatementDto>(event) {
                    self.statements.update(|statements| {
                        upsert_statement(statements, statement);
                    });
                }
            }
            QUERY_FINISHED => {
                // El resumen cierra la consulta: lo pendiente se pinta ya para que sus filas
                // no esperen a un frame que quizá no llegue (pestaña en segundo plano).
                self.flush_rows();
                if let Some(summary) = self.decode::<QuerySummaryDto>(event) {
                    // El resumen consolida las fases (F-07.7) y las sentencias (F-07.8).
                    self.phases.update(|phases| {
                        *phases = finalize(phases, &summary);
                    });
                    self.statements.update(|statements| {
                        consolidate_statements(statements, &summary.statements);
                        if summary.cancelled && summary.statements.is_empty() {
                            settle_cancelled_statements(statements);
                        }
                    });
                    if self.columns.with(Vec::is_empty) {
                        self.columns.set(summary.columns.clone());
                    }
                    // Un DDL propio invalida el catálogo: la UI lo refresca en segundo plano.
                    if summary.kind == StatementKindDto::Ddl {
                        self.catalog_dirty.set(Some(connection));
                    }
                    self.summary.set(Some(summary));
                }
                self.resolve_result_table();
                self.finish_run(request_id);
                self.running.set(false);
                self.cancelling.set(false);
            }
            QUERY_FAILED => {
                // Las filas anteriores al error son válidas y deben quedar visibles.
                self.flush_rows();
                let message = match serde_json::from_value::<ErrorDto>(event.payload) {
                    // El token caducó o el dominio exige confirmación: nunca se reintenta a ciegas.
                    Ok(error) if error.code == "query.confirmation-required" => {
                        self.refresh_preview(connection);
                        None
                    }
                    Ok(error) => {
                        let message = ipc::error_text(&error);
                        self.error.set(Some(message.clone()));
                        self.statements.update(|statements| {
                            fail_current_statement(statements, error);
                        });
                        Some(message)
                    }
                    Err(_) => {
                        let message = t("query.failed").to_owned();
                        self.error.set(Some(message.clone()));
                        Some(message)
                    }
                };
                if let Some(message) = message {
                    self.phases.update(|phases| {
                        *phases = fail_running(phases, Some(message));
                    });
                }
                self.finish_run(request_id);
                self.running.set(false);
                self.cancelling.set(false);
            }
            ipc::STREAM_DECODE_FAILED => {
                let cause = event.payload.as_str().unwrap_or_default().to_owned();
                self.report_decode_failure(&event.kind, &cause);
            }
            _ => {}
        }
    }

    /// Lee la carga de un evento; si no se puede, lo dice en el panel en vez de perderla.
    fn decode<T: serde::de::DeserializeOwned>(self, event: StreamEvent) -> Option<T> {
        match serde_json::from_value(event.payload) {
            Ok(payload) => Some(payload),
            Err(error) => {
                self.report_decode_failure(&event.kind, &error.to_string());
                None
            }
        }
    }

    fn report_decode_failure(self, kind: &str, cause: &str) {
        self.error.set(Some(tf(
            "query.decode_failed",
            &[("kind", kind), ("cause", cause)],
        )));
    }

    fn cancel(self) {
        if !self.running.get_untracked() || self.cancelling.get_untracked() {
            return;
        }
        let Some(request_id) = self
            .run
            .with_untracked(|run| run.current().map(str::to_owned))
        else {
            return;
        };

        self.cancelling.set(true);
        let state = self;
        spawn_local(async move {
            match ipc::cancel_query(request_id).await {
                Ok(true) => {}
                Ok(false) => {
                    // Ya había terminado; si el evento final aún no llegó, lo esperará.
                    if state.running.try_get_untracked() == Some(false) {
                        state.cancelling.set(false);
                    }
                }
                Err(error) => {
                    state.cancelling.set(false);
                    state.error.set(Some(error.message().to_owned()));
                }
            }
        });
    }

    /// Confirma el script destructivo con el token del preview y, si aplica, el nombre tipado.
    fn confirm(self, connection_name: &str) {
        let Some(preview) = self.preview.get_untracked() else {
            return;
        };
        let typed = self.typed_confirmation.get_untracked();
        match confirmation_for(&preview, connection_name, &typed) {
            Ok(confirmation) => {
                self.confirm_pending.set(false);
                self.preview.set(None);
                self.typed_confirmation.set(String::new());
                self.execute(Some(confirmation));
            }
            Err(message) => self.error.set(Some(message.to_owned())),
        }
    }

    fn cancel_confirmation(self) {
        self.confirm_pending.set(false);
        self.preview.set(None);
        self.typed_confirmation.set(String::new());
        self.preview_seq
            .update(|sequence| *sequence = sequence.wrapping_add(1));
    }

    /// Pide a la IA una propuesta de reescritura (F-20). No ejecuta nada.
    fn request_ai(
        self,
        connection: String,
        database: String,
        table: Option<String>,
        dialect: String,
    ) {
        let instruction = self.ai_instruction.get_untracked().trim().to_owned();
        let sql = self.sql.get_untracked();
        if instruction.is_empty() || sql.trim().is_empty() || self.ai_busy.get_untracked() {
            return;
        }
        if !ipc::is_tauri() {
            self.ai_error
                .set(Some(AiIssue::Failed(t("query.ai.tauri_only").to_owned())));
            return;
        }

        let selection = self
            .has_selection
            .get_untracked()
            .then(|| self.selection.get_untracked())
            .filter(|selection| !selection.trim().is_empty());
        let sequence = self.ai_seq.get_untracked().wrapping_add(1);
        self.ai_seq.set(sequence);
        self.ai_busy.set(true);
        self.ai_error.set(None);
        self.ai_suggestion.set(None);
        self.ai_base_sql.set(Some(sql.clone()));

        spawn_local(async move {
            let result = ipc::rewrite_sql(
                connection,
                database,
                table,
                sql,
                selection,
                instruction,
                dialect,
            )
            .await;
            // Una petición descartada no pisa el estado actual.
            if self.ai_seq.try_get_untracked() != Some(sequence) {
                return;
            }
            self.ai_busy.set(false);
            match result {
                Ok(suggestion) => self.ai_suggestion.set(Some(suggestion)),
                Err(error) => {
                    self.ai_error
                        .set(Some(AiIssue::from_error(error.code(), error.message())));
                    self.ai_base_sql.set(None);
                }
            }
        });
    }

    /// Descarta la petición o la propuesta visible. La consulta IPC ya lanzada no se puede
    /// abortar, pero su respuesta se ignora al volver la secuencia.
    fn discard_ai(self) {
        self.ai_seq
            .update(|sequence| *sequence = sequence.wrapping_add(1));
        self.ai_busy.set(false);
        self.ai_error.set(None);
        self.ai_suggestion.set(None);
        self.ai_base_sql.set(None);
    }

    /// Aplica la propuesta al editor (nunca la ejecuta) y guarda el texto anterior.
    fn apply_ai(self, target: ApplyTarget) {
        let Some(suggestion) = self.ai_suggestion.get_untracked() else {
            return;
        };
        if target == ApplyTarget::Selection && !self.has_selection.get_untracked() {
            return;
        }
        let sql = self.sql.get_untracked();
        let selection = self.selection.get_untracked();
        let start = self.selection_start.get_untracked();
        let Some(change) = apply_rewrite(&sql, start, &selection, &suggestion.sql, target) else {
            return;
        };

        self.ai_applied.set(Some(change.clone()));
        self.sql.set(change.sql);
        self.selection.set(String::new());
        self.has_selection.set(false);
        self.selection_start.set(0);
        self.ai_suggestion.set(None);
        self.ai_error.set(None);
        self.ai_base_sql.set(None);
    }

    /// Deshace el último cambio aplicado, solo si el editor no se ha tocado desde entonces.
    fn undo_ai(self) {
        let Some(applied) = self.ai_applied.get_untracked() else {
            return;
        };
        let Some(previous) = applied.undo(&self.sql.get_untracked()) else {
            self.ai_applied.set(None);
            return;
        };
        self.sql.set(previous);
        self.ai_applied.set(None);
        self.selection.set(String::new());
        self.has_selection.set(false);
        self.selection_start.set(0);
    }

    /// Libera el estado: descarta lo pendiente y cancela la ejecución viva, si la hay.
    fn release(self) {
        let _ = self
            .flush_handle
            .try_update_value(|handle| handle.take().map(|handle| handle.cancel()));
        let _ = self.pending_rows.try_update_value(RowBuffer::clear);
        if let Some(request_id) = self
            .run
            .try_with_untracked(|run| run.current().map(str::to_owned))
            .flatten()
        {
            spawn_local(async move {
                let _ = ipc::cancel_query(request_id).await;
            });
        }
    }

    fn clear(self) {
        if self.running.get_untracked() {
            return;
        }
        self.reset_results();
        self.scope.set(None);
        self.run.update(ActiveRun::clear);
        self.pending_sql.set(None);
        self.pending_scope.set(None);
        self.pending_offset_utf16.set(0);
        self.pending_connection.set(None);
        self.pending_database.set(None);
        self.preview_seq
            .update(|sequence| *sequence = sequence.wrapping_add(1));
    }
}

/// Maximiza la consulta en el centro o la devuelve a su acople (Ctrl/⌘+Mayús+M).
fn toggle_maximize(workspace: Workspace, focus: bool) {
    let (next, docked) = workspace
        .query_placement
        .get_untracked()
        .maximize_toggle(workspace.query_docked.get_untracked());
    workspace.query_docked.set(docked);
    workspace.query_placement.set(next);
    if focus {
        focus_editor();
    }
}

fn start_query(workspace: Workspace, state: QueryState, all: bool) {
    let Some(db) = workspace.open.get_untracked() else {
        return;
    };
    state.start(db.connection, Some(db.database), all);
}

fn confirm_query(workspace: Workspace, state: QueryState) {
    let Some(db) = workspace.open.get_untracked() else {
        return;
    };
    let connection_name = workspace
        .targets
        .with_untracked(|targets| {
            targets
                .get(&db.connection)
                .map(|target| target.name.clone())
        })
        .unwrap_or_else(|| db.connection.clone());
    state.confirm(&connection_name);
}

fn status_text(state: QueryState) -> String {
    let received = state.rows.with(Vec::len);
    let scope = state
        .scope
        .get()
        .map(|scope| format!("{} · ", t(scope)))
        .unwrap_or_default();
    let statement = statement_status(&state.statements.get());

    if state.running.get() {
        let label = if state.cancelling.get() {
            t("query.status.cancelling")
        } else {
            t("query.status.running")
        };
        let prefix = statement
            .map(|statement| format!("{statement} · "))
            .unwrap_or_default();
        return tf(
            "query.status.progress",
            &[
                ("prefix", &prefix),
                ("scope", &scope),
                ("label", label),
                ("received", &received.to_string()),
            ],
        );
    }

    if let Some(summary) = state.summary.get() {
        let mut parts = Vec::new();
        if let Some(statement) = statement {
            parts.push(statement);
        }
        parts.push(tf("query.rows", &[("count", &summary.rows.to_string())]));
        if let Some(affected) = summary.affected_rows {
            parts.push(tf("query.affected", &[("count", &affected.to_string())]));
        }
        parts.push(format!("{} ms", summary.duration_ms));
        if summary.cancelled {
            parts.push(t("query.status.cancelled_by_user").to_owned());
        }
        return format!("{scope}{}", parts.join(" · "));
    }

    if let Some(statement) = statement {
        return format!("{scope}{statement}");
    }

    if state.error.get().is_some() {
        tf(
            "query.status.error_received",
            &[("scope", &scope), ("received", &received.to_string())],
        )
    } else if received > 0 {
        tf(
            "query.status.received",
            &[("scope", &scope), ("received", &received.to_string())],
        )
    } else {
        format!("{scope}{}", t("grid.outcome.idle"))
    }
}

/// Fila hueco del grid virtualizado: reserva la altura de las filas que no se montan.
///
/// Se usa una fila por encima y otra por debajo del rango visible; así la barra de scroll
/// representa las 10 000 filas aunque el DOM solo contenga unas decenas (F-07.1).
fn spacer_row(rows: usize, columns: usize) -> AnyView {
    if rows == 0 {
        return ().into_any();
    }
    let height = rows as f64 * ROW_HEIGHT;
    let colspan = columns.max(1);
    view! {
        <tr class="query-grid__spacer" aria-hidden="true">
            <td colspan=colspan style=format!("height: {height}px")></td>
        </tr>
    }
    .into_any()
}

/// `ResizeObserver` del contenedor del grid con su callback, que vive mientras observa.
struct GridObserver {
    observer: web_sys::ResizeObserver,
    _callback: wasm_bindgen::closure::Closure<dyn FnMut(js_sys::Array)>,
}

impl GridObserver {
    fn observe(element: &web_sys::HtmlDivElement, on_resize: impl Fn() + 'static) -> Option<Self> {
        use wasm_bindgen::JsCast as _;

        let callback = wasm_bindgen::closure::Closure::<dyn FnMut(js_sys::Array)>::new(
            move |_entries: js_sys::Array| on_resize(),
        );
        let observer = web_sys::ResizeObserver::new(callback.as_ref().unchecked_ref()).ok()?;
        observer.observe(element);
        Some(Self {
            observer,
            _callback: callback,
        })
    }

    fn disconnect(self) {
        self.observer.disconnect();
    }
}

/// Icono del conmutador de ubicación: la barra naranja marca dónde queda el panel.
fn placement_icon(placement: QueryPlacement) -> AnyView {
    match placement {
        QueryPlacement::Right => view! {
            <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true">
                <rect x="3" y="4" width="18" height="16" rx="2" />
                <path d="M15 4v16" />
            </svg>
        }
        .into_any(),
        QueryPlacement::Top => view! {
            <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true">
                <rect x="3" y="4" width="18" height="16" rx="2" />
                <path d="M3 10h18" />
            </svg>
        }
        .into_any(),
        QueryPlacement::Center => view! {
            <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true">
                <path d="M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5" />
            </svg>
        }
        .into_any(),
    }
}

/// Icono de «Restaurar» desde el centro: las esquinas apuntan hacia dentro.
fn restore_icon() -> AnyView {
    view! {
        <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true">
            <path d="M9 4v5H4M15 4v5h5M20 15h-5v5M4 15h5v5" />
        </svg>
    }
    .into_any()
}

/// Atajos visibles en los tooltips; ⌘ en macOS, Ctrl en el resto.
fn shortcut(keys: &str) -> String {
    let mac = web_sys::window()
        .and_then(|window| window.navigator().platform().ok())
        .is_some_and(|platform| platform.to_ascii_lowercase().contains("mac"));
    let modifier = if mac { "⌘" } else { "Ctrl" };
    format!("{modifier}+{keys}")
}

/// Pone el foco en el editor tras cambiar de modo, cuando el layout ya se ha pintado.
fn focus_editor() {
    request_animation_frame(|| {
        if let Some(element) = document()
            .query_selector(".query-panel .sql-editor__input")
            .ok()
            .flatten()
        {
            if let Ok(element) = element.dyn_into::<web_sys::HtmlElement>() {
                let _ = element.focus();
            }
        }
    });
}

/// Límites del reparto editor/resultados: el editor nunca baja de cuatro líneas y siempre
/// deja sitio al grid.
const EDITOR_LIMITS: PanelLimits = PanelLimits {
    min_width: 0.0,
    max_width: 0.0,
    min_height: 110.0,
    max_height: 640.0,
    default_width: 0.0,
    default_height: 220.0,
    width_fraction: 0.0,
    height_fraction: 0.55,
};

/// Icono de aviso de trazo (sustituye al «⚠» que algunos sistemas pintan como emoji).
fn warn_icon() -> AnyView {
    view! {
        <svg class="query-icon" viewBox="0 0 24 24" width="14" height="14" aria-hidden="true">
            <path d="M12 4 3 20h18L12 4z" />
            <path d="M12 10v4M12 17v.01" />
        </svg>
    }
    .into_any()
}

/// Icono de los estados del resultado: vacío, error y cancelado.
fn state_icon(kind: &'static str) -> AnyView {
    match kind {
        "error" => view! {
            <svg class="query-icon" viewBox="0 0 24 24" width="14" height="14" aria-hidden="true">
                <path d="M7 7l10 10M17 7 7 17" />
            </svg>
        }
        .into_any(),
        "cancelled" => view! {
            <svg class="query-icon" viewBox="0 0 24 24" width="14" height="14" aria-hidden="true">
                <circle cx="12" cy="12" r="7" />
                <path d="M7 17 17 7" />
            </svg>
        }
        .into_any(),
        _ => view! {
            <svg class="query-icon" viewBox="0 0 24 24" width="14" height="14" aria-hidden="true">
                <path d="M5 7h14M5 12h14M5 17h9" />
            </svg>
        }
        .into_any(),
    }
}

/// Estado de consulta de cada base, vivo aunque el panel se desmonte (#55).
///
/// Las signals de cada sesión cuelgan de un `Owner` hijo del que crea el almacén (la raíz de la
/// app), no del panel: volver al mapa o a otra base no las destruye. Al expulsar una sesión por
/// capacidad se cancela su consulta y se liberan sus signals.
#[derive(Clone, Copy)]
pub struct QuerySessions {
    owner: StoredValue<Option<Owner>>,
    store: StoredValue<SessionStore<DbRef, (Owner, QueryState)>>,
}

impl QuerySessions {
    pub fn new() -> Self {
        Self {
            owner: StoredValue::new(Owner::current()),
            store: StoredValue::new(SessionStore::new(MAX_QUERY_SESSIONS)),
        }
    }

    /// Sesión de la base: la conservada o una nueva colgada de la raíz.
    fn state_for(self, db: DbRef) -> QueryState {
        if let Some((_, state)) = self
            .store
            .try_update_value(|store| store.get(&db))
            .flatten()
        {
            return state;
        }

        let owner = self
            .owner
            .get_value()
            .map(|owner| owner.child())
            .unwrap_or_default();
        let state = owner.with(QueryState::new);
        let evicted = self
            .store
            .try_update_value(|store| {
                store.insert(db, (owner, state), |(_, state)| state.is_disposable())
            })
            .flatten();
        // La base menos usada sale del almacén: su consulta se cancela y sus signals se liberan.
        if let Some((_, (owner, state))) = evicted {
            state.release();
            owner.cleanup();
        }
        state
    }
}

impl Default for QuerySessions {
    fn default() -> Self {
        Self::new()
    }
}

/// Panel de consulta de la base abierta.
///
/// Con [`QuerySessions`] en contexto (ventana principal) cada base conserva su SQL, resultados
/// y ejecución al volver al mapa o cambiar de base (#55). Sin él (ventana independiente) el
/// estado vive con el panel, como antes.
#[component]
pub fn QueryPanel() -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let sessions = use_context::<QuerySessions>();
    let open = Memo::new(move |_| workspace.open.get());

    move || {
        let db = open.get()?;
        let (state, persistent) = match sessions {
            Some(sessions) => (sessions.state_for(db), true),
            None => (QueryState::new(), false),
        };
        Some(view! { <QueryPanelBody state=state persistent=persistent /> })
    }
}

#[component]
fn QueryPanelBody(state: QueryState, persistent: bool) -> impl IntoView {
    let workspace = expect_context::<Workspace>();

    // «Abrir en el editor» deja el SQL pendiente para su base: se añade una vez a lo escrito, no se
    // ejecuta y el panel lo retira para que un remontaje no lo vuelva a aplicar.
    Effect::new(move |_| {
        let Some(db) = workspace.open.get() else {
            return;
        };
        if let Some(sql) = workspace.take_editor_sql(&db) {
            state.append_external(&sql);
        }
    });

    // La paleta de comandos puede pedir «Ejecutar consulta»; el panel reutiliza su flujo real
    // de vista previa, confirmación y streaming. La petición se consume aquí una sola vez (#51):
    // un remontaje posterior del panel nunca la vuelve a atender.
    Effect::new(move |_| {
        if !workspace.run_requested.get() || !workspace.take_run_request() {
            return;
        }
        if state.running.get_untracked() || state.sql.with(|sql| sql.trim().is_empty()) {
            return;
        }
        if let Some(db) = workspace.open.get_untracked() {
            state.start(db.connection, Some(db.database), false);
        }
    });

    // Al terminar una consulta con filas, la línea de tiempo se pliega para que el grid tenga
    // altura garantizada. «Progreso» sigue visible y se puede desplegar cuando se quiera.
    Effect::new(move |_| {
        let Some(summary) = state.summary.get() else {
            return;
        };
        if summary.rows > 0 && !summary.cancelled {
            state.timeline_open.set(false);
        }
    });

    // Grid virtualizado (F-07.1/F-07.4): solo se montan las filas del viewport más el overscan.
    // `ROW_HEIGHT` debe coincidir con el CSS o el rango visible se desalinearía del scroll.
    let grid_ref = NodeRef::<leptos::html::Div>::new();
    let scroll_top = RwSignal::new(0.0_f64);
    let viewport = RwSignal::new(400.0_f64);
    let measure_grid = move || {
        let Some(grid) = grid_ref.try_get_untracked().flatten() else {
            return;
        };
        // Se lee el DOM en el propio evento de scroll: un solo signal por frame, sin bucles.
        scroll_top.set(grid.scroll_top() as f64);
        if let Some(height) =
            measured_viewport(viewport.get_untracked(), grid.client_height() as f64)
        {
            viewport.set(height);
        }
    };

    // El dialecto del editor arranca en el motor de la conexión y deja de seguirla cuando la
    // persona lo cambia: solo afecta a resaltado y autocompletado, no a la ejecución.
    let engine = Memo::new(move |_| {
        let db = workspace.open.get()?;
        workspace
            .targets
            .with(|targets| targets.get(&db.connection).map(|target| target.engine))
            .or_else(|| {
                workspace
                    .catalogs
                    .with(|catalogs| catalogs.get(&db.connection).map(|catalog| catalog.engine))
            })
    });
    let dialect = RwSignal::new(
        engine
            .get_untracked()
            .map(SqlDialect::from_engine)
            .unwrap_or_default(),
    );
    let dialect_connection = StoredValue::new(None::<String>);
    Effect::new(move |_| {
        let Some(db) = workspace.open.get() else {
            return;
        };
        let Some(engine) = engine.get() else {
            return;
        };
        if dialect_connection.with_value(|last| last.as_deref() != Some(db.connection.as_str())) {
            dialect_connection.set_value(Some(db.connection.clone()));
            dialect.set(SqlDialect::from_engine(engine));
        }
    });

    let database: Memo<Option<DatabaseDto>> = Memo::new(move |_| {
        let db = workspace.open.get()?;
        workspace.catalogs.with(|catalogs| {
            let snapshot = catalogs.get(&db.connection)?;
            snapshot
                .databases
                .iter()
                .find(|database| database.name == db.database)
                .cloned()
        })
    });

    // El historial guarda «la consulta actual» leyendo este espejo del editor (#70).
    Effect::new(move |_| {
        let sql = state.sql.get();
        workspace.current_sql.set(sql);
    });
    on_cleanup(move || workspace.current_sql.set(String::new()));

    let editor_state = EditorState::new(
        state.sql,
        state.selection,
        state.has_selection,
        state.selection_start,
        dialect,
        state.reveal,
    );
    let can_run_selection = move || {
        state.has_selection.get()
            && !state
                .selection
                .with(|selection| selection.trim().is_empty())
    };

    // F-07.8: al editar desaparecen los estados de la ejecución anterior. Se conservan al
    // terminar y hasta que la persona toque el texto o pulse «Limpiar». La primera pasada solo
    // suscribe: remontar el panel con una sesión conservada no es una edición (#55).
    Effect::new(move |previous: Option<()>| {
        let _ = state.sql.get();
        if previous.is_none() || state.running.get_untracked() {
            return;
        }
        // Un preview abierto deja de valer si el texto cambia: se ejecutaría otro SQL.
        if state.confirm_pending.get_untracked() {
            state.cancel_confirmation();
        }
        if state.statements.with(|statements| !statements.is_empty())
            || state.run_sql.get_untracked().is_some()
        {
            state.statements.set(Vec::new());
            state.run_sql.set(None);
            state.run_offset_utf16.set(0);
        }
    });

    let marks = Signal::derive(move || state.marks());

    // El alto disponible cambia con la ventana y con el tamaño del panel.
    let resized = window_event_listener(leptos::ev::resize, move |_| measure_grid());
    on_cleanup(move || resized.remove());

    // Cambiar de modo, arrastrar un separador o abrir IA/fases cambia el alto del grid sin
    // redimensionar la ventana: se vuelve a medir tras el layout para montar las filas nuevas.
    Effect::new(move |_| {
        let _ = (
            workspace.query_placement.get(),
            workspace.query_width.get(),
            workspace.query_height.get(),
            workspace.editor_height.get(),
            workspace.sidebar_width.get(),
            workspace.sidebar_open.get(),
            state.ai_open.get(),
            state.timeline_open.get(),
            state.running.get(),
        );
        request_animation_frame(measure_grid);
    });

    // También cambia sin `resize` de ventana: mover la consulta arriba, plegar la columna o
    // redimensionar el panel. Un `ResizeObserver` sobre el grid recalcula el viewport (#54).
    let grid_observer = StoredValue::new_local(None::<GridObserver>);
    Effect::new(move |_| {
        let grid = grid_ref.get();
        grid_observer.update_value(|slot| {
            if let Some(previous) = slot.take() {
                previous.disconnect();
            }
            *slot = grid.and_then(|grid| GridObserver::observe(&grid, measure_grid));
        });
    });
    on_cleanup(move || {
        grid_observer.update_value(|slot| {
            if let Some(observer) = slot.take() {
                observer.disconnect();
            }
        });
    });

    // Al empezar una ejecución nueva el grid vuelve arriba; durante el streaming no se toca,
    // así los lotes que llegan no mueven el scroll ni la selección.
    Effect::new(move |_| {
        let _ = state.columns.with(Vec::len);
        request_animation_frame(move || {
            if let Some(grid) = grid_ref.try_get_untracked().flatten() {
                grid.set_scroll_top(0);
            }
            scroll_top.set(0.0);
            measure_grid();
        });
    });

    // Rango montado en cada frame; un scroll solo recalcula estas filas, no las 10 000.
    let visible = Memo::new(move |_| {
        visible_range(
            state.rows.with(Vec::len),
            scroll_top.get(),
            viewport.get(),
            ROW_HEIGHT,
            OVERSCAN_ROWS,
        )
    });

    // Anchos de columna ajustados al contenido (F-07.4): se miden con las primeras filas y se
    // pueden arrastrar desde el borde de la cabecera; doble clic vuelve al ancho automático.
    const SAMPLE_ROWS: usize = 60;
    let col_overrides = RwSignal::new(Vec::<Option<f64>>::new());
    Effect::new(move |_| {
        let count = state.columns.with(Vec::len);
        col_overrides.set(vec![None; count]);
    });
    let sampled = Memo::new(move |_| state.rows.with(|rows| rows.len().min(SAMPLE_ROWS)));
    let auto_widths = Memo::new(move |_| {
        let sample = sampled.get();
        state.columns.with(|columns| {
            state.rows.with_untracked(|rows| {
                columns
                    .iter()
                    .enumerate()
                    .map(|(index, column)| {
                        let texts: Vec<String> = rows
                            .iter()
                            .take(sample)
                            .filter_map(|row| row.get(index))
                            .map(cell_text)
                            .collect();
                        fit_column_width(&column.name, texts.iter().map(String::as_str))
                    })
                    .collect::<Vec<f64>>()
            })
        })
    });
    let col_widths = Memo::new(move |_| {
        auto_widths.with(|auto| {
            col_overrides.with(|overrides| {
                auto.iter()
                    .enumerate()
                    .map(|(index, width)| overrides.get(index).copied().flatten().unwrap_or(*width))
                    .collect::<Vec<f64>>()
            })
        })
    });
    let col_drag = StoredValue::new(None::<(usize, f64, f64)>);

    // Orden local y celda activa del grid (F-07.4): solo vista, nunca reescriben el SQL.
    // Una ejecución nueva empieza sin orden ni selección heredados.
    let grid_sort = RwSignal::new(None::<GridSort>);
    let active_cell = RwSignal::new(None::<(usize, usize)>);
    // Pestañas por sentencia (F-07.8): la elegida enseña sus cifras; la del grid, sus filas.
    let active_tab = RwSignal::new(None::<u32>);
    let tabs = Memo::new(move |_| state.statements.with(|statements| result_tabs(statements)));
    let shown_tab = move || {
        active_tab
            .get()
            .or_else(|| tabs.with(|tabs| grid_statement(tabs)))
    };
    let grid_tab_selected = move || {
        tabs.with(|tabs| {
            tabs.is_empty()
                || active_tab
                    .get()
                    .is_none_or(|tab| Some(tab) == grid_statement(tabs))
        })
    };
    Effect::new(move |_| {
        let _ = state.columns.with(Vec::len);
        grid_sort.set(None);
        active_cell.set(None);
    });
    Effect::new(move |_| {
        let _ = state.run_sql.with(Option::is_some);
        active_tab.set(None);
    });
    // Al terminar, las fases se pliegan: la barra de resultados resume y «fases» las reabre.
    Effect::new(move |was_running: Option<bool>| {
        let running = state.running.get();
        if was_running == Some(true) && !running {
            state.timeline_open.set(false);
        }
        running
    });
    let outcome = move || {
        state.statements.with(|statements| {
            run_outcome(
                state.running.get(),
                state.summary.with(Option::is_some),
                state
                    .summary
                    .with(|summary| summary.as_ref().is_some_and(|summary| summary.cancelled)),
                state.error.with(Option::is_some),
                statements,
            )
        })
    };
    let has_run = move || {
        state.running.get()
            || state.summary.with(Option::is_some)
            || state.error.with(Option::is_some)
            || !state.rows.with(Vec::is_empty)
    };
    // Cifra principal: filas del grid o, sin columnas, filas afectadas.
    let shown_count = move || {
        let affected = state
            .summary
            .get()
            .filter(|_| state.columns.with(Vec::is_empty))
            .and_then(|summary| summary.affected_rows);
        match affected {
            Some(affected) => (affected, t("query.unit.affected")),
            None if state.running.get() => {
                (state.rows.with(Vec::len) as u64, t("query.unit.received"))
            }
            None => (state.rows.with(Vec::len) as u64, t("query.unit.rows")),
        }
    };
    // Se ordena al pulsar la cabecera y al terminar, no con cada volcado del streaming: hasta
    // entonces las filas nuevas quedan al final, en orden de llegada.
    let order = Memo::new(move |_| {
        let _ = state.running.get();
        let sort = grid_sort.get();
        state.rows.with_untracked(|rows| sort_order(rows, sort))
    });
    let source_row = move |display: usize| {
        order.with_untracked(|order| {
            order
                .as_ref()
                .and_then(|order| order.get(display).copied())
                .unwrap_or(display)
        })
    };
    // Alto de la cabecera fija: la fila activa nunca queda escondida debajo.
    const HEADER_HEIGHT: f64 = 26.0;
    let copied = RwSignal::new(None::<&'static str>);
    let on_grid_key = move |event: leptos::ev::KeyboardEvent| {
        let key = event.key();
        if (event.ctrl_key() || event.meta_key()) && key.eq_ignore_ascii_case("c") {
            // Con texto marcado a mano manda la copia del navegador.
            let marked = window()
                .get_selection()
                .ok()
                .flatten()
                .is_some_and(|selection| !selection.is_collapsed());
            let Some((row, column)) = active_cell.get_untracked().filter(|_| !marked) else {
                return;
            };
            let whole_row = event.shift_key();
            let text = state.rows.with_untracked(|rows| {
                let row = rows.get(source_row(row))?;
                if whole_row {
                    Some(row_tsv(row))
                } else {
                    row.get(column).map(copy_text)
                }
            });
            if let Some(text) = text {
                event.prevent_default();
                let _ = window().navigator().clipboard().write_text(&text);
                copied.set(Some(if whole_row {
                    "query.copied_row"
                } else {
                    "query.copied_cell"
                }));
            }
            return;
        }
        if !matches!(
            key.as_str(),
            "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight" | "Home" | "End"
        ) {
            return;
        }
        event.prevent_default();
        let rows = state.rows.with(Vec::len);
        let columns = state.columns.with(Vec::len);
        let next = move_cell(active_cell.get_untracked(), &key, rows, columns);
        active_cell.set(next);
        copied.set(None);
        let (Some((row, column)), Some(grid)) = (next, grid_ref.try_get_untracked().flatten())
        else {
            return;
        };
        let top = row as f64 * ROW_HEIGHT;
        let bottom = top + ROW_HEIGHT;
        let current = grid.scroll_top() as f64;
        let height = (grid.client_height() as f64 - HEADER_HEIGHT).max(ROW_HEIGHT);
        if top < current {
            grid.set_scroll_top(top as i32);
        } else if bottom > current + height {
            grid.set_scroll_top((bottom - height).ceil() as i32);
        }
        measure_grid();
        // En horizontal basta con acercar la celda ya montada al viewport.
        request_animation_frame(move || {
            let Some(cell) = document().get_element_by_id(&format!("query-cell-{row}-{column}"))
            else {
                return;
            };
            let options = web_sys::ScrollIntoViewOptions::new();
            options.set_block(web_sys::ScrollLogicalPosition::Nearest);
            options.set_inline(web_sys::ScrollLogicalPosition::Nearest);
            cell.scroll_into_view_with_scroll_into_view_options(&options);
        });
    };

    // Tras un DDL, el catálogo cacheado ya no sirve: se invalida y se vuelve a introspeccionar.
    Effect::new(move |_| {
        if let Some(connection) = state.catalog_dirty.get() {
            state.catalog_dirty.set(None);
            workspace.refresh_catalog(connection);
        }
    });

    // Con sesión conservada, volver al mapa no pierde nada: la consulta sigue y sus filas se
    // verán al volver (#55). Sin sesión, no se deja una consulta huérfana en la conexión.
    on_cleanup(move || {
        if !persistent {
            state.release();
        }
    });

    // El desbloqueo se recuerda por conexión: el banner solo se pinta en la suya. Al cambiar
    // de base se cierra el diálogo y se limpia el texto, pero no el desbloqueo ya logrado.
    Effect::new(move |_| {
        let _ = workspace.open.get();
        state.unlock_open.set(false);
        state.unlock_name.set(String::new());
        state.unlock_error.set(None);
    });

    let connection_name = Memo::new(move |_| {
        let db = workspace.open.get()?;
        workspace.targets.with(|targets| {
            targets
                .get(&db.connection)
                .map(|target| target.name.clone())
        })
    });

    // Solo las conexiones de producción (solo lectura) necesitan desbloqueo.
    let locked = move || {
        let Some(db) = workspace.open.get() else {
            return false;
        };
        let read_only = workspace.targets.with(|targets| {
            targets
                .get(&db.connection)
                .is_some_and(|target| target.read_only)
        });
        read_only && !workspace.is_unlocked(&db.connection)
    };
    let unlocked_here = move || {
        let Some(db) = workspace.open.get() else {
            return false;
        };
        workspace.is_unlocked(&db.connection)
    };

    let submit_unlock = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        let Some(db) = workspace.open.get_untracked() else {
            return;
        };
        let Some(name) = workspace.targets.with_untracked(|targets| {
            targets
                .get(&db.connection)
                .map(|target| target.name.clone())
        }) else {
            return;
        };
        let input = state.unlock_name.get_untracked();
        if let Err(message) = unlock_confirmation(&name, &input) {
            state.unlock_error.set(Some(message.to_owned()));
            return;
        }
        state.unlock_error.set(None);
        let connection = db.connection;
        spawn_local(async move {
            match ipc::unlock_connection(connection.clone(), input.trim().to_owned()).await {
                Ok(()) => {
                    workspace.unlocked.update(|unlocked| {
                        unlocked.insert(connection);
                    });
                    state.unlock_open.set(false);
                    state.unlock_name.set(String::new());
                }
                Err(error) => state.unlock_error.set(Some(error.message().to_owned())),
            }
        });
    };

    let valid_confirmation = move || {
        connection_name
            .get()
            .is_some_and(|name| unlock_confirmation(&name, &state.unlock_name.get()).is_ok())
    };

    // Código estable de carta (`S-04·2`), el mismo que la placa del mapa y la columna.
    let chart_code = Memo::new(move |_| {
        let db = workspace.open.get()?;
        workspace.map.with(|map| {
            let (index, server) = map
                .as_ref()?
                .servers
                .iter()
                .enumerate()
                .find(|(_, server)| server.id == db.connection)?;
            let code = server_code(index);
            let position = server
                .databases
                .iter()
                .position(|database| database.name == db.database);
            Some(position.map_or(code.clone(), |position| database_code(&code, position)))
        })
    });

    let db_label = Memo::new(move |_| {
        let db = workspace.open.get()?;
        let connection = workspace
            .targets
            .with(|targets| {
                targets
                    .get(&db.connection)
                    .map(|target| target.name.clone())
            })
            .unwrap_or_else(|| db.connection.clone());
        Some((db.database, connection))
    });

    // Exportación de resultados (F-16): el nombre usa la tabla consultada; si no hay una sola
    // clara, un nombre neutro. La descarga no toca disco ni la red.
    let export_open = RwSignal::new(false);
    let export_results = move |format: ExportFormat| {
        let rows = state.rows.get_untracked();
        if rows.is_empty() {
            return;
        }
        let columns = state.columns.get_untracked();
        let Some(db) = workspace.open.get_untracked() else {
            return;
        };
        let connection = workspace
            .targets
            .with_untracked(|targets| {
                targets
                    .get(&db.connection)
                    .map(|target| target.name.clone())
            })
            .unwrap_or_else(|| db.connection.clone());
        // La tabla sale del `FROM` ejecutado, no de lo que esté seleccionado en el árbol.
        let table = state.result_table.get_untracked().unwrap_or_default();
        let name = table.last().cloned().unwrap_or_default();

        // El dialecto del `INSERT` es el del motor, no el resaltado elegido en el editor.
        let dialect = engine
            .get_untracked()
            .map(SqlDialect::from_engine)
            .unwrap_or_default();
        let content = export_rows(&columns, &rows, &table, dialect, format);
        let filename = results_filename(&connection, &db.database, &name, format);
        download(&filename, &content, format.mime());
        export_open.set(false);
    };
    let close_export = window_event_listener(leptos::ev::click, move |_| export_open.set(false));
    on_cleanup(move || close_export.remove());

    // IA inline (F-20): solo propone; aplicar escribe en el editor y ejecutar sigue usando el
    // flujo de vista previa y confirmación firmada.
    let shell = expect_context::<Shell>();
    let ai_target = move || {
        workspace.open.get_untracked().map(|db| {
            let table = workspace
                .selected
                .get_untracked()
                .filter(|table| table.db == db)
                .map(|table| table.table);
            (db.connection, db.database, table)
        })
    };
    let submit_ai = move || {
        let Some((connection, database, table)) = ai_target() else {
            state
                .ai_error
                .set(Some(AiIssue::Failed(t("query.ai.open_db").to_owned())));
            return;
        };
        state.request_ai(
            connection,
            database,
            table,
            dialect.get_untracked().rewrite_name().to_owned(),
        );
    };
    let run_quick_ai = move |instruction: &'static str| {
        state.ai_instruction.set(instruction.to_owned());
        submit_ai();
    };
    let ai_changed = Memo::new(move |_| {
        state.ai_suggestion.with(|suggestion| {
            suggestion.as_ref().is_some_and(|suggestion| {
                state
                    .ai_base_sql
                    .with(|base| base.as_deref() != Some(suggestion.sql.as_str()))
            })
        })
    });
    let ai_can_undo = Signal::derive(move || {
        state.ai_applied.with(|applied| {
            applied
                .as_ref()
                .is_some_and(|applied| applied.undo(&state.sql.get()).is_some())
        })
    });
    let copy_ai = move |text: String| {
        if let Some(window) = web_sys::window() {
            let _ = window.navigator().clipboard().write_text(&text);
        }
    };

    // El botón de confirmación solo se habilita con token vigente y, en producción, nombre exacto.
    let preview_ready = move || {
        let Some(preview) = state.preview.get() else {
            return false;
        };
        let Some(name) = connection_name.get() else {
            return false;
        };
        confirmation_for(&preview, &name, &state.typed_confirmation.get()).is_ok()
    };

    // Esc cierra primero la confirmación y después cancela la consulta, esté donde esté el foco:
    // sin esto la vista de esquema abandonaba la base con la confirmación abierta.
    on_document_keydown(move |event| {
        if event.key() != "Escape" {
            return;
        }
        let taken = event.default_prevented() || modal_open();
        let action = query_escape(
            taken,
            state.confirm_pending.try_get_untracked().unwrap_or(false),
            state.running.try_get_untracked().unwrap_or(false),
        );
        match action {
            Some(QueryEscape::CancelConfirmation) => state.cancel_confirmation(),
            Some(QueryEscape::CancelRun) => state.cancel(),
            None => return,
        }
        event.prevent_default();
    });

    // Ctrl/⌘+Mayús+M alterna maximizar/restaurar desde cualquier parte de la base abierta.
    let maximize_shortcut = window_event_listener(leptos::ev::keydown, move |event| {
        if (event.ctrl_key() || event.meta_key())
            && event.shift_key()
            && event.key().eq_ignore_ascii_case("m")
        {
            event.prevent_default();
            toggle_maximize(workspace, true);
        }
    });
    on_cleanup(move || maximize_shortcut.remove());

    // Abrir en ventana (F-06): la ventana nueva reutiliza el mismo SQL visible, sin secretos.
    // El panel actual no se remonta; si el navegador no es Tauri se explica sin romper nada.
    let window_error = RwSignal::new(None::<String>);
    let open_window = move |_| {
        let Some(db) = workspace.open.get_untracked() else {
            return;
        };
        let sql = state.sql.get_untracked();
        let sql = (!sql.trim().is_empty()).then_some(sql);
        window_error.set(None);
        spawn_local(async move {
            if let Err(error) = ipc::open_query_window(db.connection, db.database, sql).await {
                window_error.set(Some(error.message().to_owned()));
            }
        });
    };

    view! {
        <aside
            class="query-panel"
            aria-label=move || t("query.panel_aria")
            class:query-panel--center=move || workspace.query_placement.get().is_center()
            style=move || {
                format!(
                    "--query-width:{:.0}px;--query-height:{:.0}px;--editor-height:{:.0}px",
                    workspace.query_width.get(),
                    workspace.query_height.get(),
                    workspace.editor_height.get(),
                )
            }
        >
            <Show when=move || workspace.query_placement.get() == QueryPlacement::Right>
                <PanelResizer
                    edge=Signal::derive(|| Edge::Left)
                    size=workspace.query_width
                    limits=QUERY_LIMITS
                    storage_key="arka.layout.query-width"
                    label="resize.query"
                />
            </Show>
            <Show when=move || workspace.query_placement.get() == QueryPlacement::Top>
                <PanelResizer
                    edge=Signal::derive(|| Edge::Bottom)
                    size=workspace.query_height
                    limits=QUERY_LIMITS
                    storage_key="arka.layout.query-height"
                    label="resize.query"
                />
            </Show>
            <header class="query-panel__header">
                <div class="query-panel__heading">
                <h2 class="query-panel__title">
                    {move || match db_label.get() {
                        Some((database, connection)) => {
                            let title = format!("{connection} › {database}");
                            view! {
                                <span class="arka-sr-only">{move || t("query.title")}": "</span>
                                <span class="query-panel__path arka-name" title=title>
                                    <span class="query-panel__conn">{connection}</span>
                                    <span class="query-panel__sep" aria-hidden="true">"›"</span>
                                    <span class="query-panel__base">{database}</span>
                                </span>
                                <code class="query-panel__code" title=move || t("query.code_title")>
                                    {move || match chart_code.get() {
                                        Some(code) => format!("{code} · {}", dialect.get().key()),
                                        None => dialect.get().key().to_owned(),
                                    }}
                                </code>
                            }
                            .into_any()
                        }
                        None => view! {
                            <span class="query-panel__path arka-name">{move || t("query.title")}</span>
                        }
                        .into_any(),
                    }}
                </h2>
                <div
                    class="query-panel__placement"
                    role="group"
                    aria-label=move || t("query.placement.group")
                >
                    {QueryPlacement::ALL
                        .into_iter()
                        .map(|placement| {
                            view! {
                                <button
                                    type="button"
                                    class="query-panel__placement-button"
                                    aria-pressed=move || {
                                        (workspace.query_placement.get() == placement).to_string()
                                    }
                                    title=move || t(placement.label_key())
                                    aria-label=move || t(placement.label_key())
                                    on:click=move |_| workspace.query_placement.set(placement)
                                >
                                    {placement_icon(placement)}
                                </button>
                            }
                        })
                        .collect_view()}
                    <button
                        type="button"
                        class="query-panel__placement-button"
                        aria-pressed=move || workspace.query_placement.get().is_center().to_string()
                        title=move || {
                            let label = if workspace.query_placement.get().is_center() {
                                t("query.placement.restore")
                            } else {
                                t(QueryPlacement::Center.label_key())
                            };
                            format!("{label} ({})", shortcut(t("query.key.shift_m")))
                        }
                        aria-label=move || t(QueryPlacement::Center.label_key())
                        aria-keyshortcuts="Control+Shift+M Meta+Shift+M"
                        on:click=move |_| toggle_maximize(workspace, false)
                    >
                        {move || if workspace.query_placement.get().is_center() {
                            restore_icon()
                        } else {
                            placement_icon(QueryPlacement::Center)
                        }}
                    </button>
                    <button
                        type="button"
                        class="query-panel__placement-button"
                        title=move || t("query.placement.window")
                        aria-label=move || t("query.placement.window")
                        on:click=open_window
                    >
                        <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true">
                            <rect x="3" y="5" width="12" height="11" rx="2" />
                            <path d="M9 20h9a3 3 0 0 0 3-3V8" />
                        </svg>
                    </button>
                    <button
                        type="button"
                        class="query-panel__placement-button"
                        title=move || t("query.hide")
                        aria-label=move || t("query.hide")
                        on:click=move |_| workspace.query_visible.set(false)
                    >
                        <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true">
                            <path d="M6 6l12 12M18 6L6 18" />
                        </svg>
                    </button>
                </div>
                </div>

                <div class="query-panel__toolbar" role="toolbar" aria-label=move || t("query.toolbar")>
                    <button
                        type="button"
                        class="button button--primary query-panel__run"
                        title=move || {
                            if can_run_selection() {
                                tf(
                                    "query.run_selection_title",
                                    &[("keys", &shortcut(t("query.key.enter")))],
                                )
                            } else {
                                tf(
                                    "query.run_title",
                                    &[
                                        ("keys", &shortcut(t("query.key.enter"))),
                                        ("all_keys", &shortcut(t("query.key.shift_enter"))),
                                    ],
                                )
                            }
                        }
                        aria-keyshortcuts="Control+Enter Meta+Enter"
                        disabled=move || state.running.get()
                        on:click=move |_| start_query(workspace, state, false)
                    >
                        <svg class="query-icon" viewBox="0 0 24 24" width="12" height="12" aria-hidden="true">
                            <path d="M7 5v14l11-7z" />
                        </svg>
                        {move || {
                            if can_run_selection() {
                                t("query.execute_selection")
                            } else {
                                t("query.execute")
                            }
                        }}
                    </button>
                    <button
                        type="button"
                        class="button"
                        title=move || t("query.cancel_title")
                        aria-keyshortcuts="Escape"
                        disabled=move || !state.running.get() || state.cancelling.get()
                        on:click=move |_| state.cancel()
                    >
                        {move || t("query.cancel")}
                    </button>
                    <div class="export-menu">
                        <button
                            type="button"
                            class="button export-menu__toggle"
                            aria-haspopup="menu"
                            aria-expanded=move || export_open.get().to_string()
                            title=move || {
                                let rows = state.rows.with(Vec::len);
                                if rows == 0 {
                                    t("query.export.no_rows").to_owned()
                                } else {
                                    tf(
                                        "query.export.ready",
                                        &[("count", &format_count(rows as u64))],
                                    )
                                }
                            }
                            disabled=move || state.rows.with(Vec::is_empty)
                            on:click=move |event| {
                                event.stop_propagation();
                                export_open.update(|open| *open = !*open);
                            }
                        >
                            {move || t("erd.export")}
                        </button>
                        {move || export_open.get().then(move || view! {
                            <div class="export-menu__list" role="menu" aria-label=move || t("query.export.format")>
                                {ExportFormat::ALL.into_iter().map(|format| view! {
                                    <button
                                        type="button"
                                        role="menuitem"
                                        class="export-menu__item"
                                        on:click=move |event| {
                                            event.stop_propagation();
                                            export_results(format);
                                        }
                                    >
                                        {move || format.label()}
                                    </button>
                                }).collect_view()}
                                <p class="export-menu__note" role="note">
                                    {move || t("query.export.sensitive")}
                                </p>
                            </div>
                        })}
                    </div>
                    <button
                        type="button"
                        class="button button--ghost query-panel__icon-button"
                        title=move || t("query.clear_results")
                        aria-label=move || t("query.clear")
                        disabled=move || state.running.get()
                        on:click=move |_| state.clear()
                    >
                        <svg class="query-icon" viewBox="0 0 24 24" width="15" height="15" aria-hidden="true">
                            <path d="M4 7h16M10 11v6M14 11v6M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M9 7V4h6v3" />
                        </svg>
                    </button>
                    <button
                        type="button"
                        class="button button--ghost query-panel__ai"
                        aria-expanded=move || state.ai_open.get().to_string()
                        aria-controls="query-ai"
                        title=move || t("query.ai.title")
                        on:click=move |_| state.ai_open.update(|open| *open = !*open)
                    >
                        <span class="query-panel__ai-spark" aria-hidden="true">{glyphs::stroke(glyphs::SPARK, 14)}</span>
                        {move || t("advisor.source.ai")}
                    </button>
                    <label class="query-panel__language" title=move || t("query.language")>
                        <span class="arka-sr-only">{move || t("query.language")}</span>
                        <select
                            class="query-panel__select"
                            prop:value=move || editor_state.dialect.get().key()
                            on:change=move |event| {
                                editor_state
                                    .dialect
                                    .set(SqlDialect::from_key(&event_target_value(&event)));
                            }
                        >
                            {SqlDialect::all()
                                .iter()
                                .map(|dialect| view! {
                                    <option value=dialect.key()>{move || dialect.label()}</option>
                                })
                                .collect_view()}
                        </select>
                    </label>
                    <label class="query-panel__toggle">
                        <input
                            type="checkbox"
                            prop:checked=move || state.continue_on_error.get()
                            on:change=move |event| {
                                state.continue_on_error.set(event_target_checked(&event))
                            }
                        />
                        <span>{move || t("query.continue_on_error")}</span>
                    </label>
                </div>
            </header>

            {move || window_error.get().map(|message| view! {
                <p class="query-panel__window-error" role="alert">{message}</p>
            })}

            <Show when=move || unlocked_here()>
                <p class="query-unlock-banner" role="status">
                    {warn_icon()}
                    <span>{move || t("query.unlocked")}</span>
                </p>
            </Show>

            <Show when=move || locked() && !state.unlock_open.get()>
                <div class="query-unlock">
                    <button
                        type="button"
                        class="button button--ghost query-unlock__open"
                        aria-haspopup="dialog"
                        on:click=move |_| {
                            state.unlock_error.set(None);
                            state.unlock_open.set(true);
                        }
                    >
                        {move || t("query.unlock_write")}
                    </button>
                </div>
            </Show>

            <Show when=move || locked() && state.unlock_open.get()>
                <form class="query-unlock" on:submit=submit_unlock>
                    <label class="query-unlock__label" for="query-unlock-name">
                        {move || tf(
                            "query.unlock_prompt",
                            &[("name", &connection_name.get().unwrap_or_default())],
                        )}
                    </label>
                    <div class="query-unlock__row">
                        <input
                            id="query-unlock-name"
                            class="field"
                            type="text"
                            autocomplete="off"
                            spellcheck="false"
                            prop:value=move || state.unlock_name.get()
                            on:input=move |event| state.unlock_name.set(event_target_value(&event))
                        />
                        <button
                            type="submit"
                            class="button button--danger"
                            disabled=move || !valid_confirmation()
                        >
                            {move || t("query.unlock")}
                        </button>
                        <button
                            type="button"
                            class="button"
                            on:click=move |_| {
                                state.unlock_open.set(false);
                                state.unlock_error.set(None);
                                state.unlock_name.set(String::new());
                            }
                        >
                            {move || t("common.cancel")}
                        </button>
                    </div>
                    {move || state.unlock_error.get().map(|message| view! {
                        <p class="query-unlock__error" role="alert">{message}</p>
                    })}
                </form>
            </Show>

            <div class="query-panel__editor">
                // Separador horizontal editor/resultados: el editor no desaparece al ejecutar
                // y el grid ocupa todo lo que queda debajo.
                <PanelResizer
                    edge=Signal::derive(|| Edge::Bottom)
                    size=workspace.editor_height
                    limits=EDITOR_LIMITS
                    storage_key="arka.layout.editor-height"
                    label="resize.editor"
                />
                <SqlEditor
                    state=editor_state
                    database=database
                    running=Signal::derive(move || state.running.get())
                    confirm_pending=Signal::derive(move || state.confirm_pending.get())
                    marks=marks
                    on_run=Callback::new(move |all: bool| {
                        start_query(workspace, state, all)
                    })
                    on_cancel=Callback::new(move |_: ()| state.cancel())
                    on_clear_confirmation=Callback::new(move |_: ()| {
                        state.cancel_confirmation()
                    })
                />
            </div>

            // La IA solo ocupa sitio cuando se pide desde el botón «IA» de la cabecera.
            <section
                id="query-ai"
                class="query-ai"
                aria-label=move || t("query.ai.aria")
                style:display=move || if state.ai_open.get() { "" } else { "none" }
            >
                <Show when=move || state.ai_open.get()>
                    <div class="query-ai__head">
                        <span class="query-ai__spark" aria-hidden="true">{glyphs::stroke(glyphs::SPARK, 14)}</span>
                        <span class="query-ai__label">{move || t("advisor.source.ai")}</span>
                        <span class="query-ai__toggle-hint">{move || t("query.ai.heading")}</span>
                        <button
                            type="button"
                            class="query-ai__close"
                            aria-label=move || t("query.ai.close")
                            title=move || t("query.ai.close")
                            on:click=move |_| state.ai_open.set(false)
                        >
                            <svg viewBox="0 0 24 24" width="14" height="14" aria-hidden="true">
                                <path d="M6 6l12 12M18 6L6 18" />
                            </svg>
                        </button>
                    </div>
                    <div id="query-ai-body" class="query-ai__body">
                        <div class="query-ai__quick" role="group" aria-label=move || t("query.ai.quick")>
                            <button
                                type="button"
                                class="query-ai__quick-item"
                                disabled=move || {
                                    state.ai_busy.get()
                                        || state.sql.with(|sql| sql.trim().is_empty())
                                }
                                on:click=move |_| run_quick_ai(t("query.ai.prompt.explain"))
                            >
                                {move || t("query.ai.explain")}
                            </button>
                            <button
                                type="button"
                                class="query-ai__quick-item"
                                disabled=move || {
                                    state.ai_busy.get()
                                        || state.sql.with(|sql| sql.trim().is_empty())
                                }
                                on:click=move |_| run_quick_ai(t("query.ai.prompt.optimize"))
                            >
                                {move || t("query.ai.optimize")}
                            </button>
                            <button
                                type="button"
                                class="query-ai__quick-item"
                                disabled=move || {
                                    state.ai_busy.get()
                                        || state.sql.with(|sql| sql.trim().is_empty())
                                }
                                on:click=move |_| run_quick_ai(t("query.ai.prompt.filter"))
                            >
                                {move || t("query.ai.filter")}
                            </button>
                            <button
                                type="button"
                                class="query-ai__quick-item"
                                disabled=move || {
                                    state.ai_busy.get()
                                        || state.sql.with(|sql| sql.trim().is_empty())
                                }
                                on:click=move |_| run_quick_ai(t("query.ai.prompt.format"))
                            >
                                {move || t("query.ai.format")}
                            </button>
                        </div>

                        <div class="query-ai__composer">
                            <input
                                class="field"
                                type="text"
                                aria-label=move || t("query.ai.instruction")
                                placeholder=move || t("query.ai.placeholder")
                                autocomplete="off"
                                spellcheck="false"
                                prop:value=move || state.ai_instruction.get()
                                on:input=move |event| {
                                    state.ai_instruction.set(event_target_value(&event))
                                }
                                on:keydown=move |event| {
                                    if event.key() == "Enter" {
                                        event.prevent_default();
                                        submit_ai();
                                    }
                                }
                            />
                            <button
                                type="button"
                                class="button button--primary"
                                disabled=move || {
                                    state.ai_busy.get()
                                        || state.ai_instruction.with(|instruction| instruction.trim().is_empty())
                                        || state.sql.with(|sql| sql.trim().is_empty())
                                }
                                on:click=move |_| submit_ai()
                            >
                                {move || if state.ai_busy.get() {
                                    t("query.ai.generating")
                                } else {
                                    t("query.ai.generate")
                                }}
                            </button>
                        </div>

                        <Show when=move || {
                            state.has_selection.get()
                                && !state.selection.with(|selection| selection.trim().is_empty())
                        }>
                            <p class="query-ai__hint">
                                {move || t("query.ai.send_hint")}
                            </p>
                        </Show>

                        <Show when=move || state.sql.with(|sql| sql.trim().is_empty())>
                            <p class="query-ai__hint">
                                {move || t("query.ai.need_sql")}
                            </p>
                        </Show>

                        <Show when=move || state.ai_busy.get()>
                            <div class="query-ai__busy" role="status">
                                <span class="query-ai__spinner" aria-hidden="true"></span>
                                <span>{move || t("query.ai.generating_proposal")}</span>
                                <button
                                    type="button"
                                    class="button button--ghost"
                                    on:click=move |_| state.discard_ai()
                                >
                                    {move || t("query.ai.discard")}
                                </button>
                            </div>
                        </Show>

                        {move || state.ai_error.get().map(|issue| match issue {
                            AiIssue::NotConfigured => view! {
                                <p class="query-ai__error" role="alert">
                                    {warn_icon()}
                                    <span>
                                        {move || t("query.ai.not_configured")}
                                        <button
                                            type="button"
                                            class="link-button"
                                            on:click=move |_| {
                                                shell.dialog.set(Some(Tab::Assistant))
                                            }
                                        >
                                            {move || t("query.ai.settings_link")}
                                        </button>
                                    </span>
                                </p>
                            }
                            .into_any(),
                            AiIssue::Failed(message) => view! {
                                <p class="query-ai__error" role="alert">
                                    {warn_icon()}
                                    <span>{message}</span>
                                </p>
                            }
                            .into_any(),
                        })}

                        {move || state.ai_suggestion.get().map(|suggestion| {
                            let summary = summarize(&suggestion);
                            let diff = state.ai_base_sql.with(|base| {
                                base.as_deref()
                                    .map(|base| diff_lines(base, &suggestion.sql))
                                    .unwrap_or_default()
                            });
                            let changed = ai_changed.get();
                            let copy_sql = suggestion.sql.clone();
                            let explanation = suggestion.explanation.clone();

                            view! {
                                <div class="query-ai__result">
                                    <div class="query-ai__result-head">
                                        <strong>{move || t("query.ai.proposal")}</strong>
                                        {summary.estimated_tokens.map(|tokens| view! {
                                            <span class="query-ai__tokens">
                                                {tf("query.ai.tokens", &[("tokens", &tokens.to_string())])}
                                            </span>
                                        })}
                                    </div>
                                    <p class="query-ai__explanation">{explanation}</p>

                                    {summary.destructive_notice.map(|notice| view! {
                                        <p class="query-ai__danger" role="alert">
                                            {warn_icon()}
                                            <span>{notice}</span>
                                        </p>
                                    })}

                                    {(!summary.warnings.is_empty()).then(|| view! {
                                        <ul class="query-ai__warnings" aria-label=move || t("query.ai.warnings")>
                                            {summary.warnings.iter().map(|warning| view! {
                                                <li>
                                                    <span aria-hidden="true">"•"</span>
                                                    <span>{warning.clone()}</span>
                                                </li>
                                            }).collect_view()}
                                        </ul>
                                    })}

                                    <div class="query-ai__diff-wrap">
                                        <p class="query-ai__diff-title">
                                            {move || t("query.ai.diff_aria")}
                                        </p>
                                        <ol class="query-ai__diff" aria-label=move || t("query.ai.diff_title")>
                                            {diff.into_iter().map(|line| {
                                                let class = format!(
                                                    "query-ai__diff-line query-ai__diff-line--{}",
                                                    line.class(),
                                                );
                                                let label = format!("{}: {}", line.label(), line.text());
                                                view! {
                                                    <li class=class aria-label=label>
                                                        <span class="query-ai__diff-sign" aria-hidden="true">
                                                            {line.sign()}
                                                        </span>
                                                        <code class="query-ai__diff-text">
                                                            {line.text().to_owned()}
                                                        </code>
                                                    </li>
                                                }
                                            }).collect_view()}
                                        </ol>
                                    </div>

                                    {(!changed).then(|| view! {
                                        <p class="query-ai__hint">
                                            {move || t("query.ai.no_change")}
                                        </p>
                                    })}

                                    <div class="query-ai__actions">
                                        <button
                                            type="button"
                                            class="button button--primary"
                                            disabled=move || !ai_changed.get() || state.running.get()
                                            on:click=move |_| state.apply_ai(ApplyTarget::Editor)
                                        >
                                            {move || t("query.ai.apply")}
                                        </button>
                                        <button
                                            type="button"
                                            class="button"
                                            disabled=move || {
                                                !ai_changed.get()
                                                    || !state.has_selection.get()
                                                    || state.running.get()
                                            }
                                            on:click=move |_| state.apply_ai(ApplyTarget::Selection)
                                        >
                                            {move || t("query.ai.replace_selection")}
                                        </button>
                                        <button
                                            type="button"
                                            class="button"
                                            on:click=move |_| copy_ai(copy_sql.clone())
                                        >
                                            {move || t("common.copy")}
                                        </button>
                                        <button
                                            type="button"
                                            class="button button--ghost"
                                            on:click=move |_| state.discard_ai()
                                        >
                                            {move || t("query.ai.discard")}
                                        </button>
                                        <span class="query-ai__note">
                                            {move || t("query.ai.apply_hint")}
                                        </span>
                                    </div>
                                </div>
                            }
                        })}

                        <Show when=move || ai_can_undo.get()>
                            <p class="query-ai__undo" role="status">
                                <span aria-hidden="true">"↶"</span>
                                <span>{move || t("query.ai.applied")}</span>
                                <button
                                    type="button"
                                    class="button button--ghost"
                                    disabled=move || state.running.get()
                                    on:click=move |_| state.undo_ai()
                                >
                                    {move || t("common.undo")}
                                </button>
                            </p>
                        </Show>
                    </div>
                </Show>
            </section>

            // Fases visibles mientras se ejecuta o a petición («fases» en la barra de resultados).
            <Show when=move || state.running.get() || state.timeline_open.get()>
                <QueryTimeline
                    phases=Signal::derive(move || state.phases.get())
                    total_ms=Signal::derive(move || {
                        state.summary.get().map(|summary| summary.duration_ms)
                    })
                    open=state.timeline_open
                />
            </Show>

            <Show when=move || state.confirm_pending.get() && state.preview.get().is_some()>
                {move || state.preview.get().map(|preview| {
                    let total = preview.statements.len();
                    let expires = preview.expires_in_ms / 1_000;
                    let requires_typed = preview.requires_typed_confirmation;
                    let destructive = preview.destructive;
                    let pending_sql = state.pending_sql.get_untracked().unwrap_or_default();
                    let rows = preview
                        .statements
                        .iter()
                        .map(|statement| {
                            let label = tf(
                                "query.confirm.statement",
                                &[
                                    ("number", &statement.index.saturating_add(1).to_string()),
                                    ("kind", statement_kind_label(statement.kind)),
                                ],
                            );
                            let range = tf(
                                "query.confirm.range",
                                &[
                                    ("start", &statement.start.to_string()),
                                    ("end", &statement.end.to_string()),
                                ],
                            );
                            let sql = pending_sql
                                .get(statement.start..statement.end)
                                .map(str::trim)
                                .unwrap_or_default();
                            let sql = if sql.chars().count() > 280 {
                                format!("{}…", sql.chars().take(280).collect::<String>())
                            } else {
                                sql.to_owned()
                            };
                            view! {
                                <li
                                    class=if statement.destructive {
                                        "query-warning__statement query-warning__statement--danger"
                                    } else {
                                        "query-warning__statement"
                                    }
                                >
                                    <span class="query-warning__icon" aria-hidden="true">
                                        {if statement.destructive {
                                            warn_icon()
                                        } else {
                                            "•".into_any()
                                        }}
                                    </span>
                                    <span>{label}</span>
                                    <span class="query-warning__range">{range}</span>
                                    {statement
                                        .destructive
                                        .then(|| view! {
                                            <span class="query-warning__badge">{move || t("query.confirm.destructive_badge")}</span>
                                        })}
                                    <code class="query-warning__sql">{sql}</code>
                                </li>
                            }
                        })
                        .collect_view();

                    view! {
                        <div
                            class="query-warning"
                            role="alertdialog"
                            aria-labelledby="query-confirm-title"
                        >
                            <p id="query-confirm-title" class="query-warning__title">
                                {warn_icon()}
                                {if destructive {
                                    t("query.confirm.destructive")
                                } else {
                                    t("query.confirm.required")
                                }}
                            </p>
                            <p class="query-warning__meta">
                                {tf(
                                    "query.confirm.meta",
                                    &[("total", &total.to_string()), ("expires", &expires.to_string())],
                                )}
                            </p>
                            <ul class="query-warning__statements">{rows}</ul>

                            <Show when=move || requires_typed>
                                <label class="query-warning__typed" for="query-confirm-typed">
                                    {move || tf(
                                        "query.confirm_typed",
                                        &[("name", &connection_name.get().unwrap_or_default())],
                                    )}
                                </label>
                                <input
                                    id="query-confirm-typed"
                                    class="field"
                                    type="text"
                                    autocomplete="off"
                                    spellcheck="false"
                                    prop:value=move || state.typed_confirmation.get()
                                    on:input=move |event| {
                                        state.typed_confirmation.set(event_target_value(&event))
                                    }
                                />
                            </Show>

                            <div class="query-warning__actions">
                                <button
                                    type="button"
                                    class="button button--danger"
                                    disabled=move || !preview_ready()
                                    on:click=move |_| confirm_query(workspace, state)
                                >
                                    {move || t("query.execute")}
                                </button>
                                <button
                                    type="button"
                                    class="button"
                                    on:click=move |_| state.cancel_confirmation()
                                >
                                    {move || t("query.cancel")}
                                </button>
                            </div>
                        </div>
                    }
                })}
            </Show>

            // El error del motor o, con «continuar en error», la primera sentencia fallida.
            {move || {
                let failure = state
                    .error
                    .get()
                    .or_else(|| state.statements.with(|statements| statement_failure(statements)));
                failure.map(|message| view! {
                <div class="query-state query-state--error" role="alert">
                    <span class="query-state__icon">{state_icon("error")}</span>
                    <p class="query-state__title">{move || t("query.failed")}</p>
                    <p class="query-state__body">
                        {move || t("query.failed_body")}
                    </p>
                    <pre class="query-state__message">{message}</pre>
                </div>
                })
            }}

            <div class="query-panel__results">
                <Show when=move || state.summary.get().is_some_and(|summary| summary.cancelled)>
                    <div class="query-state query-state--cancelled" role="status">
                        <span class="query-state__icon">{state_icon("cancelled")}</span>
                        <p class="query-state__title">{move || t("query.cancelled")}</p>
                        <p class="query-state__body">
                            {move || tf(
                                "query.cancelled_body",
                                &[("count", &format_count(state.rows.with(Vec::len) as u64))],
                            )}
                        </p>
                    </div>
                </Show>

                // Barra de resultados: pestañas por sentencia a la izquierda; veredicto, cifras,
                // rango visible y «fases» a la derecha. Sustituye al pie y al bloque de progreso.
                <Show when=has_run>
                <div class="query-bar">
                <Show when=move || !tabs.with(Vec::is_empty)>
                    <div class="query-tabs" role="tablist" aria-label=move || t("query.tabs")>
                        {move || tabs.get().into_iter().map(|tab| {
                            let index = tab.index;
                            let number = tab.number();
                            let meta = {
                                let mut parts = Vec::new();
                                if let Some(rows) = tab.rows {
                                    let key = if tab.truncated { "query.rows_truncated" } else { "query.rows" };
                                    parts.push(tf(key, &[("count", &format_count(rows))]));
                                } else if let Some(affected) = tab.affected {
                                    parts.push(tf("query.affected", &[("count", &format_count(affected))]));
                                } else {
                                    parts.push(statement_state_label(tab.state).to_owned());
                                }
                                if let Some(ms) = tab.duration_ms {
                                    parts.push(format_duration(ms));
                                }
                                parts.join(" · ")
                            };
                            let tone = format!("query-tabs__tab query-tabs__tab--{:?}", tab.state).to_lowercase();
                            view! {
                                <button
                                    type="button"
                                    role="tab"
                                    class=tone
                                    aria-selected=move || (shown_tab() == Some(index)).to_string()
                                    title=tf(
                                        "query.tab.title",
                                        &[
                                            ("number", &number.to_string()),
                                            ("state", statement_state_label(tab.state)),
                                        ],
                                    )
                                    on:click=move |_| active_tab.set(Some(index))
                                >
                                    <span class="query-tabs__icon" aria-hidden="true">
                                        {glyphs::symbol(statement_state_symbol(tab.state), 12)}
                                    </span>
                                    <span class="query-tabs__name">{tf("query.tab.name", &[("number", &number.to_string())])}</span>
                                    <span class="query-tabs__meta">{meta}</span>
                                </button>
                            }
                        }).collect_view()}
                    </div>
                </Show>
                    <div class="query-bar__meta">
                        <span class=move || format!("query-outcome query-outcome--{}", outcome().tone())>
                            <span class="query-outcome__icon" aria-hidden="true">{move || glyphs::symbol(outcome().symbol(), 12)}</span>
                            {move || outcome().label()}
                        </span>
                        <span class="query-bar__figure">
                            <strong>{move || format_count(shown_count().0)}</strong>
                            " "
                            {move || shown_count().1}
                        </span>
                        {move || state.summary.get().map(|summary| view! {
                            <span class="query-bar__figure">
                                <strong>{format_duration(summary.duration_ms)}</strong>
                            </span>
                        })}
                        {move || {
                            let total = state.rows.with(Vec::len);
                            let (start, end) = visible.get();
                            (total > 0 && !(start == 0 && end >= total)).then(|| view! {
                                <span class="query-bar__range">
                                    {tf(
                                        "query.range",
                                        &[
                                            ("start", &format_count(start.saturating_add(1) as u64)),
                                            ("end", &format_count(end.min(total) as u64)),
                                            ("total", &format_count(total as u64)),
                                        ],
                                    )}
                                </span>
                            })
                        }}
                        {move || copied.get().map(|key| view! {
                            <span class="query-bar__range" aria-hidden="true">{t(key)}</span>
                        })}
                        <button
                            type="button"
                            class="query-bar__phases"
                            aria-expanded=move || {
                                (state.running.get() || state.timeline_open.get()).to_string()
                            }
                            disabled=move || state.running.get()
                            title=move || t("query.phases_title")
                            on:click=move |_| state.timeline_open.update(|open| *open = !*open)
                        >
                            {move || t("query.phases")}
                        </button>
                    </div>
                    <p class="arka-sr-only" aria-live="polite">
                        {move || copied.get().map(t).map_or_else(|| status_text(state), str::to_owned)}
                    </p>
                </div>
                </Show>

                // Límite de filas (F-07.1): el resultado no está completo y se dice cómo ampliarlo.
                {move || {
                    let rows = state.summary.with(|summary| {
                        state
                            .statements
                            .with(|statements| truncated_rows(summary.as_ref(), statements))
                    });
                    rows.filter(|_| grid_tab_selected()).map(|rows| view! {
                        <p class="query-truncated" role="status">
                            {warn_icon()}
                            <span>{move || tf("query.truncated", &[("count", &format_count(rows))])}</span>
                            <button
                                type="button"
                                class="link-button"
                                on:click=move |_| shell.dialog.set(Some(Tab::Editor))
                            >
                                {move || t("query.truncated_action")}
                            </button>
                        </p>
                    })
                }}

                <Show when=move || !grid_tab_selected()>
                    {move || {
                        let tab = shown_tab().and_then(|index| {
                            tabs.with(|tabs| tabs.iter().find(|tab| tab.index == index).cloned())
                        });
                        let grid_number = tabs.with(|tabs| grid_statement(tabs)).map(|index| index + 1);
                        tab.map(|tab| {
                            let figure = tab
                                .affected
                                .map(|affected| {
                                    tf("query.rows_affected", &[("count", &format_count(affected))])
                                })
                                .or_else(|| {
                                    tab.rows
                                        .map(|rows| tf("query.rows", &[("count", &format_count(rows))]))
                                })
                                .unwrap_or_else(|| t("query.no_rows_to_show").to_owned());
                            let duration = tab
                                .duration_ms
                                .map(|ms| tf("query.duration_in", &[("duration", &format_duration(ms))]))
                                .unwrap_or_default();
                            view! {
                                <div class="query-state" role="tabpanel">
                                    <span class="query-state__icon" aria-hidden="true">{glyphs::symbol(statement_state_symbol(tab.state), 18)}</span>
                                    <p class="query-state__title">
                                        {tf(
                                            "query.tab.state_title",
                                            &[
                                                ("number", &tab.number().to_string()),
                                                ("state", statement_state_label(tab.state)),
                                            ],
                                        )}
                                    </p>
                                    <p class="query-state__body">
                                        {format!("{figure}{duration}.")}
                                        {grid_number.map(|number| tf(
                                            "query.grid_statement_note",
                                            &[("number", &number.to_string())],
                                        ))}
                                    </p>
                                </div>
                            }
                        })
                    }}
                </Show>

                <Show when=move || !state.columns.with(Vec::is_empty)>
                    <div
                        class="query-grid__scroll"
                        style:display=move || if grid_tab_selected() { "" } else { "none" }
                        node_ref=grid_ref
                        tabindex="0"
                        role="region"
                        aria-label=move || t("query.grid_aria")
                        on:scroll=move |_| measure_grid()
                        on:keydown=on_grid_key
                    >
                        <table
                            class="query-grid"
                            role="grid"
                            style:width=move || col_widths.with(|widths| grid_table_width(widths))
                            aria-rowcount=move || state.rows.with(Vec::len).saturating_add(1)
                            aria-colcount=move || state.columns.with(Vec::len)
                            aria-activedescendant=move || {
                                active_cell
                                    .get()
                                    .map(|(row, column)| format!("query-cell-{row}-{column}"))
                            }
                        >
                            <colgroup>
                                {move || col_widths.with(|widths| grid_column_widths(widths)).into_iter().map(|style| {
                                    view! { <col style=style /> }
                                }).collect_view()}
                            </colgroup>
                            <thead>
                                <tr aria-rowindex="1">
                                    {move || state.columns.get().into_iter().enumerate().map(|(index, column)| {
                                        let title = tf(
                                            "query.column_title",
                                            &[
                                                ("name", &column.name),
                                                ("type", &column.data_type),
                                                (
                                                    "nullable",
                                                    if column.nullable { " · nullable" } else { "" },
                                                ),
                                            ],
                                        );
                                        view! {
                                            <th
                                                scope="col"
                                                aria-sort=move || aria_sort(grid_sort.get(), index)
                                            >
                                                <button
                                                    type="button"
                                                    class="query-grid__sort"
                                                    class:query-grid__number-head=is_numeric_type(&column.data_type)
                                                    title=title
                                                    on:click=move |_| {
                                                        grid_sort.update(|sort| *sort = next_sort(*sort, index));
                                                        active_cell.set(None);
                                                    }
                                                >
                                                    <span class="query-grid__sort-name">{column.name}</span>
                                                    <span class="query-grid__sort-icon" aria-hidden="true">
                                                        {move || match grid_sort.get() {
                                                            Some(GridSort { column, dir: SortDir::Asc }) if column == index => "↑",
                                                            Some(GridSort { column, dir: SortDir::Desc }) if column == index => "↓",
                                                            _ => "",
                                                        }}
                                                    </span>
                                                </button>
                                                // Asa de ancho: solo puntero; el ancho
                                                // automático ya es legible sin ella.
                                                <span
                                                    class="query-grid__col-resize"
                                                    aria-hidden="true"
                                                    title=move || t("query.column_resize")
                                                    on:pointerdown=move |event: web_sys::PointerEvent| {
                                                        event.prevent_default();
                                                        event.stop_propagation();
                                                        let width = col_widths.with_untracked(|widths| {
                                                            widths.get(index).copied().unwrap_or(120.0)
                                                        });
                                                        col_drag.set_value(Some((index, f64::from(event.client_x()), width)));
                                                        if let Some(target) = event
                                                            .current_target()
                                                            .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                                                        {
                                                            let _ = target.set_pointer_capture(event.pointer_id());
                                                        }
                                                    }
                                                    on:pointermove=move |event: web_sys::PointerEvent| {
                                                        let Some((column, start, width)) = col_drag.get_value() else {
                                                            return;
                                                        };
                                                        let next = drag_column_width(width, f64::from(event.client_x()) - start);
                                                        col_overrides.update(|overrides| {
                                                            if let Some(slot) = overrides.get_mut(column) {
                                                                *slot = Some(next);
                                                            }
                                                        });
                                                    }
                                                    on:pointerup=move |_| col_drag.set_value(None)
                                                    on:pointercancel=move |_| col_drag.set_value(None)
                                                    on:click=move |event| event.stop_propagation()
                                                    on:dblclick=move |_| {
                                                        col_overrides.update(|overrides| {
                                                            if let Some(slot) = overrides.get_mut(index) {
                                                                *slot = None;
                                                            }
                                                        });
                                                    }
                                                ></span>
                                            </th>
                                        }
                                    }).collect_view()}
                                </tr>
                            </thead>
                            <tbody>
                                // Hueco superior: conserva la altura real del scroll sin montar
                                // las filas que quedan por encima del viewport.
                                {move || {
                                    let (start, _) = visible.get();
                                    spacer_row(start, state.columns.with(Vec::len))
                                }}
                                // Solo se rehacen si cambian el rango, el orden o el resultado: ni las
                                // flechas ni los lotes que caen fuera de la vista las tocan.
                                {move || {
                                    state.columns.track();
                                    order.track();
                                    let (start, end) = visible.get();
                                    state.rows.with_untracked(|rows| {
                                        let end = end.min(rows.len());
                                        let start = start.min(end);
                                        (start..end)
                                            .filter_map(|index| {
                                                rows.get(source_row(index)).map(|row| (index, row))
                                            })
                                            .map(|(index, row)| {
                                                let selected = move || {
                                                    active_cell.get().is_some_and(|(row, _)| row == index)
                                                };
                                                view! {
                                                    <tr
                                                        class="query-grid__row"
                                                        class:is-selected=selected
                                                        data-row=index
                                                        aria-rowindex={index + 2}
                                                    >
                                                        {row.iter().enumerate().map(|(column, cell)| {
                                                            let text = cell_text(cell);
                                                            let title = text.clone();
                                                            let is_active = move || active_cell.get() == Some((index, column));
                                                            view! {
                                                                <td
                                                                    id=format!("query-cell-{index}-{column}")
                                                                    role="gridcell"
                                                                    class=cell_class(cell)
                                                                    class:is-active=is_active
                                                                    aria-selected=move || is_active().to_string()
                                                                    title=title
                                                                    on:click=move |_| active_cell.set(Some((index, column)))
                                                                >
                                                                    {text}
                                                                </td>
                                                            }
                                                        }).collect_view()}
                                                    </tr>
                                                }
                                            })
                                            .collect_view()
                                    })
                                }}
                                // Hueco inferior con las filas que aún no se han montado.
                                {move || {
                                    let total = state.rows.with(Vec::len);
                                    let (_, end) = visible.get();
                                    let missing = total.saturating_sub(end.min(total));
                                    spacer_row(missing, state.columns.with(Vec::len))
                                }}
                            </tbody>
                        </table>
                    </div>
                </Show>

                <Show when=move || {
                    !state.columns.with(Vec::is_empty)
                        && state.rows.with(Vec::is_empty)
                        && !state.running.get()
                        && grid_tab_selected()
                        && state.error.with(Option::is_none)
                        && state.summary.with(|summary| {
                            summary.as_ref().is_some_and(|summary| !summary.cancelled)
                        })
                }>
                    <div class="query-state query-state--zero" role="status">
                        <span class="query-state__icon">{state_icon("empty")}</span>
                        <p class="query-state__title">{move || t("query.zero_rows")}</p>
                        <p class="query-state__body">{move || t("query.zero_rows_body")}</p>
                    </div>
                </Show>

                <Show when=move || state.running.get() && state.columns.with(Vec::is_empty)>
                    <div class="query-state query-state--loading" role="status">
                        <span class="query-state__icon"></span>
                        <p class="query-state__title">
                            {move || if state.cancelling.get() { t("query.cancelling") } else { t("query.running") }}
                        </p>
                        <p class="query-state__body">
                            {move || t("query.waiting_first_row")}
                        </p>
                    </div>
                </Show>

                <Show when=move || {
                    state.columns.with(Vec::is_empty)
                        && state.rows.with(Vec::is_empty)
                        && !state.running.get()
                        && state.summary.get().is_none()
                        && state.error.get().is_none()
                }>
                    <div class="query-state query-state--empty">
                        <span class="query-state__icon">{state_icon("empty")}</span>
                        <p class="query-state__title">{move || t("query.no_results_yet")}</p>
                        <p class="query-state__body">{move || t("query.empty")}</p>
                    </div>
                </Show>

                <Show when=move || {
                    state.columns.with(Vec::is_empty)
                        && state
                            .summary
                            .get()
                            .is_some_and(|summary| summary.rows == 0 && !summary.cancelled)
                        && state.statements.with(|statements| statement_failure(statements).is_none())
                }>
                    <div class="query-state" role="status">
                        <span class="query-state__icon">{state_icon("empty")}</span>
                        <p class="query-state__title">{move || t("query.no_rows")}</p>
                        <p class="query-state__body">
                            {move || {
                                state
                                    .summary
                                    .get()
                                    .and_then(|summary| summary.affected_rows)
                                    .map(|affected| tf(
                                        "query.affected_body",
                                        &[("count", &format_count(affected))],
                                    ))
                                    .unwrap_or_else(|| t("query.no_rows_body").to_owned())
                            }}
                        </p>
                    </div>
                </Show>

            </div>
        </aside>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un lote ilegible no puede dejar un resultado corto con aspecto de correcto.
    #[test]
    fn f_07_1_undecodable_stream_events_surface_an_error() {
        let root = Owner::new();
        root.set();
        let state = QueryState::new();
        let mut id = String::new();
        state.run.update(|run| id = run.begin(1));
        state.on_event(
            &id,
            "c1".to_owned(),
            StreamEvent::new(QUERY_ROWS, serde_json::json!({ "rows": "no" })),
        );
        let error = state.error.get_untracked().unwrap_or_default();
        assert!(error.contains(QUERY_ROWS), "{error}");

        state.error.set(None);
        state.on_event(
            &id,
            "c1".to_owned(),
            StreamEvent::new(ipc::STREAM_DECODE_FAILED, serde_json::json!("falta kind")),
        );
        let error = state.error.get_untracked().unwrap_or_default();
        assert!(error.contains("falta kind"), "{error}");
    }

    fn db(database: &str) -> DbRef {
        DbRef {
            connection: "c1".to_owned(),
            database: database.to_owned(),
        }
    }

    /// #55: volver a la misma base conserva SQL y resultados aunque el panel se desmonte.
    #[test]
    fn f_06_returning_to_the_same_database_keeps_sql_and_results() {
        let root = Owner::new();
        root.set();
        let sessions = QuerySessions::new();

        // El panel monta la sesión de «shop» dentro de su propio owner y luego se desmonta.
        let panel = root.child();
        let shop = panel.with(|| sessions.state_for(db("shop")));
        shop.sql.set("select 1".to_owned());
        shop.columns.set(vec![ColumnMetaDto {
            name: "n".to_owned(),
            data_type: "int".to_owned(),
            nullable: false,
        }]);
        shop.rows.set(vec![vec![CellValueDto::Int(1)]]);
        panel.cleanup();

        // Otra base tiene su propia sesión vacía.
        let billing = root.child().with(|| sessions.state_for(db("billing")));
        assert!(billing.sql.get_untracked().is_empty());

        let again = root.child().with(|| sessions.state_for(db("shop")));
        assert_eq!(again.sql.get_untracked(), "select 1");
        assert_eq!(again.rows.with_untracked(Vec::len), 1);
        assert_eq!(again.columns.with_untracked(Vec::len), 1);
    }

    #[test]
    fn f_06_4_external_sql_keeps_what_was_written_and_reveals_the_new_part() {
        let root = Owner::new();
        root.set();
        let state = QueryState::new();
        state.sql.set("SELECT 1".to_owned());
        state.append_external("SELECT 2");
        assert_eq!(state.sql.get_untracked(), "SELECT 1;\n\nSELECT 2");
        assert_eq!(state.reveal.get_untracked(), Some((11, 19)));
    }

    #[test]
    fn f_06_evicted_sessions_start_empty_again() {
        let root = Owner::new();
        root.set();
        let sessions = QuerySessions::new();

        let first = sessions.state_for(db("db-0"));
        first.columns.set(vec![ColumnMetaDto {
            name: "n".to_owned(),
            data_type: "int".to_owned(),
            nullable: false,
        }]);
        let written = sessions.state_for(db("db-escrita"));
        written.sql.set("select 0".to_owned());
        for index in 1..=MAX_QUERY_SESSIONS {
            sessions.state_for(db(&format!("db-{index}")));
        }

        // Con SQL escrito no se pierde; la vacía sí se suelta.
        let kept = sessions.state_for(db("db-escrita"));
        assert_eq!(kept.sql.get_untracked(), "select 0");
        let reopened = sessions.state_for(db("db-0"));
        assert!(reopened.columns.with_untracked(Vec::is_empty));
    }
}
