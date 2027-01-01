// SPDX-License-Identifier: GPL-3.0-or-later

//! Lógica pura del editor y del grid: detección conservadora de SQL destructivo y formato de
//! celdas. No conoce Tauri, la red ni el motor.

use arka_db_contract::query::{
    CellValueDto, QueryConfirmationDto, QueryPreviewDto, QueryStatementDto, QueryStatementStateDto,
    StatementKindDto,
};
use arka_db_contract::ErrorDto;

use crate::i18n::{t, tf};
use crate::ipc::error_text;

/// Alto fijo de una fila del grid, en píxeles. Debe coincidir con `.query-grid tbody td` en
/// `styles/query.css`: la virtualización calcula el rango visible con este valor.
pub const ROW_HEIGHT: f64 = 24.0;

/// Filas extra que se pintan por encima y por debajo del área visible, para que un scroll
/// rápido nunca muestre huecos antes de que llegue el siguiente frame.
pub const OVERSCAN_ROWS: usize = 10;

/// Alto del viewport del grid tras medir su contenedor (#54).
///
/// Cambiar la consulta de derecha a arriba o plegar la columna izquierda cambia el alto del grid
/// sin evento `resize` de ventana. Devuelve el alto nuevo si hay que recalcular el rango, o
/// `None` si la medida no es útil (grid oculto, alto 0, valor no finito) o no ha cambiado.
pub fn measured_viewport(current: f64, measured: f64) -> Option<f64> {
    if !measured.is_finite() || measured <= 0.0 {
        return None;
    }
    if current.is_finite() && (measured - current).abs() < 0.5 {
        return None;
    }
    Some(measured)
}

/// Ejecución activa del panel: correlaciona cada evento de streaming con su petición (#50).
///
/// Cada ejecución recibe un id único aunque arranquen en el mismo milisegundo; los eventos y el
/// cierre de una petición que ya no es la activa se descartan, así una ejecución vieja nunca
/// inyecta filas ni apaga el estado de la nueva.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActiveRun {
    current: Option<String>,
    sequence: u64,
}

impl ActiveRun {
    /// Arranca una ejecución nueva y devuelve su id; la anterior deja de ser la activa.
    pub fn begin(&mut self, now_ms: u64) -> String {
        self.sequence = self.sequence.wrapping_add(1);
        let id = format!("q-{now_ms}-{}", self.sequence);
        self.current = Some(id.clone());
        id
    }

    /// `true` si el evento pertenece a la ejecución activa.
    pub fn accepts(&self, request_id: &str) -> bool {
        self.current.as_deref() == Some(request_id)
    }

    /// Cierra la ejecución solo si es la activa; devuelve si la cerró.
    pub fn finish(&mut self, request_id: &str) -> bool {
        if self.accepts(request_id) {
            self.current = None;
            true
        } else {
            false
        }
    }

    /// Olvida la ejecución activa (limpiar resultados o pedir otra confirmación).
    pub fn clear(&mut self) {
        self.current = None;
    }

    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }
}

/// Rango de filas `[start, end)` que hay que montar para un scroll dado (F-07.1/F-07.4).
///
/// `scroll_top` y `viewport` llegan en píxeles, tal como los da el DOM; `row_height` debe ser el
/// mismo alto real de las filas. El resultado se recorta a `total`, de modo que una lista vacía
/// devuelve `(0, 0)` y un scroll más allá del final devuelve un rango vacío al final.
pub fn visible_range(
    total: usize,
    scroll_top: f64,
    viewport: f64,
    row_height: f64,
    overscan: usize,
) -> (usize, usize) {
    if total == 0 {
        return (0, 0);
    }
    if !row_height.is_finite() || row_height <= 0.0 {
        return (0, total);
    }

    let top = if scroll_top.is_finite() {
        scroll_top.max(0.0)
    } else {
        0.0
    };
    let viewport = if viewport.is_finite() {
        viewport.max(0.0)
    } else {
        0.0
    };

    let first = (top / row_height).floor() as usize;
    // Una ventana más pequeña que una fila (o sin medir todavía) sigue pintando al menos una.
    let visible_rows = ((viewport / row_height).ceil() as usize).max(1);

    let start = first.saturating_sub(overscan).min(total);
    let end = first
        .saturating_add(visible_rows)
        .saturating_add(overscan)
        .min(total);
    (start, end.max(start))
}

/// Acumulador de `RowBatch` entre frames (NFR-14/NFR-15).
///
/// El panel no vuelca cada lote a la signal del grid: los acumula aquí y un único
/// `requestAnimationFrame` aplica todos los pendientes con una sola actualización reactiva.
/// El orden de llegada se conserva y un cambio de consulta vacía el buffer con [`Self::clear`].
#[derive(Debug, Default)]
pub struct RowBuffer {
    rows: Vec<Vec<CellValueDto>>,
    schedule_pending: bool,
}

impl RowBuffer {
    /// Añade un lote y devuelve `true` si el llamador debe programar el frame de volcado.
    ///
    /// Un lote vacío no programa nada; los siguientes se siguen acumulando bajo el mismo frame.
    pub fn push(&mut self, batch: impl IntoIterator<Item = Vec<CellValueDto>>) -> bool {
        let before = self.rows.len();
        self.rows.extend(batch);
        if self.rows.len() == before || self.schedule_pending {
            return false;
        }
        self.schedule_pending = true;
        true
    }

    /// Vacía el buffer y devuelve las filas en orden; desarma el flag de volcado programado.
    pub fn drain(&mut self) -> Vec<Vec<CellValueDto>> {
        self.schedule_pending = false;
        std::mem::take(&mut self.rows)
    }

    /// Descarta lo pendiente sin pintarlo (consulta nueva, «Limpiar» o desmontaje).
    pub fn clear(&mut self) {
        self.rows.clear();
        self.schedule_pending = false;
    }

    pub fn scheduled(&self) -> bool {
        self.schedule_pending
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// Sentencias que pueden destruir datos. La detección es conservadora: ante la duda, `true`.
///
/// Se eliminan comentarios y literales de cadena antes de tokenizar para no confundir su
/// contenido con SQL ejecutable. En cambio, un identificador que se llame como una palabra clave
/// puede dar un falso positivo, lo que solo cuesta una confirmación extra.
pub fn is_destructive(sql: &str) -> bool {
    scrub(sql).split(';').any(statement_is_destructive)
}

fn statement_is_destructive(statement: &str) -> bool {
    let words: Vec<String> = statement
        .split(|character: char| !(character.is_alphanumeric() || character == '_'))
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();

    if words.is_empty() {
        return false;
    }

    let definitely_destructive = words.iter().any(|word| {
        matches!(
            word.as_str(),
            "drop" | "truncate" | "alter" | "flushall" | "flushdb"
        )
    });
    if definitely_destructive {
        return true;
    }

    // `DELETE`/`UPDATE` sin `WHERE` afectan a toda la tabla.
    let writes_whole_table = words
        .iter()
        .any(|word| word == "delete" || word == "update");
    writes_whole_table && !words.iter().any(|word| word == "where")
}

/// Quita comentarios y el contenido de literales para no confundirlos con sentencias.
fn scrub(sql: &str) -> String {
    let mut clean = String::with_capacity(sql.len());
    let mut characters = sql.chars().peekable();

    while let Some(character) = characters.next() {
        match character {
            '\'' | '"' | '`' => {
                clean.push(' ');
                while let Some(inner) = characters.next() {
                    if inner == character {
                        // Comilla escapada por duplicación (`''`, `""`, ``` `` ```).
                        if characters.peek() == Some(&character) {
                            characters.next();
                        } else {
                            break;
                        }
                    }
                }
            }
            '-' if characters.peek() == Some(&'-') => {
                characters.next();
                for inner in characters.by_ref() {
                    if inner == '\n' {
                        clean.push('\n');
                        break;
                    }
                }
            }
            '/' if characters.peek() == Some(&'*') => {
                characters.next();
                let mut previous = '\0';
                for inner in characters.by_ref() {
                    if previous == '*' && inner == '/' {
                        break;
                    }
                    previous = inner;
                }
            }
            _ => clean.push(character),
        }
    }

    clean
}

/// Texto visible de una celda. `Null` se muestra explícito para no confundirlo con vacío.
pub fn cell_text(value: &CellValueDto) -> String {
    match value {
        CellValueDto::Null => "NULL".to_owned(),
        CellValueDto::Bool(value) => value.to_string(),
        CellValueDto::Int(value) => value.to_string(),
        CellValueDto::Float(value) => value.to_string(),
        CellValueDto::Decimal(value)
        | CellValueDto::Text(value)
        | CellValueDto::Bytes(value)
        | CellValueDto::Json(value)
        | CellValueDto::Date(value)
        | CellValueDto::Time(value)
        | CellValueDto::Timestamp(value) => value.clone(),
    }
}

/// Clase CSS de la celda según su tipo, para alinear números y destacar `NULL`.
pub fn cell_class(value: &CellValueDto) -> &'static str {
    match value {
        CellValueDto::Null => "query-cell query-cell--null",
        CellValueDto::Bool(_) => "query-cell query-cell--bool",
        CellValueDto::Int(_) | CellValueDto::Float(_) | CellValueDto::Decimal(_) => {
            "query-cell query-cell--number"
        }
        CellValueDto::Bytes(_) => "query-cell query-cell--bytes",
        CellValueDto::Json(_) => "query-cell query-cell--json",
        CellValueDto::Date(_) | CellValueDto::Time(_) | CellValueDto::Timestamp(_) => {
            "query-cell query-cell--date"
        }
        CellValueDto::Text(_) => "query-cell",
    }
}

/// Índice de byte correspondiente a un desplazamiento en unidades UTF-16 del DOM.
///
/// Un cursor nunca cae dentro de un par sustituto; si ocurriera, se redondea al inicio del
/// carácter. Los índices fuera de rango se recortan al final del texto.
pub fn utf16_to_byte(text: &str, utf16_index: usize) -> usize {
    let mut units = 0;
    for (byte, character) in text.char_indices() {
        if units >= utf16_index {
            return byte;
        }
        let next = units + character.len_utf16();
        if next > utf16_index {
            return byte;
        }
        units = next;
    }
    text.len()
}

/// Fragmento de `text` entre dos offsets UTF-16, como los que da `selectionStart`.
///
/// El fin se recorta al inicio si llega antes, y ambos extremos se ajustan a fronteras de
/// carácter para que acentos y emojis nunca produzcan un `&str` inválido.
pub fn utf16_slice(text: &str, start: usize, end: usize) -> &str {
    if end <= start {
        return "";
    }
    let start = utf16_to_byte(text, start);
    let end = utf16_to_byte(text, end);
    if end <= start {
        return "";
    }
    &text[start..end]
}

/// Número de unidades UTF-16 de un texto.
pub fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Inverso de [`utf16_to_byte`]: unidades UTF-16 del DOM a un índice de byte UTF-8.
///
/// Los índices fuera de rango se recortan al final del texto y un byte que cae dentro de un
/// carácter multibyte se redondea hacia atrás, a la frontera válida anterior.
pub fn byte_to_utf16(text: &str, byte_index: usize) -> usize {
    let mut byte = byte_index.min(text.len());
    while byte > 0 && !text.is_char_boundary(byte) {
        byte -= 1;
    }
    text[..byte].encode_utf16().count()
}

/// Convierte un rango de bytes UTF-8 en un rango de unidades UTF-16 del DOM.
///
/// Si el fin queda antes que el inicio (rangos corruptos) se devuelve un rango vacío en el
/// inicio, para no producir nunca un rango invertido.
pub fn byte_range_to_utf16(text: &str, start: usize, end: usize) -> (usize, usize) {
    let start = byte_to_utf16(text, start);
    let end = byte_to_utf16(text, end).max(start);
    (start, end)
}

/// Rango UTF-16 de una sentencia sobre el texto completo del editor y su estado (F-07.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatementMark {
    pub start: usize,
    pub end: usize,
    pub state: QueryStatementStateDto,
}

/// Convierte los rangos en bytes del SQL ejecutado a marcas UTF-16 del texto del editor.
///
/// `offset` es el inicio de la ejecución en el texto completo: 0 si se ejecutó todo y
/// `selectionStart` si fue una selección. Los rangos vacíos se descartan.
pub fn statement_marks(
    executed_sql: &str,
    offset: usize,
    statements: &[QueryStatementDto],
) -> Vec<StatementMark> {
    statements
        .iter()
        .filter_map(|statement| {
            let (start, end) = byte_range_to_utf16(executed_sql, statement.start, statement.end);
            (end > start).then_some(StatementMark {
                start: offset + start,
                end: offset + end,
                state: statement.state,
            })
        })
        .collect()
}

/// Clase CSS de estado de una sentencia. El color nunca es la única señal.
pub fn statement_mark_class(state: QueryStatementStateDto) -> &'static str {
    match state {
        QueryStatementStateDto::Pending => "sql-stmt--pending",
        QueryStatementStateDto::Running => "sql-stmt--running",
        QueryStatementStateDto::Ok => "sql-stmt--ok",
        QueryStatementStateDto::Error => "sql-stmt--error",
        QueryStatementStateDto::Skipped => "sql-stmt--skipped",
        QueryStatementStateDto::Cancelled => "sql-stmt--cancelled",
    }
}

/// Icono textual de la sentencia para la barra de estado y el panel de confirmación.
pub fn statement_state_symbol(state: QueryStatementStateDto) -> &'static str {
    match state {
        QueryStatementStateDto::Pending => "○",
        QueryStatementStateDto::Running => "◐",
        QueryStatementStateDto::Ok => "✓",
        QueryStatementStateDto::Error => "✕",
        QueryStatementStateDto::Skipped => "—",
        QueryStatementStateDto::Cancelled => "⊘",
    }
}

/// Nombre del estado de la sentencia; se muestra junto al icono, nunca solo con color.
pub fn statement_state_label(state: QueryStatementStateDto) -> &'static str {
    match state {
        QueryStatementStateDto::Pending => t("query.statement_state.pending"),
        QueryStatementStateDto::Running => t("query.statement_state.running"),
        QueryStatementStateDto::Ok => t("query.statement_state.ok"),
        QueryStatementStateDto::Error => t("query.statement_state.error"),
        QueryStatementStateDto::Skipped => t("query.statement_state.skipped"),
        QueryStatementStateDto::Cancelled => t("query.statement_state.cancelled"),
    }
}

/// Nombre legible de la clase de sentencia para el panel de confirmación.
pub fn statement_kind_label(kind: StatementKindDto) -> &'static str {
    match kind {
        StatementKindDto::Select => t("query.statement_kind.select"),
        StatementKindDto::Insert => t("query.statement_kind.insert"),
        StatementKindDto::Update => t("query.statement_kind.update"),
        StatementKindDto::Delete => t("query.statement_kind.delete"),
        StatementKindDto::Ddl => t("query.statement_kind.ddl"),
        StatementKindDto::Other => t("query.statement_kind.other"),
    }
}

/// Actualiza o inserta una sentencia por índice, conservando el orden del script.
pub fn upsert_statement(statements: &mut Vec<QueryStatementDto>, incoming: QueryStatementDto) {
    if let Some(existing) = statements
        .iter_mut()
        .find(|statement| statement.index == incoming.index)
    {
        *existing = incoming;
        return;
    }

    let position = statements
        .iter()
        .position(|statement| statement.index > incoming.index)
        .unwrap_or(statements.len());
    statements.insert(position, incoming);
}

/// Consolida el estado final del resumen. Un resumen vacío no borra lo que llegó en vivo.
pub fn consolidate_statements(
    statements: &mut Vec<QueryStatementDto>,
    summary: &[QueryStatementDto],
) {
    if summary.is_empty() {
        return;
    }
    *statements = summary.to_vec();
    statements.sort_by_key(|statement| statement.index);
}

/// Cierra las sentencias tras una cancelación si el motor no envió su estado final.
pub fn settle_cancelled_statements(statements: &mut [QueryStatementDto]) {
    for statement in statements {
        match statement.state {
            QueryStatementStateDto::Running => {
                statement.state = QueryStatementStateDto::Cancelled;
            }
            QueryStatementStateDto::Pending => {
                statement.state = QueryStatementStateDto::Skipped;
            }
            _ => {}
        }
    }
}

/// Marca como error la sentencia que estaba en curso cuando falló el script.
pub fn fail_current_statement(statements: &mut [QueryStatementDto], error: ErrorDto) {
    if let Some(current) = statements
        .iter_mut()
        .find(|statement| statement.state == QueryStatementStateDto::Running)
    {
        current.state = QueryStatementStateDto::Error;
        current.error = Some(error);
    }
}

/// Texto de la barra para scripts con varias sentencias: cuál se ejecuta o cuál falló y dónde.
///
/// Devuelve `None` con una sola sentencia o sin sentencias: en ese caso la barra ya muestra el
/// resultado general y no hace falta numerar nada.
pub fn statement_status(statements: &[QueryStatementDto]) -> Option<String> {
    if statements.len() < 2 {
        return None;
    }
    let total = statements.len();

    if let Some(failed) = statements
        .iter()
        .find(|statement| statement.state == QueryStatementStateDto::Error)
    {
        let detail = failed
            .error
            .as_ref()
            .map(error_text)
            .unwrap_or_else(|| t("query.statement.failed_detail").to_owned());
        return Some(tf(
            "query.statement.failed",
            &[
                ("number", &failed.index.saturating_add(1).to_string()),
                ("total", &total.to_string()),
                ("detail", &detail),
                ("start", &failed.start.to_string()),
                ("end", &failed.end.to_string()),
            ],
        ));
    }

    if let Some(running) = statements
        .iter()
        .find(|statement| statement.state == QueryStatementStateDto::Running)
    {
        return Some(tf(
            "query.statement.running",
            &[
                ("number", &running.index.saturating_add(1).to_string()),
                ("total", &total.to_string()),
            ],
        ));
    }

    if let Some(cancelled) = statements
        .iter()
        .find(|statement| statement.state == QueryStatementStateDto::Cancelled)
    {
        return Some(tf(
            "query.statement.cancelled",
            &[
                ("number", &cancelled.index.saturating_add(1).to_string()),
                ("total", &total.to_string()),
            ],
        ));
    }

    Some(tf(
        "query.statement.total",
        &[("total", &total.to_string())],
    ))
}

/// Construye la confirmación firmada que viaja en `ExecuteQuery` (F-07.8).
///
/// El token lo emite el dominio y es obligatorio: sin él la UI no puede ejecutar un script
/// destructivo. En producción se exige además el nombre exacto de la conexión. Un `preview`
/// que no pida confirmación se rechaza, para que nunca se ejecute «por si acaso».
pub fn confirmation_for(
    preview: &QueryPreviewDto,
    connection_name: &str,
    typed: &str,
) -> Result<QueryConfirmationDto, &'static str> {
    if !preview.requires_confirmation {
        return Err(t("query.confirm.not_required"));
    }

    let token = preview
        .token
        .clone()
        .filter(|token| !token.is_empty())
        .ok_or(t("query.confirm.token_expired"))?;

    let typed = if preview.requires_typed_confirmation {
        unlock_confirmation(connection_name, typed)?;
        Some(typed.trim().to_owned())
    } else {
        None
    };

    Ok(QueryConfirmationDto { token, typed })
}

/// SQL que se ejecuta y ámbito que se anuncia en la barra de estado (clave i18n:
/// [`SCOPE_SELECTION`] o [`SCOPE_SCRIPT`]).
///
/// `all` gana siempre; sin él, una selección con contenido real sustituye a la consulta
/// completa. Una selección de solo espacios se ignora.
/// Ámbito «selección» (clave i18n).
pub const SCOPE_SELECTION: &str = "query.scope.selection";
/// Ámbito «script entero» (clave i18n).
pub const SCOPE_SCRIPT: &str = "query.scope.script";

pub fn execution_sql<'a>(sql: &'a str, selection: &'a str, all: bool) -> (&'a str, &'static str) {
    if !all && !selection.trim().is_empty() {
        (selection, SCOPE_SELECTION)
    } else {
        (sql, SCOPE_SCRIPT)
    }
}

/// Lo que `Esc` cierra en el panel de consulta antes de que nadie pueda abandonar la base.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryEscape {
    CancelConfirmation,
    CancelRun,
}

/// `taken`: otro control ya atendió la tecla o hay un diálogo modal encima.
pub fn query_escape(taken: bool, confirming: bool, running: bool) -> Option<QueryEscape> {
    if taken {
        None
    } else if confirming {
        Some(QueryEscape::CancelConfirmation)
    } else if running {
        Some(QueryEscape::CancelRun)
    } else {
        None
    }
}

/// Valida la confirmación del desbloqueo de escritura: debe ser el nombre exacto de la conexión.
///
/// Se ignoran los espacios de los extremos, pero no mayúsculas ni el interior del nombre.
pub fn unlock_confirmation(connection_name: &str, input: &str) -> Result<(), &'static str> {
    let input = input.trim();
    if input.is_empty() {
        return Err(t("query.confirm.type_name"));
    }
    if input != connection_name {
        return Err(t("query.confirm.name_mismatch"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use arka_db_contract::query::StatementPreviewDto;

    #[test]
    fn f_07_8_escape_cancels_the_confirmation_before_leaving_the_database() {
        assert_eq!(
            query_escape(false, true, false),
            Some(QueryEscape::CancelConfirmation)
        );
        assert_eq!(
            query_escape(false, false, true),
            Some(QueryEscape::CancelRun)
        );
        assert_eq!(query_escape(false, false, false), None);
        assert_eq!(query_escape(true, true, true), None);
    }

    #[test]
    fn f_06_4_detects_destructive_sql_conservatively() {
        assert!(is_destructive("DROP TABLE orders"));
        assert!(is_destructive("truncate orders;"));
        assert!(is_destructive("ALTER TABLE orders ADD COLUMN note text"));
        assert!(is_destructive("DELETE FROM orders"));
        assert!(is_destructive("update orders set total = 0"));
        assert!(is_destructive("FLUSHALL"));
        assert!(is_destructive("FLUSHDB"));
        assert!(is_destructive("SELECT 1; DELETE FROM orders"));

        assert!(!is_destructive("DELETE FROM orders WHERE id = 1"));
        assert!(!is_destructive("UPDATE orders SET total = 0 WHERE id = 1"));
        assert!(!is_destructive(
            "SELECT * FROM orders WHERE deleted = false"
        ));
        assert!(!is_destructive("-- DROP TABLE orders\nSELECT 1"));
        assert!(!is_destructive("/* ALTER TABLE orders */ SELECT 1"));
        assert!(!is_destructive("SELECT 'DELETE FROM orders' AS note"));
        assert!(!is_destructive("   "));
    }

    #[test]
    fn f_07_4_formats_cells_by_type() {
        assert_eq!(cell_text(&CellValueDto::Null), "NULL");
        assert_eq!(cell_text(&CellValueDto::Bool(true)), "true");
        assert_eq!(cell_text(&CellValueDto::Bool(false)), "false");
        assert_eq!(cell_text(&CellValueDto::Int(-42)), "-42");
        assert_eq!(cell_text(&CellValueDto::Float(1.5)), "1.5");
        assert_eq!(
            cell_text(&CellValueDto::Decimal("12.3400".to_owned())),
            "12.3400"
        );
        assert_eq!(cell_text(&CellValueDto::Text("hola".to_owned())), "hola");
        assert_eq!(
            cell_text(&CellValueDto::Bytes("deadbeef".to_owned())),
            "deadbeef"
        );
        assert_eq!(
            cell_text(&CellValueDto::Json("{\"a\":1}".to_owned())),
            "{\"a\":1}"
        );
        assert_eq!(
            cell_text(&CellValueDto::Date("2026-12-08".to_owned())),
            "2026-12-08"
        );
        assert_eq!(
            cell_text(&CellValueDto::Time("10:30:00".to_owned())),
            "10:30:00"
        );
        assert_eq!(
            cell_text(&CellValueDto::Timestamp("2026-12-08T10:30:00Z".to_owned())),
            "2026-12-08T10:30:00Z"
        );
    }

    #[test]
    fn f_07_4_marks_null_and_numbers_for_the_grid() {
        assert_eq!(
            cell_class(&CellValueDto::Null),
            "query-cell query-cell--null"
        );
        assert_eq!(
            cell_class(&CellValueDto::Int(1)),
            "query-cell query-cell--number"
        );
        assert_eq!(
            cell_class(&CellValueDto::Text("x".to_owned())),
            "query-cell"
        );
    }

    #[test]
    fn f_06_4_slices_utf16_offsets_with_accents_and_emoji() {
        let text = "select café 👋 from pedidos";
        let start = utf16_len("select ");
        let end = utf16_len("select café 👋");
        assert_eq!(utf16_slice(text, start, end), "café 👋");

        assert_eq!(utf16_slice("a👋b", 1, 3), "👋");
        assert_eq!(utf16_slice("a👋b", 0, 1), "a");
        assert_eq!(utf16_slice("a👋b", 3, 4), "b");
        assert_eq!(utf16_slice("a👋b", 3, 99), "b");
        assert_eq!(utf16_slice("a👋b", 2, 2), "");
        assert_eq!(utf16_slice("a👋b", 99, 100), "");
    }

    #[test]
    fn f_06_4_selection_wins_over_the_whole_query_unless_it_is_blank() {
        let sql = "select 1; select 2";
        let (text, scope) = execution_sql(sql, "select 2", false);
        assert_eq!(text, "select 2");
        assert_eq!(scope, SCOPE_SELECTION);

        let (text, scope) = execution_sql(sql, "  \n\t ", false);
        assert_eq!(text, sql);
        assert_eq!(scope, SCOPE_SCRIPT);

        let (text, scope) = execution_sql(sql, "select 2", true);
        assert_eq!(text, sql);
        assert_eq!(scope, SCOPE_SCRIPT);
    }

    #[test]
    fn f_01_3_unlock_requires_the_exact_connection_name() {
        assert!(unlock_confirmation("Tienda", "Tienda").is_ok());
        // Espacios accidentales en los extremos no cuentan.
        assert!(unlock_confirmation("Tienda", "  Tienda ").is_ok());
        // Mayúsculas y nombre parcial no valen.
        assert!(unlock_confirmation("Tienda", "tienda").is_err());
        assert!(unlock_confirmation("Tienda", "Tiend").is_err());
        assert!(unlock_confirmation("Tienda", "   ").is_err());
    }

    fn statement(
        index: u32,
        start: usize,
        end: usize,
        state: QueryStatementStateDto,
    ) -> QueryStatementDto {
        QueryStatementDto {
            truncated: false,
            index,
            start,
            end,
            state,
            duration_ms: None,
            rows: None,
            affected_rows: None,
            error: None,
        }
    }

    fn preview(
        requires_confirmation: bool,
        requires_typed_confirmation: bool,
        token: Option<&str>,
    ) -> QueryPreviewDto {
        QueryPreviewDto {
            statements: vec![StatementPreviewDto {
                index: 0,
                start: 0,
                end: 18,
                kind: StatementKindDto::Delete,
                write: true,
                destructive: requires_confirmation,
            }],
            destructive: requires_confirmation,
            requires_confirmation,
            requires_typed_confirmation,
            token: token.map(str::to_owned),
            expires_in_ms: if token.is_some() { 300_000 } else { 0 },
        }
    }

    #[test]
    fn f_07_8_byte_offsets_roundtrip_with_accents_and_emoji() {
        let text = "select café 👋 from pedidos";
        let emoji = text.find('👋').expect("emoji");
        let cafe = text.find('é').expect("acento");

        assert_eq!(byte_to_utf16(text, 0), 0);
        assert_eq!(byte_to_utf16(text, emoji), utf16_len("select café "));
        assert_eq!(byte_to_utf16(text, emoji + 4), utf16_len("select café 👋"));
        assert_eq!(
            byte_range_to_utf16(text, emoji, emoji + 4),
            (utf16_len("select café "), utf16_len("select café 👋")),
        );
        assert_eq!(byte_to_utf16(text, text.len() + 99), utf16_len(text));

        // Un byte dentro de un carácter multibyte se redondea a su frontera anterior.
        assert_eq!(byte_to_utf16(text, cafe + 1), utf16_len("select caf"));
        assert_eq!(byte_to_utf16(text, emoji + 2), utf16_len("select café "));

        // Ida y vuelta: cada frontera UTF-16 vuelve al mismo byte.
        for (byte, _) in text.char_indices() {
            let utf16 = byte_to_utf16(text, byte);
            assert_eq!(utf16_to_byte(text, utf16), byte);
        }
    }

    #[test]
    fn f_07_8_statement_marks_add_the_selection_offset() {
        let sql = "select 'café'; select '👋'";
        let second = sql.find("select '👋'").expect("segunda sentencia");
        let statements = vec![
            statement(0, 0, second, QueryStatementStateDto::Ok),
            statement(1, second, sql.len(), QueryStatementStateDto::Error),
        ];

        let marks = statement_marks(sql, 7, &statements);

        assert_eq!(marks.len(), 2);
        assert_eq!(marks[0].start, 7);
        assert_eq!(marks[0].end, 7 + byte_to_utf16(sql, second));
        assert_eq!(marks[1].start, 7 + byte_to_utf16(sql, second));
        assert_eq!(marks[1].end, 7 + utf16_len(sql));
        assert_eq!(marks[1].state, QueryStatementStateDto::Error);

        // Sin selección el offset es cero y los rangos vacíos no generan marcas.
        assert_eq!(
            statement_marks(
                sql,
                0,
                &[statement(0, 5, 5, QueryStatementStateDto::Pending)]
            )
            .len(),
            0,
        );
    }

    #[test]
    fn f_07_8_statement_states_update_by_index_and_summary_wins() {
        let mut statements = Vec::new();
        upsert_statement(
            &mut statements,
            statement(1, 10, 20, QueryStatementStateDto::Pending),
        );
        upsert_statement(
            &mut statements,
            statement(0, 0, 9, QueryStatementStateDto::Running),
        );
        assert_eq!(
            statements.iter().map(|s| s.index).collect::<Vec<_>>(),
            vec![0, 1],
            "se ordenan por índice aunque lleguen desordenadas",
        );

        upsert_statement(
            &mut statements,
            statement(0, 0, 9, QueryStatementStateDto::Ok),
        );
        assert_eq!(statements.len(), 2, "actualizar no duplica");
        assert_eq!(statements[0].state, QueryStatementStateDto::Ok);

        upsert_statement(
            &mut statements,
            statement(1, 10, 20, QueryStatementStateDto::Running),
        );
        fail_current_statement(
            &mut statements,
            ErrorDto::new("db.syntax", "syntax error at or near FROM"),
        );
        assert_eq!(statements[1].state, QueryStatementStateDto::Error);
        assert_eq!(
            statements[1]
                .error
                .as_ref()
                .map(|error| error.message.as_str()),
            Some("syntax error at or near FROM"),
        );

        let summary = vec![
            statement(0, 0, 9, QueryStatementStateDto::Ok),
            statement(1, 10, 20, QueryStatementStateDto::Error),
            statement(2, 21, 30, QueryStatementStateDto::Skipped),
        ];
        consolidate_statements(&mut statements, &summary);
        assert_eq!(statements.len(), 3);
        assert_eq!(statements[2].state, QueryStatementStateDto::Skipped);

        // Un resumen sin sentencias no borra lo que llegó en vivo.
        consolidate_statements(&mut statements, &[]);
        assert_eq!(statements.len(), 3);

        // Si la cancelación no trae estados finales, la UI cierra las sentencias por su cuenta.
        let mut cancelled = vec![
            statement(0, 0, 9, QueryStatementStateDto::Ok),
            statement(1, 10, 20, QueryStatementStateDto::Running),
            statement(2, 21, 30, QueryStatementStateDto::Pending),
        ];
        settle_cancelled_statements(&mut cancelled);
        assert_eq!(cancelled[0].state, QueryStatementStateDto::Ok);
        assert_eq!(cancelled[1].state, QueryStatementStateDto::Cancelled);
        assert_eq!(cancelled[2].state, QueryStatementStateDto::Skipped);
    }

    #[test]
    fn f_07_8_status_bar_names_the_failing_statement_and_its_range() {
        let running = [
            statement(0, 0, 9, QueryStatementStateDto::Ok),
            statement(1, 10, 20, QueryStatementStateDto::Running),
            statement(2, 21, 30, QueryStatementStateDto::Pending),
        ];
        assert_eq!(
            statement_status(&running).as_deref(),
            Some("Sentencia 2 de 3")
        );

        let failed = [
            statement(0, 0, 9, QueryStatementStateDto::Ok),
            QueryStatementDto {
                truncated: false,
                error: Some(ErrorDto::new("db.syntax", "syntax error at or near FROM")),
                ..statement(1, 10, 20, QueryStatementStateDto::Error)
            },
            statement(2, 21, 30, QueryStatementStateDto::Skipped),
        ];
        assert_eq!(
            statement_status(&failed).as_deref(),
            Some("Sentencia 2 de 3: syntax error at or near FROM · bytes 10–20"),
        );

        let cancelled = [
            statement(0, 0, 9, QueryStatementStateDto::Ok),
            statement(1, 10, 20, QueryStatementStateDto::Cancelled),
        ];
        assert_eq!(
            statement_status(&cancelled).as_deref(),
            Some("Sentencia 2 de 2 cancelada"),
        );

        assert_eq!(statement_status(&[]), None);
        assert_eq!(
            statement_status(&[statement(0, 0, 9, QueryStatementStateDto::Ok)]),
            None,
        );
    }

    #[test]
    fn f_07_8_confirmation_requires_token_and_typed_name() {
        // Sin token no hay forma de ejecutar: el dominio no lo emitió.
        let no_token = preview(true, true, None);
        assert!(confirmation_for(&no_token, "Tienda", "Tienda").is_err());

        let typed_required = preview(true, true, Some("v1.1.abc"));
        assert!(confirmation_for(&typed_required, "Tienda", "").is_err());
        assert!(confirmation_for(&typed_required, "Tienda", "tienda").is_err());
        let wrong_token = QueryPreviewDto {
            token: None,
            ..typed_required.clone()
        };
        assert!(confirmation_for(&wrong_token, "Tienda", "Tienda").is_err());

        let confirmation =
            confirmation_for(&typed_required, "Tienda", "  Tienda ").expect("confirmación firmada");
        assert_eq!(confirmation.token, "v1.1.abc");
        assert_eq!(confirmation.typed.as_deref(), Some("Tienda"));

        // En un entorno que no exige nombre tipado el token sigue siendo obligatorio.
        let token_only = preview(true, false, Some("v1.1.abc"));
        let confirmation = confirmation_for(&token_only, "Tienda", "").expect("token");
        assert_eq!(confirmation.token, "v1.1.abc");
        assert_eq!(confirmation.typed, None);

        // Un preview no destructivo nunca produce confirmación ni permite ejecutar por esta vía.
        let nothing_to_confirm = preview(false, false, None);
        assert!(confirmation_for(&nothing_to_confirm, "Tienda", "").is_err());
    }

    #[test]
    fn f_07_1_visible_range_covers_the_viewport_with_overscan() {
        // Primera pantalla: 10 filas visibles + 10 de overscan por debajo.
        assert_eq!(visible_range(10_000, 0.0, 280.0, 28.0, 10), (0, 20));

        // En medio, el overscan se reparte arriba y abajo.
        assert_eq!(
            visible_range(10_000, 28.0 * 100.0, 280.0, 28.0, 10),
            (90, 120)
        );

        // Cerca del final, el rango se recorta al total.
        assert_eq!(visible_range(100, 28.0 * 90.0, 280.0, 28.0, 10), (80, 100));

        // Sin overscan, solo las filas estrictamente visibles.
        assert_eq!(visible_range(1_000, 28.0 * 3.0, 56.0, 28.0, 0), (3, 5));
    }

    #[test]
    fn f_07_1_visible_range_handles_empty_lists_and_large_scrolls() {
        assert_eq!(visible_range(0, 0.0, 400.0, 28.0, 10), (0, 0));
        // Un scroll más allá del final no desborda ni pinta filas.
        assert_eq!(
            visible_range(100, 28.0 * 10_000.0, 400.0, 28.0, 10),
            (100, 100)
        );
        // Valores no finitos o un alto inválido degradan a la lista completa, nunca a un panic.
        assert_eq!(visible_range(5, f64::NAN, 400.0, 28.0, 10), (0, 5));
        assert_eq!(visible_range(5, 0.0, -10.0, 28.0, 10), (0, 5));
        assert_eq!(visible_range(5, 0.0, 400.0, 0.0, 10), (0, 5));
    }

    fn row(value: i64) -> Vec<CellValueDto> {
        vec![CellValueDto::Int(value)]
    }

    #[test]
    fn f_07_1_row_buffer_coalesces_batches_in_order_and_resets_between_queries() {
        let mut buffer = RowBuffer::default();
        assert!(buffer.is_empty());
        assert!(!buffer.scheduled());

        // El primer lote pide un frame; los siguientes se suman al mismo (un solo re-render).
        assert!(buffer.push(vec![row(0), row(1)]));
        assert!(!buffer.push(vec![row(2)]));
        assert!(!buffer.push(vec![row(3)]));
        assert_eq!(buffer.len(), 4);
        assert!(buffer.scheduled());

        // Un lote vacío nunca programa un frame por sí solo.
        let mut empty = RowBuffer::default();
        assert!(!empty.push(Vec::new()));
        assert!(!empty.scheduled());

        let drained = buffer.drain();
        assert_eq!(
            drained,
            vec![row(0), row(1), row(2), row(3)],
            "conserva el orden de llegada",
        );
        assert!(buffer.is_empty());
        assert!(!buffer.scheduled(), "el frame queda desarmado al volcar");

        // Cambio de consulta: lo pendiente se descarta y el siguiente lote vuelve a programar.
        assert!(buffer.push(vec![row(4)]));
        buffer.clear();
        assert!(buffer.is_empty());
        assert!(!buffer.scheduled());
        assert!(buffer.push(vec![row(5)]));
        assert_eq!(buffer.drain(), vec![row(5)]);
    }

    /// #50: dos ejecuciones solapadas no mezclan filas ni estados.
    #[test]
    fn f_07_2_overlapping_runs_never_mix_rows_or_states() {
        let mut run = ActiveRun::default();
        let first = run.begin(1_000);
        // La segunda arranca en el mismo milisegundo mientras llegan eventos de la primera.
        let second = run.begin(1_000);
        assert_ne!(first, second);

        let mut rows = Vec::new();
        for (request, row) in [(&first, 1), (&second, 2), (&first, 3), (&second, 4)] {
            if run.accepts(request) {
                rows.push(row);
            }
        }
        assert_eq!(rows, [2, 4], "solo entran las filas de la ejecución activa");

        // El resumen tardío de la primera no apaga la segunda.
        assert!(!run.finish(&first));
        assert_eq!(run.current(), Some(second.as_str()));

        assert!(run.finish(&second));
        assert_eq!(run.current(), None);
        assert!(!run.accepts(&second), "tras cerrar, nada más entra");
    }

    #[test]
    fn f_07_2_clearing_the_active_run_drops_late_events() {
        let mut run = ActiveRun::default();
        let id = run.begin(5);
        run.clear();
        assert!(!run.accepts(&id));
        assert!(!run.finish(&id));
    }

    /// #54: cambiar placement o la columna recalcula el rango sin huecos ni filas de más.
    #[test]
    fn f_07_1_layout_change_recomputes_the_visible_range() {
        let total = 10_000;
        let scroll = ROW_HEIGHT * 100.0;

        // Panel a la derecha, alto: 20 filas visibles.
        let mut viewport = ROW_HEIGHT * 20.0;
        assert_eq!(
            visible_range(total, scroll, viewport, ROW_HEIGHT, 0),
            (100, 120)
        );

        // Arriba, más bajo: el rango encoge sin esperar a un `resize` de ventana.
        viewport = measured_viewport(viewport, ROW_HEIGHT * 10.0).expect("el alto cambió");
        assert_eq!(
            visible_range(total, scroll, viewport, ROW_HEIGHT, 0),
            (100, 110)
        );

        // Plegar la columna lo hace crecer: ninguna fila visible queda sin montar.
        viewport = measured_viewport(viewport, ROW_HEIGHT * 30.0).expect("el alto cambió");
        assert_eq!(
            visible_range(total, scroll, viewport, ROW_HEIGHT, 0),
            (100, 130)
        );
    }

    #[test]
    fn f_07_1_useless_measurements_keep_the_viewport() {
        assert_eq!(measured_viewport(400.0, 400.0), None);
        assert_eq!(measured_viewport(400.0, 400.2), None);
        assert_eq!(measured_viewport(400.0, 0.0), None, "grid oculto");
        assert_eq!(measured_viewport(400.0, f64::NAN), None);
        assert_eq!(measured_viewport(f64::NAN, 300.0), Some(300.0));
    }
}
