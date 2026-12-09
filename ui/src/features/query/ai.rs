// SPDX-License-Identifier: GPL-3.0-or-later

//! Lógica pura de la caja de IA del editor: diff, aplicación/deshacer y estados de error.
//!
//! La propuesta de la IA nunca se ejecuta aquí. Aplicar solo cambia el texto del editor y la
//! ejecución sigue pasando por la vista previa y la confirmación firmada de siempre.

use arka_db_contract::assistant::SqlRewriteSuggestionDto;

use super::model::{utf16_len, utf16_to_byte};

/// Línea del diff entre el SQL actual y la propuesta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffLine {
    Context(String),
    Added(String),
    Removed(String),
}

impl DiffLine {
    /// Signo visible; el color nunca es la única señal.
    pub fn sign(&self) -> &'static str {
        match self {
            Self::Context(_) => " ",
            Self::Added(_) => "+",
            Self::Removed(_) => "−",
        }
    }

    /// Etiqueta para lectores de pantalla.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Context(_) => "Igual",
            Self::Added(_) => "Añadida",
            Self::Removed(_) => "Eliminada",
        }
    }

    pub fn class(&self) -> &'static str {
        match self {
            Self::Context(_) => "context",
            Self::Added(_) => "added",
            Self::Removed(_) => "removed",
        }
    }

    pub fn text(&self) -> &str {
        match self {
            Self::Context(text) | Self::Added(text) | Self::Removed(text) => text,
        }
    }
}

/// Máximo de celdas de la matriz LCS. Un SQL normal no se acerca; si lo hiciera, se muestra
/// todo el tramo cambiado como eliminado y añadido en vez de bloquear el hilo de la UI.
const MAX_DIFF_CELLS: usize = 250_000;

/// Diff línea a línea sin dependencias externas.
pub fn diff_lines(before: &str, after: &str) -> Vec<DiffLine> {
    let before: Vec<&str> = before.lines().collect();
    let after: Vec<&str> = after.lines().collect();

    let mut prefix = 0;
    while prefix < before.len() && prefix < after.len() && before[prefix] == after[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < before.len().saturating_sub(prefix)
        && suffix < after.len().saturating_sub(prefix)
        && before[before.len() - 1 - suffix] == after[after.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let mut lines = Vec::with_capacity(before.len().max(after.len()));
    lines.extend(
        before[..prefix]
            .iter()
            .map(|line| DiffLine::Context((*line).to_owned())),
    );
    lines.extend(lcs_diff(
        &before[prefix..before.len() - suffix],
        &after[prefix..after.len() - suffix],
    ));
    lines.extend(
        before[before.len() - suffix..]
            .iter()
            .map(|line| DiffLine::Context((*line).to_owned())),
    );
    lines
}

fn lcs_diff(before: &[&str], after: &[&str]) -> Vec<DiffLine> {
    if before.is_empty() {
        return after
            .iter()
            .map(|line| DiffLine::Added((*line).to_owned()))
            .collect();
    }
    if after.is_empty() {
        return before
            .iter()
            .map(|line| DiffLine::Removed((*line).to_owned()))
            .collect();
    }
    if (before.len() + 1).saturating_mul(after.len() + 1) > MAX_DIFF_CELLS {
        let mut lines: Vec<DiffLine> = before
            .iter()
            .map(|line| DiffLine::Removed((*line).to_owned()))
            .collect();
        lines.extend(after.iter().map(|line| DiffLine::Added((*line).to_owned())));
        return lines;
    }

    let width = after.len() + 1;
    let mut table = vec![0_u32; (before.len() + 1) * width];
    for i in (0..before.len()).rev() {
        for j in (0..after.len()).rev() {
            table[i * width + j] = if before[i] == after[j] {
                table[(i + 1) * width + j + 1] + 1
            } else {
                table[(i + 1) * width + j].max(table[i * width + j + 1])
            };
        }
    }

    let mut lines = Vec::with_capacity(before.len() + after.len());
    let (mut i, mut j) = (0, 0);
    while i < before.len() && j < after.len() {
        if before[i] == after[j] {
            lines.push(DiffLine::Context(before[i].to_owned()));
            i += 1;
            j += 1;
        } else if table[(i + 1) * width + j] >= table[i * width + j + 1] {
            lines.push(DiffLine::Removed(before[i].to_owned()));
            i += 1;
        } else {
            lines.push(DiffLine::Added(after[j].to_owned()));
            j += 1;
        }
    }
    while i < before.len() {
        lines.push(DiffLine::Removed(before[i].to_owned()));
        i += 1;
    }
    while j < after.len() {
        lines.push(DiffLine::Added(after[j].to_owned()));
        j += 1;
    }
    lines
}

/// Dónde se aplica una propuesta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyTarget {
    /// Sustituye todo el contenido del editor.
    Editor,
    /// Sustituye únicamente la selección actual.
    Selection,
}

/// Cambio aplicado al editor. Guarda el texto anterior para ofrecer «Deshacer» una vez.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedChange {
    pub previous: String,
    pub sql: String,
}

impl AppliedChange {
    /// Devuelve el SQL anterior solo si el editor sigue mostrando exactamente lo aplicado.
    pub fn undo(&self, current: &str) -> Option<String> {
        (current == self.sql).then(|| self.previous.clone())
    }
}

/// Aplica una propuesta de forma pura. Devuelve `None` si no hay cambio real o si falta la
/// selección necesaria.
pub fn apply_rewrite(
    sql: &str,
    selection_start: usize,
    selection: &str,
    replacement: &str,
    target: ApplyTarget,
) -> Option<AppliedChange> {
    if replacement.trim().is_empty() {
        return None;
    }

    let next = match target {
        ApplyTarget::Editor => replacement.to_owned(),
        ApplyTarget::Selection if selection.is_empty() => return None,
        ApplyTarget::Selection => {
            let total = utf16_len(sql);
            let start = selection_start.min(total);
            let end = start.saturating_add(utf16_len(selection)).min(total);
            if start == end {
                return None;
            }
            let start_byte = utf16_to_byte(sql, start);
            let end_byte = utf16_to_byte(sql, end);
            let mut next = String::with_capacity(sql.len() + replacement.len());
            next.push_str(&sql[..start_byte]);
            next.push_str(replacement);
            next.push_str(&sql[end_byte..]);
            next
        }
    };

    (next != sql).then(|| AppliedChange {
        previous: sql.to_owned(),
        sql: next,
    })
}

/// Resumen de la propuesta que pinta la caja de IA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestionSummary {
    pub warnings: Vec<String>,
    pub destructive: bool,
    pub destructive_notice: Option<&'static str>,
    pub estimated_tokens: Option<u32>,
}

pub fn summarize(suggestion: &SqlRewriteSuggestionDto) -> SuggestionSummary {
    SuggestionSummary {
        warnings: suggestion.warnings.clone(),
        destructive: suggestion.destructive,
        destructive_notice: destructive_notice(suggestion.destructive),
        estimated_tokens: suggestion.estimated_prompt_tokens,
    }
}

/// Aviso fijo para propuestas destructivas. Aplicar nunca ejecuta.
pub fn destructive_notice(destructive: bool) -> Option<&'static str> {
    destructive.then_some(
        "La propuesta contiene operaciones destructivas. Aplicarla solo cambia el editor; al \
         ejecutar se pedirá la confirmación firmada.",
    )
}

/// Error visible de la caja de IA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiIssue {
    /// Falta la clave o el modelo: se ofrece el enlace a Configuración › Asistente IA.
    NotConfigured,
    Failed(String),
}

impl AiIssue {
    pub fn from_error(code: &str, message: &str) -> Self {
        if code == "assistant.not-configured" {
            Self::NotConfigured
        } else {
            Self::Failed(message.to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn suggestion() -> SqlRewriteSuggestionDto {
        SqlRewriteSuggestionDto {
            sql: "SELECT id FROM customers WHERE active".to_owned(),
            explanation: "Se añade un filtro".to_owned(),
            warnings: vec!["El esquema se recortó".to_owned()],
            destructive: false,
            estimated_prompt_tokens: Some(42),
        }
    }

    #[test]
    fn f_20_2_diff_marks_context_removals_and_additions_line_by_line() {
        let lines = diff_lines("SELECT a\nFROM t", "SELECT a, b\nFROM t\nWHERE x = 1");

        assert_eq!(
            lines,
            [
                DiffLine::Removed("SELECT a".to_owned()),
                DiffLine::Added("SELECT a, b".to_owned()),
                DiffLine::Context("FROM t".to_owned()),
                DiffLine::Added("WHERE x = 1".to_owned()),
            ]
        );
        assert_eq!(lines[0].sign(), "−");
        assert_eq!(lines[1].sign(), "+");
        assert_eq!(lines[2].sign(), " ");
        assert_eq!(lines[0].label(), "Eliminada");
        assert_eq!(lines[1].class(), "added");
    }

    #[test]
    fn f_20_2_diff_handles_empty_old_and_identical_sql() {
        assert_eq!(
            diff_lines("", "SELECT 1"),
            [DiffLine::Added("SELECT 1".to_owned())]
        );
        assert_eq!(
            diff_lines("SELECT 1", "SELECT 1"),
            [DiffLine::Context("SELECT 1".to_owned())]
        );
    }

    #[test]
    fn f_20_3_apply_replaces_the_whole_editor_and_can_be_undone_once() {
        let applied = apply_rewrite(
            "SELECT 1",
            0,
            "",
            "SELECT 1;\nSELECT 2;",
            ApplyTarget::Editor,
        )
        .expect("hay cambio");

        assert_eq!(applied.sql, "SELECT 1;\nSELECT 2;");
        assert_eq!(applied.undo(&applied.sql).as_deref(), Some("SELECT 1"));
        assert_eq!(applied.undo("SELECT 3"), None);
    }

    #[test]
    fn f_20_3_apply_to_selection_respects_utf16_offsets() {
        let applied = apply_rewrite("SELECT ñ FROM t", 7, "ñ", "nombre", ApplyTarget::Selection)
            .expect("hay selección");

        assert_eq!(applied.sql, "SELECT nombre FROM t");
        assert_eq!(applied.previous, "SELECT ñ FROM t");
        assert_eq!(
            apply_rewrite("SELECT 1", 0, "", "SELECT 2", ApplyTarget::Selection),
            None
        );
    }

    #[test]
    fn f_20_3_an_identical_proposal_has_nothing_to_apply() {
        assert_eq!(
            apply_rewrite("SELECT 1", 0, "", "SELECT 1", ApplyTarget::Editor),
            None
        );
    }

    #[test]
    fn f_20_4_warnings_and_destructive_flag_survive_in_the_summary() {
        let summary = summarize(&suggestion());
        assert_eq!(summary.warnings, ["El esquema se recortó"]);
        assert!(!summary.destructive);
        assert_eq!(summary.destructive_notice, None);
        assert_eq!(summary.estimated_tokens, Some(42));

        let mut destructive = suggestion();
        destructive.destructive = true;
        let summary = summarize(&destructive);
        assert!(summary.destructive);
        assert!(summary.destructive_notice.is_some());
    }

    #[test]
    fn f_20_5_not_configured_is_distinguished_from_other_failures() {
        assert_eq!(
            AiIssue::from_error("assistant.not-configured", "Configura la IA"),
            AiIssue::NotConfigured
        );
        assert_eq!(
            AiIssue::from_error("ai.provider", "Sin conexión"),
            AiIssue::Failed("Sin conexión".to_owned())
        );
    }
}
