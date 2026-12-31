// SPDX-License-Identifier: GPL-3.0-or-later

//! Presentación del grid de resultados (F-07.4): orden local por columna y selección de celda.
//!
//! El orden es solo de vista: no reescribe el SQL ni toca las filas recibidas. Se calcula
//! como una permutación de índices para que el grid virtualizado siga montando solo el
//! viewport y la exportación conserve el orden del motor.

use crate::features::data_type::{base_type, is_array};
use std::cmp::Ordering;

use arka_db_contract::query::{
    CellValueDto, QueryStatementDto, QueryStatementStateDto, QuerySummaryDto,
};

use crate::i18n::{t, tf};
use crate::ipc::error_text;

/// Sentido del orden de una columna.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDir {
    Asc,
    Desc,
}

/// Orden activo del grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridSort {
    pub column: usize,
    pub dir: SortDir,
}

/// Ciclo del clic en una cabecera: sin orden → ascendente → descendente → sin orden.
pub fn next_sort(current: Option<GridSort>, column: usize) -> Option<GridSort> {
    match current {
        Some(GridSort {
            column: active,
            dir: SortDir::Asc,
        }) if active == column => Some(GridSort {
            column,
            dir: SortDir::Desc,
        }),
        Some(GridSort {
            column: active,
            dir: SortDir::Desc,
        }) if active == column => None,
        _ => Some(GridSort {
            column,
            dir: SortDir::Asc,
        }),
    }
}

/// Valor de `aria-sort` de una cabecera.
pub fn aria_sort(sort: Option<GridSort>, column: usize) -> &'static str {
    match sort {
        Some(GridSort {
            column: active,
            dir,
        }) if active == column => match dir {
            SortDir::Asc => "ascending",
            SortDir::Desc => "descending",
        },
        _ => "none",
    }
}

fn number(value: &CellValueDto) -> Option<f64> {
    match value {
        CellValueDto::Int(value) => Some(*value as f64),
        CellValueDto::Float(value) => Some(*value),
        CellValueDto::Decimal(value) => value.trim().parse().ok(),
        _ => None,
    }
}

fn text(value: &CellValueDto) -> Option<&str> {
    match value {
        CellValueDto::Decimal(value)
        | CellValueDto::Text(value)
        | CellValueDto::Bytes(value)
        | CellValueDto::Json(value)
        | CellValueDto::Date(value)
        | CellValueDto::Time(value)
        | CellValueDto::Timestamp(value) => Some(value),
        _ => None,
    }
}

/// Compara dos celdas de la misma columna. `NULL` va siempre al final, en ambos sentidos.
fn compare(left: &CellValueDto, right: &CellValueDto, dir: SortDir) -> Ordering {
    let ordered = |ordering: Ordering| match dir {
        SortDir::Asc => ordering,
        SortDir::Desc => ordering.reverse(),
    };
    match (left, right) {
        (CellValueDto::Null, CellValueDto::Null) => Ordering::Equal,
        (CellValueDto::Null, _) => Ordering::Greater,
        (_, CellValueDto::Null) => Ordering::Less,
        (CellValueDto::Bool(left), CellValueDto::Bool(right)) => ordered(left.cmp(right)),
        _ => match (number(left), number(right)) {
            (Some(left), Some(right)) => ordered(left.total_cmp(&right)),
            _ => ordered(text(left).unwrap_or("").cmp(text(right).unwrap_or(""))),
        },
    }
}

/// Permutación de filas para el orden pedido; `None` conserva el orden del motor.
///
/// El orden es estable: filas iguales mantienen su posición relativa de llegada.
pub fn sort_order(rows: &[Vec<CellValueDto>], sort: Option<GridSort>) -> Option<Vec<usize>> {
    let sort = sort?;
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by(|left, right| {
        let left = rows[*left].get(sort.column).unwrap_or(&CellValueDto::Null);
        let right = rows[*right].get(sort.column).unwrap_or(&CellValueDto::Null);
        compare(left, right, sort.dir)
    });
    Some(order)
}

/// Mueve la celda activa con las flechas sin salirse del grid.
pub fn move_cell(
    current: Option<(usize, usize)>,
    key: &str,
    rows: usize,
    columns: usize,
) -> Option<(usize, usize)> {
    if rows == 0 || columns == 0 {
        return None;
    }
    let Some((row, column)) = current else {
        return Some((0, 0));
    };
    let (row, column) = (row.min(rows - 1), column.min(columns - 1));
    Some(match key {
        "ArrowUp" => (row.saturating_sub(1), column),
        "ArrowDown" => ((row + 1).min(rows - 1), column),
        "ArrowLeft" => (row, column.saturating_sub(1)),
        "ArrowRight" => (row, (column + 1).min(columns - 1)),
        "Home" => (row, 0),
        "End" => (row, columns - 1),
        _ => return Some((row, column)),
    })
}

/// ¿El tipo de columna es numérico? Alinea la cabecera a la derecha, como sus cifras.
pub fn is_numeric_type(data_type: &str) -> bool {
    if is_array(data_type) {
        return false;
    }
    let data_type = base_type(data_type);
    [
        "int", "serial", "numeric", "decimal", "float", "double", "real", "money", "number",
    ]
    .iter()
    .any(|needle| data_type.contains(needle))
        && !data_type.contains("interval")
        && !data_type.contains("point")
}

/// Veredicto visible de la ejecución (F-07.8): nunca «completa» si alguna sentencia falló.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunOutcome {
    Idle,
    Running,
    Ok,
    Failed,
    Cancelled,
}

impl RunOutcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => t("grid.outcome.idle"),
            Self::Running => t("grid.outcome.running"),
            Self::Ok => t("grid.outcome.ok"),
            Self::Failed => t("grid.outcome.failed"),
            Self::Cancelled => t("grid.outcome.cancelled"),
        }
    }

    /// Sufijo de clase CSS; el tono siempre va acompañado de icono y texto.
    pub fn tone(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::Ok => "ok",
            Self::Failed => "error",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Idle => "·",
            Self::Running => "◌",
            Self::Ok => "✓",
            Self::Failed => "✕",
            Self::Cancelled => "■",
        }
    }
}

/// Resume la ejecución: error del panel o de cualquier sentencia gana a «Correcta».
pub fn run_outcome(
    running: bool,
    finished: bool,
    cancelled: bool,
    panel_error: bool,
    statements: &[QueryStatementDto],
) -> RunOutcome {
    if running {
        RunOutcome::Running
    } else if panel_error || statement_failure(statements).is_some() {
        RunOutcome::Failed
    } else if cancelled {
        RunOutcome::Cancelled
    } else if finished {
        RunOutcome::Ok
    } else {
        RunOutcome::Idle
    }
}

/// Ancho mínimo y máximo de una columna del grid, en píxeles.
pub const COLUMN_MIN: f64 = 56.0;
pub const COLUMN_MAX: f64 = 640.0;
/// Ancho automático máximo: más allá, la celda se recorta con elipsis y se puede arrastrar.
const COLUMN_AUTO_MAX: f64 = 360.0;
/// Ancho medio de un carácter mono a 12 px y de la cabecera en versalitas espaciadas.
const MONO_CHAR: f64 = 7.8;
const HEAD_CHAR: f64 = 8.2;
/// Relleno horizontal de la celda (10 + 10) y hueco de la flecha de orden en la cabecera.
const CELL_PADDING: f64 = 28.0;
const HEAD_EXTRA: f64 = 36.0;

/// Ancho que se ajusta al contenido (F-07.4): nombre de la columna o la celda más larga de
/// la muestra, lo que sea mayor, sin repartir todo el ancho disponible entre columnas.
pub fn fit_column_width<'a>(name: &str, samples: impl IntoIterator<Item = &'a str>) -> f64 {
    let head = name.chars().count() as f64 * HEAD_CHAR + HEAD_EXTRA;
    let body = samples
        .into_iter()
        .map(|text| text.chars().count())
        .max()
        .map_or(0.0, |chars| chars as f64 * MONO_CHAR + CELL_PADDING);
    head.max(body).clamp(COLUMN_MIN, COLUMN_AUTO_MAX).round()
}

/// Ancho de la tabla del grid: la suma de columnas, pero nunca menos que su contenedor.
pub fn grid_table_width(widths: &[f64]) -> String {
    format!("max(100%, {}px)", widths.iter().sum::<f64>().max(0.0))
}

/// Estilo de cada `<col>`: las columnas se ajustan a su contenido y la última, sin ancho fijo
/// (`table-layout: fixed`), absorbe el sobrante cuando el grid es más ancho que la suma.
pub fn grid_column_widths(widths: &[f64]) -> Vec<String> {
    let last = widths.len().saturating_sub(1);
    widths
        .iter()
        .enumerate()
        .map(|(index, width)| {
            if index == last {
                format!("min-width: {width}px")
            } else {
                format!("width: {width}px")
            }
        })
        .collect()
}

/// Ancho tras arrastrar el borde de la cabecera.
pub fn drag_column_width(start: f64, delta: f64) -> f64 {
    let width = start + delta;
    if width.is_finite() {
        width.clamp(COLUMN_MIN, COLUMN_MAX).round()
    } else {
        start.clamp(COLUMN_MIN, COLUMN_MAX)
    }
}

/// Pestaña de resultados de una sentencia del script, con sus cifras.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultTab {
    pub index: u32,
    pub state: QueryStatementStateDto,
    pub rows: Option<u64>,
    pub affected: Option<u64>,
    pub duration_ms: Option<u64>,
    pub truncated: bool,
}

impl ResultTab {
    /// Número humano de la sentencia (1, 2, 3…).
    pub fn number(&self) -> u32 {
        self.index.saturating_add(1)
    }
}

/// Pestañas por sentencia: solo tienen sentido con más de una sentencia en el script.
pub fn result_tabs(statements: &[QueryStatementDto]) -> Vec<ResultTab> {
    if statements.len() < 2 {
        return Vec::new();
    }
    let mut tabs: Vec<ResultTab> = statements
        .iter()
        .map(|statement| ResultTab {
            index: statement.index,
            state: statement.state,
            rows: statement.rows,
            affected: statement.affected_rows,
            duration_ms: statement.duration_ms,
            truncated: statement.truncated,
        })
        .collect();
    tabs.sort_by_key(|tab| tab.index);
    tabs
}

/// Sentencia cuyo conjunto de filas muestra el grid: la última que devolvió filas (cada
/// conjunto nuevo sustituye al anterior en el streaming). Sin ninguna, la última del script.
pub fn grid_statement(tabs: &[ResultTab]) -> Option<u32> {
    tabs.iter()
        .rev()
        .find(|tab| tab.rows.is_some())
        .or_else(|| tabs.last())
        .map(|tab| tab.index)
}

/// Filas del conjunto que muestra el grid si se cortó en el límite (F-07.1); `None` si está completo.
pub fn truncated_rows(
    summary: Option<&QuerySummaryDto>,
    statements: &[QueryStatementDto],
) -> Option<u64> {
    let shown = statements
        .iter()
        .filter(|statement| statement.rows.is_some())
        .max_by_key(|statement| statement.index);
    match shown {
        Some(statement) => statement.truncated.then_some(statement.rows).flatten(),
        None => summary
            .filter(|summary| summary.truncated)
            .map(|summary| summary.rows),
    }
}

/// Fila en TSV para el portapapeles: `NULL` va vacío y los saltos internos no rompen la fila.
pub fn row_tsv(row: &[CellValueDto]) -> String {
    row.iter()
        .map(|cell| copy_text(cell).replace(['\t', '\n', '\r'], " "))
        .collect::<Vec<_>>()
        .join("\t")
}

/// Celda para el portapapeles, tal cual.
pub fn copy_text(cell: &CellValueDto) -> String {
    match cell {
        CellValueDto::Null => String::new(),
        cell => super::model::cell_text(cell),
    }
}

/// Primera sentencia fallida del script, con su número humano y el mensaje del motor.
///
/// Con «continuar en error» el motor cierra la consulta con un resumen aunque una sentencia
/// haya fallado: el panel debe nombrar ese fallo en vez de decir «sin filas».
pub fn statement_failure(statements: &[QueryStatementDto]) -> Option<String> {
    let failed = statements
        .iter()
        .find(|statement| statement.state == QueryStatementStateDto::Error)?;
    let message = failed
        .error
        .as_ref()
        .map(error_text)
        .unwrap_or_else(|| t("grid.no_detail").to_owned());
    Some(tf(
        "grid.statement_error",
        &[
            ("number", &failed.index.saturating_add(1).to_string()),
            ("message", &message),
        ],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use arka_db_contract::ErrorDto;

    fn statement(
        index: u32,
        state: QueryStatementStateDto,
        error: Option<&str>,
    ) -> QueryStatementDto {
        QueryStatementDto {
            truncated: false,
            index,
            start: 0,
            end: 1,
            state,
            duration_ms: None,
            rows: None,
            affected_rows: None,
            error: error.map(|message| ErrorDto::new("query.failed", message)),
        }
    }

    #[test]
    fn f_07_4_numeric_headers_follow_their_column_type() {
        for numeric in [
            "int4",
            "BIGINT",
            "numeric(10,2)",
            "double precision",
            "bigserial",
            "money",
        ] {
            assert!(is_numeric_type(numeric), "{numeric}");
        }
        for other in [
            "text",
            "varchar(20)",
            "timestamptz",
            "interval",
            "point",
            "uuid",
            "jsonb",
        ] {
            assert!(!is_numeric_type(other), "{other}");
        }
    }

    #[test]
    fn f_07_8_outcome_never_reports_success_with_a_failed_statement() {
        let ok = statement(0, QueryStatementStateDto::Ok, None);
        let failed = statement(1, QueryStatementStateDto::Error, Some("boom"));
        assert_eq!(
            run_outcome(false, true, false, false, &[ok.clone(), failed.clone()]),
            RunOutcome::Failed
        );
        assert_eq!(
            run_outcome(false, true, false, false, std::slice::from_ref(&ok)),
            RunOutcome::Ok
        );
        assert_eq!(
            run_outcome(false, false, false, true, &[]),
            RunOutcome::Failed
        );
        assert_eq!(
            run_outcome(false, true, true, false, std::slice::from_ref(&ok)),
            RunOutcome::Cancelled
        );
        assert_eq!(
            run_outcome(true, false, false, false, &[failed]),
            RunOutcome::Running
        );
        assert_eq!(
            run_outcome(false, false, false, false, &[]),
            RunOutcome::Idle
        );
        assert_eq!(RunOutcome::Failed.label(), "Con errores");
        assert_ne!(RunOutcome::Failed.symbol(), RunOutcome::Ok.symbol());
    }

    #[test]
    fn f_07_4_columns_fit_their_content_not_the_whole_width() {
        // `id` con números cortos: columna estrecha, no un tercio del panel.
        let id = fit_column_width("id", ["1", "200"]);
        assert!(id <= 80.0, "id mide {id}");
        assert!(id >= COLUMN_MIN);
        // Valores largos ensanchan hasta un máximo automático.
        let long = "x".repeat(400);
        assert_eq!(fit_column_width("notes", [long.as_str()]), 360.0);
        // La cabecera manda si es más larga que los valores.
        assert!(fit_column_width("customer_id", ["7"]) > fit_column_width("id", ["7"]));
        // Sin filas, el nombre basta.
        assert!(fit_column_width("status", std::iter::empty()) >= COLUMN_MIN);
    }

    #[test]
    fn f_07_4_grid_fills_the_width_and_the_last_column_absorbs_the_rest() {
        let widths = [60.0, 120.0, 96.0];
        // La tabla nunca es más estrecha que su contenedor ni que la suma de columnas.
        assert_eq!(grid_table_width(&widths), "max(100%, 276px)");
        // Las columnas fijas conservan su ancho; la última queda en `auto` y se queda con
        // el sobrante, así las cabeceras siguen alineadas con su contenido.
        assert_eq!(
            grid_column_widths(&widths),
            vec![
                "width: 60px".to_owned(),
                "width: 120px".to_owned(),
                "min-width: 96px".to_owned()
            ]
        );
        assert!(grid_column_widths(&[]).is_empty());
        assert_eq!(grid_table_width(&[]), "max(100%, 0px)");
    }

    #[test]
    fn f_07_4_dragged_widths_stay_within_limits() {
        assert_eq!(drag_column_width(120.0, 30.0), 150.0);
        assert_eq!(drag_column_width(120.0, -500.0), COLUMN_MIN);
        assert_eq!(drag_column_width(120.0, 5_000.0), COLUMN_MAX);
        assert_eq!(drag_column_width(120.0, f64::NAN), 120.0);
    }

    #[test]
    fn f_07_8_result_tabs_appear_only_for_scripts_and_follow_the_order() {
        let single = vec![statement(0, QueryStatementStateDto::Ok, None)];
        assert!(
            result_tabs(&single).is_empty(),
            "una sola sentencia no necesita pestañas"
        );

        let mut update = statement(1, QueryStatementStateDto::Ok, None);
        update.affected_rows = Some(3);
        update.duration_ms = Some(12);
        let mut select = statement(0, QueryStatementStateDto::Ok, None);
        select.rows = Some(40);
        let failed = statement(2, QueryStatementStateDto::Error, Some("x"));
        let tabs = result_tabs(&[update, select, failed]);

        assert_eq!(
            tabs.iter().map(|tab| tab.index).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert_eq!(tabs[0].rows, Some(40));
        assert_eq!(tabs[1].affected, Some(3));
        assert_eq!(tabs[1].duration_ms, Some(12));
        assert_eq!(tabs[2].number(), 3);
        // El grid enseña la última sentencia con filas, no la última del script.
        assert_eq!(grid_statement(&tabs), Some(0));
    }

    #[test]
    fn f_07_8_grid_statement_falls_back_to_the_last_one() {
        assert_eq!(grid_statement(&[]), None);
        let tabs = result_tabs(&[
            statement(0, QueryStatementStateDto::Ok, None),
            statement(1, QueryStatementStateDto::Ok, None),
        ]);
        assert_eq!(grid_statement(&tabs), Some(1));
    }

    #[test]
    fn f_07_4_rows_are_copied_as_tsv() {
        assert_eq!(
            row_tsv(&[
                CellValueDto::Int(1),
                CellValueDto::Null,
                CellValueDto::Text("a\tb\nc".to_owned()),
            ]),
            "1\t\ta b c"
        );
        assert_eq!(copy_text(&CellValueDto::Text("a\tb".to_owned())), "a\tb");
    }

    #[test]
    fn f_07_1_truncation_is_reported_for_the_statement_in_the_grid() {
        let mut first = statement(0, QueryStatementStateDto::Ok, None);
        first.rows = Some(500);
        first.truncated = true;
        assert_eq!(
            truncated_rows(None, std::slice::from_ref(&first)),
            Some(500)
        );

        // El grid enseña la segunda, que está completa: el aviso no le corresponde.
        let mut second = statement(1, QueryStatementStateDto::Ok, None);
        second.rows = Some(3);
        assert_eq!(truncated_rows(None, &[first.clone(), second]), None);
        assert!(result_tabs(&[first.clone(), first])[0].truncated);
        assert_eq!(truncated_rows(None, &[]), None);
    }

    #[test]
    fn f_07_3_statement_failure_includes_the_engine_cause() {
        let mut failed = statement(0, QueryStatementStateDto::Error, Some("Falló"));
        if let Some(error) = failed.error.as_mut() {
            error
                .details
                .insert("cause".to_owned(), "no such column: b".to_owned());
        }
        assert_eq!(
            statement_failure(&[failed]).as_deref(),
            Some("Sentencia 1: Falló: no such column: b")
        );
    }

    #[test]
    fn f_07_8_statement_failure_names_the_first_failed_statement() {
        assert_eq!(statement_failure(&[]), None);
        let statements = vec![
            statement(0, QueryStatementStateDto::Ok, None),
            statement(1, QueryStatementStateDto::Error, Some("no existe la tabla")),
            statement(2, QueryStatementStateDto::Error, Some("otro")),
        ];
        assert_eq!(
            statement_failure(&statements).as_deref(),
            Some("Sentencia 2: no existe la tabla")
        );
        let silent = vec![statement(0, QueryStatementStateDto::Error, None)];
        assert_eq!(
            statement_failure(&silent).as_deref(),
            Some("Sentencia 1: el motor no dio detalle")
        );
    }

    fn rows() -> Vec<Vec<CellValueDto>> {
        vec![
            vec![CellValueDto::Int(10), CellValueDto::Text("b".into())],
            vec![CellValueDto::Null, CellValueDto::Text("a".into())],
            vec![CellValueDto::Int(2), CellValueDto::Text("c".into())],
            vec![CellValueDto::Float(2.5), CellValueDto::Null],
        ]
    }

    #[test]
    fn f_07_4_header_click_cycles_asc_desc_and_off() {
        let asc = next_sort(None, 1);
        assert_eq!(
            asc,
            Some(GridSort {
                column: 1,
                dir: SortDir::Asc
            })
        );
        let desc = next_sort(asc, 1);
        assert_eq!(desc.map(|sort| sort.dir), Some(SortDir::Desc));
        assert_eq!(next_sort(desc, 1), None);
        // Otra columna empieza siempre en ascendente.
        assert_eq!(next_sort(desc, 0).map(|sort| sort.dir), Some(SortDir::Asc));
        assert_eq!(aria_sort(desc, 1), "descending");
        assert_eq!(aria_sort(desc, 0), "none");
    }

    #[test]
    fn f_07_4_sort_is_numeric_and_leaves_null_last() {
        let rows = rows();
        assert_eq!(
            sort_order(&rows, None),
            None,
            "sin orden se conserva el del motor"
        );

        let asc = sort_order(
            &rows,
            Some(GridSort {
                column: 0,
                dir: SortDir::Asc,
            }),
        );
        assert_eq!(asc, Some(vec![2, 3, 0, 1]));

        let desc = sort_order(
            &rows,
            Some(GridSort {
                column: 0,
                dir: SortDir::Desc,
            }),
        );
        assert_eq!(
            desc,
            Some(vec![0, 3, 2, 1]),
            "NULL al final también en descendente"
        );
    }

    #[test]
    fn f_07_4_sort_text_and_missing_cells() {
        let rows = rows();
        let asc = sort_order(
            &rows,
            Some(GridSort {
                column: 1,
                dir: SortDir::Asc,
            }),
        );
        assert_eq!(asc, Some(vec![1, 0, 2, 3]));
        // Una columna fuera de rango se trata como NULL y no rompe el orden.
        let out = sort_order(
            &rows,
            Some(GridSort {
                column: 9,
                dir: SortDir::Asc,
            }),
        );
        assert_eq!(out, Some(vec![0, 1, 2, 3]));
    }

    #[test]
    fn f_07_4_arrow_keys_move_the_active_cell_within_bounds() {
        assert_eq!(move_cell(None, "ArrowDown", 0, 3), None);
        assert_eq!(move_cell(None, "ArrowDown", 5, 3), Some((0, 0)));
        assert_eq!(move_cell(Some((0, 0)), "ArrowUp", 5, 3), Some((0, 0)));
        assert_eq!(move_cell(Some((0, 0)), "ArrowDown", 5, 3), Some((1, 0)));
        assert_eq!(move_cell(Some((4, 2)), "ArrowDown", 5, 3), Some((4, 2)));
        assert_eq!(move_cell(Some((1, 2)), "ArrowRight", 5, 3), Some((1, 2)));
        assert_eq!(move_cell(Some((1, 1)), "Home", 5, 3), Some((1, 0)));
        assert_eq!(move_cell(Some((1, 0)), "End", 5, 3), Some((1, 2)));
        // Si el resultado encoge, la celda activa se recorta al nuevo tamaño.
        assert_eq!(move_cell(Some((9, 9)), "x", 5, 3), Some((4, 2)));
    }
}
