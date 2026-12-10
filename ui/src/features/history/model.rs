// SPDX-License-Identifier: GPL-3.0-or-later

//! Lógica pura del historial, las consultas guardadas y la auditoría (F-11.1/F-11.2/F-11.3).
//!
//! La UI solo formatea, filtra en memoria y valida formularios: el SQL que se muestra ya viene
//! redactado del motor y aquí nunca se ejecuta nada.

use std::collections::HashSet;

use arka_db_contract::history::{
    AuditEntryDto, AuditOutcomeDto, AuditRiskDto, QueryHistoryEntryDto, QueryHistoryStateDto,
    SavedQueryDto,
};
use arka_db_contract::query::StatementKindDto;

use crate::i18n::{t, tf};

/// Texto de relleno cuando falta un dato.
pub const GAP: &str = "—";

/// Entradas por página que se piden al motor.
pub const PAGE_SIZE: u32 = 100;

/// Longitud máxima del nombre de una consulta guardada.
pub const MAX_NAME_CHARS: usize = 120;

/// Número máximo de etiquetas que se aceptan al guardar.
pub const MAX_TAGS: usize = 20;

/// Fecha y hora UTC `AAAA-MM-DD HH:MM:SS`, sin depender del reloj del sistema.
pub fn format_timestamp(unix_ms: i64) -> String {
    let (year, month, day, hour, minute, second) = parts(unix_ms);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
}

/// Milisegundos con unidad adecuada: `8 ms`, `1,2 s`, `3 min`, `1,5 h`.
pub fn format_duration(ms: u64) -> String {
    if ms < 1_000 {
        return format!("{ms} ms");
    }
    let seconds = ms as f64 / 1_000.0;
    if seconds < 60.0 {
        return format!("{} s", decimal(seconds));
    }
    let minutes = seconds / 60.0;
    if minutes < 60.0 {
        return format!("{} min", decimal(minutes));
    }
    format!("{} h", decimal(minutes / 60.0))
}

/// Entero con separador de miles: `12.400`.
pub fn format_count(value: u64) -> String {
    let digits = value.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(ch);
    }
    grouped
}

/// Trunca por caracteres y añade elipsis; el título conserva el texto completo.
pub fn truncate_chars(text: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let mut chars = text.chars();
    let mut out: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

/// Estado final de una ejecución con icono, texto y clase; nunca solo color.
pub fn history_state_symbol(state: QueryHistoryStateDto) -> &'static str {
    match state {
        QueryHistoryStateDto::Ok => "✓",
        QueryHistoryStateDto::Error => "✕",
        QueryHistoryStateDto::Cancelled => "■",
    }
}

pub fn history_state_label(state: QueryHistoryStateDto) -> &'static str {
    match state {
        QueryHistoryStateDto::Ok => t("grid.outcome.ok"),
        QueryHistoryStateDto::Error => "Error",
        QueryHistoryStateDto::Cancelled => t("grid.outcome.cancelled"),
    }
}

pub fn history_state_class(state: QueryHistoryStateDto) -> &'static str {
    match state {
        QueryHistoryStateDto::Ok => "history-state--ok",
        QueryHistoryStateDto::Error => "history-state--error",
        QueryHistoryStateDto::Cancelled => "history-state--cancelled",
    }
}

/// Tipo de sentencia en mayúsculas estables para la tabla.
pub fn statement_kind_label(kind: StatementKindDto) -> &'static str {
    match kind {
        StatementKindDto::Select => "SELECT",
        StatementKindDto::Insert => "INSERT",
        StatementKindDto::Update => "UPDATE",
        StatementKindDto::Delete => "DELETE",
        StatementKindDto::Ddl => "DDL",
        StatementKindDto::Other => "OTRA",
    }
}

/// Riesgo auditado con icono, texto y clase.
pub fn risk_symbol(risk: AuditRiskDto) -> &'static str {
    match risk {
        AuditRiskDto::Read => "○",
        AuditRiskDto::Write => "✎",
        AuditRiskDto::Destructive => "▲",
    }
}

pub fn risk_label(risk: AuditRiskDto) -> &'static str {
    match risk {
        AuditRiskDto::Read => t("history.kind.read"),
        AuditRiskDto::Write => t("history.kind.write"),
        AuditRiskDto::Destructive => t("migration.risk.breaking"),
    }
}

pub fn risk_class(risk: AuditRiskDto) -> &'static str {
    match risk {
        AuditRiskDto::Read => "history-risk--read",
        AuditRiskDto::Write => "history-risk--write",
        AuditRiskDto::Destructive => "history-risk--destructive",
    }
}

/// Resultado auditado con icono, texto y clase.
pub fn outcome_symbol(outcome: AuditOutcomeDto) -> &'static str {
    match outcome {
        AuditOutcomeDto::Success => "✓",
        AuditOutcomeDto::Error => "✕",
        AuditOutcomeDto::Cancelled => "■",
    }
}

pub fn outcome_label(outcome: AuditOutcomeDto) -> &'static str {
    match outcome {
        AuditOutcomeDto::Success => t("history.outcome.success"),
        AuditOutcomeDto::Error => "Error",
        AuditOutcomeDto::Cancelled => t("grid.outcome.cancelled"),
    }
}

pub fn outcome_class(outcome: AuditOutcomeDto) -> &'static str {
    match outcome {
        AuditOutcomeDto::Success => "history-state--ok",
        AuditOutcomeDto::Error => "history-state--error",
        AuditOutcomeDto::Cancelled => "history-state--cancelled",
    }
}

/// Tokens normalizados de una búsqueda local; todos deben aparecer en la entrada.
fn tokens(query: &str) -> Vec<String> {
    query
        .split_whitespace()
        .map(|token| token.to_lowercase())
        .collect()
}

fn matches(haystacks: &[&str], tokens: &[String]) -> bool {
    tokens.iter().all(|token| {
        haystacks
            .iter()
            .any(|text| text.to_lowercase().contains(token))
    })
}

/// Filtra el historial cargado por texto local (SQL, conexión, estado, tipo y error).
pub fn filter_history(entries: &[QueryHistoryEntryDto], query: &str) -> Vec<QueryHistoryEntryDto> {
    let tokens = tokens(query.trim());
    if tokens.is_empty() {
        return entries.to_vec();
    }
    entries
        .iter()
        .filter(|entry| {
            let state = history_state_label(entry.state);
            let kind = statement_kind_label(entry.kind);
            let error = entry.error.as_deref().unwrap_or("");
            matches(
                &[&entry.sql_redacted, &entry.connection, state, kind, error],
                &tokens,
            )
        })
        .cloned()
        .collect()
}

/// Filtra las consultas guardadas cargadas por nombre, carpeta, conexión, SQL o etiquetas.
pub fn filter_saved(entries: &[SavedQueryDto], query: &str) -> Vec<SavedQueryDto> {
    let tokens = tokens(query.trim());
    if tokens.is_empty() {
        return entries.to_vec();
    }
    entries
        .iter()
        .filter(|entry| {
            let folder = entry.folder.as_deref().unwrap_or("");
            let connection = entry.connection.as_deref().unwrap_or("");
            let tags = entry.tags.join(" ");
            matches(
                &[&entry.name, folder, connection, &entry.sql, &tags],
                &tokens,
            )
        })
        .cloned()
        .collect()
}

/// Filtra la auditoría cargada por acción, riesgo, resultado, conexión, origen y SQL.
pub fn filter_audit(entries: &[AuditEntryDto], query: &str) -> Vec<AuditEntryDto> {
    let tokens = tokens(query.trim());
    if tokens.is_empty() {
        return entries.to_vec();
    }
    entries
        .iter()
        .filter(|entry| {
            let connection = entry.connection.as_deref().unwrap_or("");
            let sql = entry.sql_redacted.as_deref().unwrap_or("");
            let risk = risk_label(entry.risk);
            let outcome = outcome_label(entry.outcome);
            matches(
                &[&entry.action, connection, sql, risk, outcome, &entry.origin],
                &tokens,
            )
        })
        .cloned()
        .collect()
}

/// Desplazamiento de la página (0-based) que se pasa a `ListHistory`/`ListAudit`.
pub fn page_offset(page: u32) -> u32 {
    page.saturating_mul(PAGE_SIZE)
}

/// Número de páginas para un total; 0 cuando no hay entradas.
pub fn page_count(total: u64) -> u32 {
    if total == 0 {
        0
    } else {
        total.div_ceil(u64::from(PAGE_SIZE)) as u32
    }
}

/// Página válida dentro del total (0-based).
pub fn clamp_page(page: u32, total: u64) -> u32 {
    let count = page_count(total);
    if count == 0 {
        0
    } else {
        page.min(count - 1)
    }
}

/// Resumen honesto de la página actual.
pub fn page_summary(page: u32, total: u64) -> String {
    let count = page_count(total);
    if count == 0 {
        t("history.page.empty").to_owned()
    } else {
        tf(
            "history.page.summary",
            &[
                ("page", &(clamp_page(page, total) + 1).to_string()),
                ("pages", &count.to_string()),
                ("total", &format_count(total)),
            ],
        )
    }
}

/// Página siguiente, si existe.
pub fn next_page(page: u32, total: u64) -> Option<u32> {
    let count = page_count(total);
    (page + 1 < count).then_some(page + 1)
}

/// Página anterior, si existe.
pub fn previous_page(page: u32) -> Option<u32> {
    page.checked_sub(1)
}

/// Valida y normaliza el nombre de una consulta guardada.
pub fn validate_query_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(t("history.error.name").to_owned());
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(tf(
            "history.error.name_long",
            &[("max", &MAX_NAME_CHARS.to_string())],
        ));
    }
    if name
        .chars()
        .any(|ch| ch == '\0' || ch == '\n' || ch == '\r')
    {
        return Err(t("history.error.name_chars").to_owned());
    }
    Ok(name.to_owned())
}

/// SQL del editor que «Guardar consulta actual» puede guardar (#70): el texto tal cual, si no
/// está vacío.
pub fn saveable_sql(editor: &str) -> Option<String> {
    (!editor.trim().is_empty()).then(|| editor.to_owned())
}

/// Valida lo imprescindible antes de enviar `SaveQuery`.
pub fn validate_saved_query(name: &str, sql: &str) -> Result<String, String> {
    let name = validate_query_name(name)?;
    if sql.trim().is_empty() {
        return Err(t("history.error.no_sql").to_owned());
    }
    Ok(name)
}

/// Separa etiquetas por comas, punto y coma o saltos de línea, sin duplicados.
///
/// La comparación ignora mayúsculas y conserva la primera grafía; las vacías se descartan.
pub fn parse_tags(raw: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    raw.split([',', ';', '\n'])
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .filter(|tag| seen.insert(tag.to_lowercase()))
        .take(MAX_TAGS)
        .map(str::to_owned)
        .collect()
}

/// Recuento de la auditoría por riesgo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RiskCounts {
    pub read: usize,
    pub write: usize,
    pub destructive: usize,
}

impl RiskCounts {
    pub fn total(self) -> usize {
        self.read + self.write + self.destructive
    }
}

/// Cuenta las entradas por riesgo para resumir la página sin perder ninguna.
pub fn risk_counts(entries: &[AuditEntryDto]) -> RiskCounts {
    let mut counts = RiskCounts::default();
    for entry in entries {
        match entry.risk {
            AuditRiskDto::Read => counts.read += 1,
            AuditRiskDto::Write => counts.write += 1,
            AuditRiskDto::Destructive => counts.destructive += 1,
        }
    }
    counts
}

/// Resumen legible del riesgo de la página; omite los recuentos a cero.
pub fn risk_summary(counts: RiskCounts) -> String {
    let mut parts = Vec::new();
    for (count, one, many) in [
        (
            counts.read,
            "history.risk.read_one",
            "history.risk.read_many",
        ),
        (
            counts.write,
            "history.risk.write_one",
            "history.risk.write_many",
        ),
        (
            counts.destructive,
            "history.risk.destructive_one",
            "history.risk.destructive_many",
        ),
    ] {
        if count > 0 {
            let key = if count == 1 { one } else { many };
            parts.push(tf(key, &[("count", &count.to_string())]));
        }
    }
    if parts.is_empty() {
        t("history.no_actions").to_owned()
    } else {
        parts.join(" · ")
    }
}

fn decimal(value: f64) -> String {
    let text = format!("{value:.1}");
    if let Some(integer) = text.strip_suffix(".0") {
        integer.to_owned()
    } else {
        crate::i18n::decimal_separator(&text)
    }
}

/// Descompone milisegundos Unix en componentes UTC.
fn parts(unix_ms: i64) -> (i64, i64, i64, i64, i64, i64) {
    let seconds = unix_ms.div_euclid(1_000);
    let days = seconds.div_euclid(86_400);
    let seconds_of_day = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    (
        year,
        month,
        day,
        seconds_of_day / 3_600,
        (seconds_of_day % 3_600) / 60,
        seconds_of_day % 60,
    )
}

/// Algoritmo civil de Howard Hinnant: días desde 1970 → `(año, mes, día)` en UTC.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_11_2_issue_70_the_editor_sql_is_saveable_when_it_has_content() {
        assert_eq!(
            saveable_sql("  SELECT 1  "),
            Some("  SELECT 1  ".to_owned()),
            "se guarda tal cual está en el editor"
        );
        assert_eq!(saveable_sql(""), None);
        assert_eq!(saveable_sql(" \n\t "), None);
    }

    fn history_entry(id: &str, sql: &str, state: QueryHistoryStateDto) -> QueryHistoryEntryDto {
        QueryHistoryEntryDto {
            id: id.to_owned(),
            connection: "conn-1".to_owned(),
            sql_redacted: sql.to_owned(),
            started_at_unix_ms: 1_700_000_000_000,
            duration_ms: 12,
            rows: 3,
            state,
            error: None,
            kind: StatementKindDto::Select,
        }
    }

    fn saved(id: &str, name: &str, tags: &[&str]) -> SavedQueryDto {
        SavedQueryDto {
            id: id.to_owned(),
            name: name.to_owned(),
            folder: Some("Ventas".to_owned()),
            connection: Some("conn-1".to_owned()),
            sql: "SELECT 1".to_owned(),
            tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
            created_at_unix_ms: 0,
            updated_at_unix_ms: 1_700_000_000_000,
        }
    }

    fn audit(id: &str, risk: AuditRiskDto, outcome: AuditOutcomeDto) -> AuditEntryDto {
        AuditEntryDto {
            id: id.to_owned(),
            connection: Some("conn-1".to_owned()),
            action: "query.execute".to_owned(),
            sql_redacted: Some("SELECT * FROM users WHERE id = ?".to_owned()),
            risk,
            started_at_unix_ms: 1_700_000_000_000,
            duration_ms: Some(8),
            rows: Some(1),
            outcome,
            origin: "query".to_owned(),
        }
    }

    #[test]
    fn f_11_1_dates_durations_and_counts_are_human_readable() {
        assert_eq!(format_timestamp(0), "1970-01-01 00:00:00");
        assert_eq!(format_timestamp(1_700_000_000_000), "2023-11-14 22:13:20");
        assert_eq!(format_timestamp(-1_000), "1969-12-31 23:59:59");

        assert_eq!(format_duration(0), "0 ms");
        assert_eq!(format_duration(999), "999 ms");
        assert_eq!(format_duration(1_200), "1,2 s");
        assert_eq!(format_duration(180_000), "3 min");
        assert_eq!(format_duration(5_400_000), "1,5 h");
        assert_eq!(format_count(12_400), "12.400");
        assert_eq!(format_count(42), "42");
    }

    #[test]
    fn f_11_1_state_kind_and_truncation_keep_text_not_just_color() {
        assert_eq!(history_state_symbol(QueryHistoryStateDto::Ok), "✓");
        assert_eq!(history_state_label(QueryHistoryStateDto::Error), "Error");
        assert_eq!(
            history_state_class(QueryHistoryStateDto::Cancelled),
            "history-state--cancelled"
        );
        assert_eq!(statement_kind_label(StatementKindDto::Ddl), "DDL");
        assert_eq!(statement_kind_label(StatementKindDto::Other), "OTRA");

        let long = "SELECT id, email, created_at FROM customers WHERE id = $1";
        assert_eq!(truncate_chars(long, 10), "SELECT id,…");
        assert_eq!(truncate_chars("short", 10), "short");
        assert_eq!(truncate_chars("short", 0), "");
    }

    #[test]
    fn f_11_1_local_history_filter_matches_several_tokens_without_case() {
        let entries = [
            history_entry(
                "1",
                "SELECT * FROM users WHERE id = ?",
                QueryHistoryStateDto::Ok,
            ),
            history_entry(
                "2",
                "DELETE FROM sessions WHERE expired = ?",
                QueryHistoryStateDto::Error,
            ),
        ];

        assert_eq!(filter_history(&entries, "").len(), 2);
        assert_eq!(filter_history(&entries, "select users").len(), 1);
        assert_eq!(filter_history(&entries, "CONN-1 error").len(), 1);
        assert_eq!(filter_history(&entries, "delete error")[0].id, "2");
        assert!(filter_history(&entries, "drop table").is_empty());
    }

    #[test]
    fn f_11_2_saved_filter_and_tag_parsing_avoid_duplicates() {
        let entries = [
            saved("a", "Ventas del mes", &["ventas", "mensual"]),
            saved("b", "Clientes activos", &["crm"]),
        ];

        assert_eq!(filter_saved(&entries, "del mes").len(), 1);
        assert_eq!(filter_saved(&entries, "CRM clientes")[0].id, "b");
        assert_eq!(filter_saved(&entries, "mensual").len(), 1);

        assert_eq!(
            parse_tags("ventas, CRM; ventas\n,  semanal  , crm,"),
            ["ventas", "CRM", "semanal"]
        );
        assert!(parse_tags(" , ; \n ").is_empty());
    }

    #[test]
    fn f_11_2_saved_query_name_is_trimmed_and_validated() {
        assert_eq!(
            validate_query_name("  Ventas del mes  "),
            Ok("Ventas del mes".to_owned())
        );
        assert!(validate_query_name("   ").is_err());
        assert!(validate_query_name("dos\nlíneas").is_err());
        let long = "x".repeat(MAX_NAME_CHARS + 1);
        assert!(validate_query_name(&long).is_err());

        assert_eq!(
            validate_saved_query("Consulta", "SELECT 1"),
            Ok("Consulta".to_owned())
        );
        assert!(validate_saved_query("Consulta", "   ").is_err());
        assert!(validate_saved_query("", "SELECT 1").is_err());
    }

    #[test]
    fn f_11_1_pagination_clamps_and_summarizes_without_inventing_pages() {
        assert_eq!(page_offset(0), 0);
        assert_eq!(page_offset(2), 200);
        assert_eq!(page_count(0), 0);
        assert_eq!(page_count(1), 1);
        assert_eq!(page_count(100), 1);
        assert_eq!(page_count(101), 2);
        assert_eq!(clamp_page(9, 101), 1);
        assert_eq!(clamp_page(9, 0), 0);
        assert_eq!(page_summary(0, 0), "Sin entradas");
        assert_eq!(page_summary(0, 101), "Página 1 de 2 · 101 entradas");
        assert_eq!(next_page(0, 101), Some(1));
        assert_eq!(next_page(1, 101), None);
        assert_eq!(previous_page(0), None);
        assert_eq!(previous_page(1), Some(0));
    }

    #[test]
    fn f_11_3_audit_filter_and_risk_counts_explain_the_page() {
        let entries = [
            audit("1", AuditRiskDto::Read, AuditOutcomeDto::Success),
            audit("2", AuditRiskDto::Write, AuditOutcomeDto::Error),
            audit("3", AuditRiskDto::Destructive, AuditOutcomeDto::Cancelled),
        ];

        assert_eq!(filter_audit(&entries, "lectura").len(), 1);
        assert_eq!(filter_audit(&entries, "query.execute error")[0].id, "2");
        assert_eq!(filter_audit(&entries, "destructivo").len(), 1);

        // Rediseño: glifo de texto, no emoji (⚠ se pintaba como emoji en algunos sistemas).
        assert_eq!(risk_symbol(AuditRiskDto::Destructive), "▲");
        assert_eq!(risk_label(AuditRiskDto::Write), "Escritura");
        assert_eq!(outcome_label(AuditOutcomeDto::Cancelled), "Cancelada");
        assert_eq!(outcome_class(AuditOutcomeDto::Success), "history-state--ok");

        let counts = risk_counts(&entries);
        assert_eq!(counts.total(), 3);
        assert_eq!(counts.read, 1);
        assert_eq!(counts.write, 1);
        assert_eq!(counts.destructive, 1);
        assert_eq!(
            risk_summary(counts),
            "1 lectura · 1 escritura · 1 destructiva"
        );
        assert_eq!(
            risk_summary(RiskCounts::default()),
            "Sin acciones en esta página"
        );
        assert_eq!(
            risk_summary(RiskCounts {
                read: 2,
                write: 0,
                destructive: 0
            }),
            "2 lecturas"
        );
    }
}
