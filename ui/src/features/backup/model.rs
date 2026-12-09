// SPDX-License-Identifier: GPL-3.0-or-later

//! Lógica pura del diálogo de copias y restauración (F-18).
//!
//! Formato de bytes, fechas y nombres de archivo, validación de formularios y traducción del
//! `BackupJobDto` a algo que se pueda pintar. No conoce Tauri, la red, el disco ni el motor.

use arka_db_contract::backup::{
    BackupJobDto, BackupJobKindDto, DumpContentDto, DumpFormatDto, DumpScopeDto, JobStateDto,
};
use arka_db_contract::connection::EngineKindDto;

/// Texto de relleno cuando falta un dato.
pub const GAP: &str = "—";

/// Motores con copia y restauración soportadas por la UI.
///
/// Redis e InfluxDB tienen su propio flujo; SQL Server y MongoDB llegan en v1.x.
pub fn supports_backup(engine: EngineKindDto) -> bool {
    matches!(
        engine,
        EngineKindDto::Postgres
            | EngineKindDto::Mysql
            | EngineKindDto::Mariadb
            | EngineKindDto::Sqlite
    )
}

/// Formatos que admite un motor, en el orden en que se ofrecen.
pub fn formats_for(engine: EngineKindDto) -> Vec<DumpFormatDto> {
    match engine {
        EngineKindDto::Postgres => vec![DumpFormatDto::Sql, DumpFormatDto::PostgresCustom],
        EngineKindDto::Sqlite => vec![DumpFormatDto::Sql, DumpFormatDto::SqliteFile],
        _ => vec![DumpFormatDto::Sql],
    }
}

/// `true` si el motor admite el formato elegido.
pub fn format_supported(engine: EngineKindDto, format: DumpFormatDto) -> bool {
    formats_for(engine).contains(&format)
}

/// Etiqueta visible de un formato.
pub fn format_label(format: DumpFormatDto) -> &'static str {
    match format {
        DumpFormatDto::Sql => "SQL plano",
        DumpFormatDto::PostgresCustom => "Personalizado de PostgreSQL",
        DumpFormatDto::SqliteFile => "Archivo SQLite",
    }
}

/// Extensión sugerida para un formato.
pub fn format_extension(format: DumpFormatDto) -> &'static str {
    match format {
        DumpFormatDto::Sql => "sql",
        DumpFormatDto::PostgresCustom => "dump",
        DumpFormatDto::SqliteFile => "db",
    }
}

/// Etiqueta visible del ámbito de un dump.
pub fn scope_label(scope: DumpScopeDto) -> &'static str {
    match scope {
        DumpScopeDto::Database => "Base de datos",
        DumpScopeDto::Schema => "Esquema",
        DumpScopeDto::Tables => "Tablas",
    }
}

/// Etiqueta visible del contenido de un dump.
pub fn content_label(content: DumpContentDto) -> &'static str {
    match content {
        DumpContentDto::Schema => "Solo esquema",
        DumpContentDto::Data => "Solo datos",
        DumpContentDto::SchemaAndData => "Esquema y datos",
    }
}

/// Icono + texto + clase de un estado de trabajo. Nunca se comunica solo con color.
pub fn job_state_symbol(state: JobStateDto) -> &'static str {
    match state {
        JobStateDto::Queued => "◷",
        JobStateDto::Running => "●",
        JobStateDto::Done => "✓",
        JobStateDto::Failed => "✕",
        JobStateDto::Cancelled => "■",
    }
}

pub fn job_state_label(state: JobStateDto) -> &'static str {
    match state {
        JobStateDto::Queued => "En cola",
        JobStateDto::Running => "En curso",
        JobStateDto::Done => "Completado",
        JobStateDto::Failed => "Falló",
        JobStateDto::Cancelled => "Cancelado",
    }
}

pub fn job_state_class(state: JobStateDto) -> &'static str {
    match state {
        JobStateDto::Queued => "backup-job--queued",
        JobStateDto::Running => "backup-job--running",
        JobStateDto::Done => "backup-job--done",
        JobStateDto::Failed => "backup-job--failed",
        JobStateDto::Cancelled => "backup-job--cancelled",
    }
}

/// `true` cuando el trabajo ya no va a cambiar y el polling debe parar.
pub fn job_is_terminal(state: JobStateDto) -> bool {
    matches!(
        state,
        JobStateDto::Done | JobStateDto::Failed | JobStateDto::Cancelled
    )
}

/// Etiqueta del tipo de trabajo.
pub fn job_kind_label(kind: BackupJobKindDto) -> &'static str {
    match kind {
        BackupJobKindDto::Dump => "Copia",
        BackupJobKindDto::Restore => "Restauración",
    }
}

/// Vista derivada de un `BackupJobDto`: estado con icono/texto y un detalle sin inventar datos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobView {
    pub kind_label: &'static str,
    pub state_label: &'static str,
    pub state_symbol: &'static str,
    pub state_class: &'static str,
    pub terminal: bool,
    pub detail: String,
}

/// Traduce el DTO del backend a la vista. Un fallo nunca se pinta como éxito.
pub fn job_view(job: &BackupJobDto) -> JobView {
    let detail = match job.state {
        JobStateDto::Queued => "En espera de un hueco para arrancar.".to_owned(),
        JobStateDto::Running => "El motor está trabajando en ello.".to_owned(),
        JobStateDto::Done => match &job.artifact {
            Some(artifact) => format!(
                "{} · {} · SHA-256 {}",
                artifact.path,
                format_bytes(artifact.bytes),
                short_hash(&artifact.sha256)
            ),
            None => "Completado sin artefacto asociado.".to_owned(),
        },
        JobStateDto::Failed => job
            .error
            .clone()
            .filter(|error| !error.trim().is_empty())
            .unwrap_or_else(|| "Falló sin detalle del motor.".to_owned()),
        JobStateDto::Cancelled => "Cancelado antes de terminar.".to_owned(),
    };

    JobView {
        kind_label: job_kind_label(job.kind),
        state_label: job_state_label(job.state),
        state_symbol: job_state_symbol(job.state),
        state_class: job_state_class(job.state),
        terminal: job_is_terminal(job.state),
        detail,
    }
}

/// Primeros 12 caracteres de un SHA-256, con elipsis; el valor completo va en el `title`.
pub fn short_hash(hash: &str) -> String {
    let hash = hash.trim();
    if hash.chars().count() <= 12 {
        hash.to_owned()
    } else {
        format!("{}…", hash.chars().take(12).collect::<String>())
    }
}

/// Bytes en unidades binarias con coma decimal: `900 B`, `1,5 KB`, `2,4 GB`.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{} {}", decimal(value), UNITS[unit])
    }
}

fn decimal(value: f64) -> String {
    let text = format!("{value:.1}");
    if let Some(integer) = text.strip_suffix(".0") {
        integer.to_owned()
    } else {
        text.replace('.', ",")
    }
}

/// Duración con unidad adecuada: `<1 s`, `2,5 s`, `3 min`.
pub fn format_duration(ms: Option<u64>) -> String {
    let Some(ms) = ms else {
        return GAP.to_owned();
    };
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

/// Reduce un nombre a un slug seguro para un archivo: `Mi Base! 2024` → `mi-base-2024`.
pub fn slugify(name: &str) -> String {
    let mut slug = String::new();
    let mut pending_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            pending_dash = false;
        } else if !slug.is_empty() && !pending_dash {
            slug.push('-');
            pending_dash = true;
        }
    }
    let slug = slug.trim_end_matches('-').to_owned();
    if slug.is_empty() {
        "backup".to_owned()
    } else {
        slug
    }
}

/// Nombre sugerido: `{slug}-{AAAAMMDD-HHMMSS}.{ext}`. `unix_ms` mantiene la función pura.
pub fn default_file_name(name: &str, format: DumpFormatDto, unix_ms: i64) -> String {
    format!(
        "{}-{}.{}",
        slugify(name),
        compact_timestamp(unix_ms),
        format_extension(format)
    )
}

/// Fecha y hora UTC `AAAA-MM-DD HH:MM`, sin dependencias de reloj ni zona horaria.
pub fn format_timestamp(unix_ms: i64) -> String {
    let (year, month, day, hour, minute, _) = parts(unix_ms);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
}

fn compact_timestamp(unix_ms: i64) -> String {
    let (year, month, day, hour, minute, second) = parts(unix_ms);
    format!("{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}")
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

/// Separa una lista escrita a mano por comas, punto y coma o espacios.
pub fn parse_tables(raw: &str) -> Vec<String> {
    raw.split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace())
        .map(str::trim)
        .filter(|table| !table.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Valida una ruta de archivo escrita a mano (no hay selector nativo).
pub fn validate_destination(path: &str) -> Result<(), String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("Indica la ruta del archivo.".to_owned());
    }
    if path
        .chars()
        .any(|ch| ch == '\0' || ch == '\n' || ch == '\r')
    {
        return Err("La ruta contiene caracteres no válidos.".to_owned());
    }
    if path.ends_with('/') || path.ends_with('\\') {
        return Err("La ruta debe terminar en un nombre de archivo.".to_owned());
    }
    Ok(())
}

/// Valida el formulario de creación. Devuelve el primer problema legible.
#[allow(clippy::too_many_arguments)]
pub fn validate_dump(
    engine: EngineKindDto,
    scope: DumpScopeDto,
    schema: &str,
    tables: &str,
    format: DumpFormatDto,
    destination: &str,
    overwrite: bool,
    overwrite_confirmed: bool,
) -> Result<(), String> {
    if !format_supported(engine, format) {
        return Err("El motor no admite el formato elegido.".to_owned());
    }
    match scope {
        DumpScopeDto::Database => {}
        DumpScopeDto::Schema => {
            if schema.trim().is_empty() {
                return Err("Indica el esquema que se copiará.".to_owned());
            }
        }
        DumpScopeDto::Tables => {
            if parse_tables(tables).is_empty() {
                return Err("Indica al menos una tabla.".to_owned());
            }
        }
    }
    validate_destination(destination)?;
    if overwrite && !overwrite_confirmed {
        return Err("Confirma que se sobrescribirá el archivo existente.".to_owned());
    }
    Ok(())
}

/// Valida el formulario de restauración, incluida la confirmación tipada.
pub fn validate_restore(
    engine: EngineKindDto,
    format: DumpFormatDto,
    source: &str,
    read_only: bool,
    expected_name: &str,
    confirm_typed: &str,
) -> Result<(), String> {
    if !format_supported(engine, format) {
        return Err("El motor no admite el formato elegido.".to_owned());
    }
    validate_destination(source)?;
    if read_only && !confirm_matches(expected_name, confirm_typed) {
        return Err(format!(
            "Escribe «{}» para confirmar la restauración.",
            expected_name.trim()
        ));
    }
    Ok(())
}

/// La confirmación tipada debe coincidir con el nombre, ignorando espacios sobrantes.
pub fn confirm_matches(expected: &str, typed: &str) -> bool {
    let expected = expected.trim();
    !expected.is_empty() && typed.trim() == expected
}

/// `true` si un código o mensaje de error señala que falta la herramienta del motor.
pub fn is_tool_missing(code: &str) -> bool {
    let code = code.to_ascii_lowercase();
    code.contains("tool-missing") || code.contains("tool_missing")
}

/// Instrucciones accionables cuando falta `pg_dump`/`mysqldump`/`sqlite3`.
pub fn tool_missing_help(engine: EngineKindDto) -> &'static str {
    match engine {
        EngineKindDto::Postgres => {
            "Falta pg_dump/pg_restore. Instala el cliente de PostgreSQL y asegúrate de que está en el PATH."
        }
        EngineKindDto::Mysql | EngineKindDto::Mariadb => {
            "Falta mysqldump/mysql. Instala el cliente de MySQL o MariaDB y asegúrate de que está en el PATH."
        }
        EngineKindDto::Sqlite => {
            "Falta la herramienta de copia de SQLite. Instala sqlite3 o configura su ruta antes de reintentar."
        }
        _ => {
            "Falta la herramienta de copia del motor. Instálala y vuelve a intentarlo."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arka_db_contract::backup::BackupArtifactDto;

    fn artifact() -> BackupArtifactDto {
        BackupArtifactDto {
            path: "/backups/shop.sql".to_owned(),
            format: DumpFormatDto::Sql,
            bytes: 1_536,
            sha256: "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789".to_owned(),
            created_at_unix_ms: 1_700_000_000_000,
        }
    }

    fn job(state: JobStateDto) -> BackupJobDto {
        BackupJobDto {
            id: "job-1".to_owned(),
            kind: BackupJobKindDto::Dump,
            state,
            started_at_unix_ms: Some(1_700_000_000_000),
            duration_ms: Some(2_500),
            artifact: None,
            error: None,
        }
    }

    #[test]
    fn f_18_formats_are_specific_to_each_engine() {
        assert_eq!(
            formats_for(EngineKindDto::Postgres),
            vec![DumpFormatDto::Sql, DumpFormatDto::PostgresCustom]
        );
        assert_eq!(
            formats_for(EngineKindDto::Sqlite),
            vec![DumpFormatDto::Sql, DumpFormatDto::SqliteFile]
        );
        assert_eq!(formats_for(EngineKindDto::Mysql), vec![DumpFormatDto::Sql]);
        assert!(!supports_backup(EngineKindDto::Redis));
        assert!(!supports_backup(EngineKindDto::Influxdb));
        assert!(supports_backup(EngineKindDto::Mariadb));

        assert!(format_supported(
            EngineKindDto::Postgres,
            DumpFormatDto::PostgresCustom
        ));
        assert!(!format_supported(
            EngineKindDto::Mysql,
            DumpFormatDto::PostgresCustom
        ));
        assert_eq!(format_label(DumpFormatDto::Sql), "SQL plano");
        assert_eq!(format_extension(DumpFormatDto::PostgresCustom), "dump");
        assert_eq!(scope_label(DumpScopeDto::Tables), "Tablas");
        assert_eq!(
            content_label(DumpContentDto::SchemaAndData),
            "Esquema y datos"
        );
    }

    #[test]
    fn f_18_destination_validation_rejects_empty_and_directories() {
        assert!(validate_destination("   ").is_err());
        assert!(validate_destination("/tmp/").is_err());
        assert!(validate_destination("C:\\backups\\").is_err());
        assert!(validate_destination("linea\nruta.sql").is_err());
        assert!(validate_destination("copia.sql").is_ok());
        assert!(validate_destination("/var/backups/shop.sql").is_ok());
    }

    #[test]
    fn f_18_dump_validation_checks_scope_tables_and_overwrite() {
        let base = |scope, schema: &str, tables: &str| {
            validate_dump(
                EngineKindDto::Postgres,
                scope,
                schema,
                tables,
                DumpFormatDto::Sql,
                "copia.sql",
                false,
                false,
            )
        };

        assert_eq!(
            base(DumpScopeDto::Schema, "", ""),
            Err("Indica el esquema que se copiará.".to_owned())
        );
        assert!(base(DumpScopeDto::Schema, "public", "").is_ok());
        assert_eq!(
            base(DumpScopeDto::Tables, "", " , ; "),
            Err("Indica al menos una tabla.".to_owned())
        );
        assert!(base(DumpScopeDto::Tables, "", "orders, customers").is_ok());
        assert!(base(DumpScopeDto::Database, "", "").is_ok());

        assert_eq!(
            parse_tables("orders, customers;\nprofiles"),
            vec![
                "orders".to_owned(),
                "customers".to_owned(),
                "profiles".to_owned()
            ]
        );

        let unconfirmed = validate_dump(
            EngineKindDto::Postgres,
            DumpScopeDto::Database,
            "",
            "",
            DumpFormatDto::Sql,
            "copia.sql",
            true,
            false,
        );
        assert!(unconfirmed.is_err());
        assert!(validate_dump(
            EngineKindDto::Postgres,
            DumpScopeDto::Database,
            "",
            "",
            DumpFormatDto::Sql,
            "copia.sql",
            true,
            true,
        )
        .is_ok());
        assert!(validate_dump(
            EngineKindDto::Mysql,
            DumpScopeDto::Database,
            "",
            "",
            DumpFormatDto::PostgresCustom,
            "copia.sql",
            false,
            false,
        )
        .is_err());
    }

    #[test]
    fn f_18_restore_requires_typed_confirmation_for_read_only_connections() {
        assert!(validate_restore(
            EngineKindDto::Postgres,
            DumpFormatDto::Sql,
            "copia.sql",
            false,
            "Producción",
            "",
        )
        .is_ok());

        assert!(validate_restore(
            EngineKindDto::Postgres,
            DumpFormatDto::Sql,
            "copia.sql",
            true,
            "Producción",
            "produccion",
        )
        .is_err());
        assert!(validate_restore(
            EngineKindDto::Postgres,
            DumpFormatDto::Sql,
            "copia.sql",
            true,
            "Producción",
            " Producción ",
        )
        .is_ok());
        assert!(validate_restore(
            EngineKindDto::Postgres,
            DumpFormatDto::Sql,
            "",
            true,
            "Producción",
            "Producción",
        )
        .is_err());

        assert!(confirm_matches("shop", " shop "));
        assert!(!confirm_matches("shop", "otra"));
        assert!(!confirm_matches("   ", "   "));
    }

    #[test]
    fn f_18_bytes_timestamps_and_durations_are_human_readable() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(900), "900 B");
        assert_eq!(format_bytes(1_024), "1 KB");
        assert_eq!(format_bytes(1_536), "1,5 KB");
        assert_eq!(format_bytes(1_782_579), "1,7 MB");
        assert_eq!(format_bytes(2_576_980_378), "2,4 GB");

        assert_eq!(format_timestamp(0), "1970-01-01 00:00");
        assert_eq!(format_timestamp(1_700_000_000_000), "2023-11-14 22:13");
        assert_eq!(format_timestamp(-1_000), "1969-12-31 23:59");

        assert_eq!(format_duration(Some(500)), "500 ms");
        assert_eq!(format_duration(Some(2_500)), "2,5 s");
        assert_eq!(format_duration(Some(180_000)), "3 min");
        assert_eq!(format_duration(None), GAP);
    }

    #[test]
    fn f_18_file_names_are_slugged_with_a_timestamp_and_extension() {
        assert_eq!(slugify("Mi Base! 2024"), "mi-base-2024");
        assert_eq!(slugify("///"), "backup");
        assert_eq!(slugify("shop"), "shop");
        assert_eq!(
            default_file_name("Mi Base! 2024", DumpFormatDto::Sql, 1_700_000_000_000),
            "mi-base-2024-20231114-221320.sql"
        );
        assert_eq!(
            default_file_name("shop", DumpFormatDto::PostgresCustom, 0),
            "shop-19700101-000000.dump"
        );
        assert_eq!(
            default_file_name("shop", DumpFormatDto::SqliteFile, 0),
            "shop-19700101-000000.db"
        );
    }

    #[test]
    fn f_18_job_states_have_symbol_text_and_a_terminal_flag() {
        assert_eq!(job_state_label(JobStateDto::Queued), "En cola");
        assert_eq!(job_state_label(JobStateDto::Running), "En curso");
        assert_eq!(job_state_label(JobStateDto::Done), "Completado");
        assert_eq!(job_state_label(JobStateDto::Failed), "Falló");
        assert_eq!(job_state_label(JobStateDto::Cancelled), "Cancelado");

        assert_eq!(job_state_symbol(JobStateDto::Failed), "✕");
        assert_eq!(job_state_class(JobStateDto::Done), "backup-job--done");
        assert!(!job_is_terminal(JobStateDto::Queued));
        assert!(!job_is_terminal(JobStateDto::Running));
        assert!(job_is_terminal(JobStateDto::Done));
        assert!(job_is_terminal(JobStateDto::Failed));
        assert!(job_is_terminal(JobStateDto::Cancelled));
        assert_eq!(job_kind_label(BackupJobKindDto::Restore), "Restauración");
    }

    #[test]
    fn f_18_job_view_never_fakes_success() {
        let mut done = job(JobStateDto::Done);
        done.artifact = Some(artifact());
        let view = job_view(&done);
        assert_eq!(view.state_label, "Completado");
        assert!(view.terminal);
        assert!(view.detail.contains("/backups/shop.sql"));
        assert!(view.detail.contains("1,5 KB"));
        assert!(view.detail.contains("abcdef012345…"));

        let completed_without_artifact = job_view(&job(JobStateDto::Done));
        assert!(completed_without_artifact.detail.contains("sin artefacto"));

        let mut failed = job(JobStateDto::Failed);
        failed.error = Some("backup.tool-missing: pg_dump no encontrado".to_owned());
        let failed = job_view(&failed);
        assert_eq!(failed.state_label, "Falló");
        assert!(failed.detail.contains("pg_dump"));
        assert!(is_tool_missing("backup.tool-missing"));
        assert!(is_tool_missing("backup_tool_missing"));
        assert!(!is_tool_missing("backup.list"));
        assert!(tool_missing_help(EngineKindDto::Postgres).contains("pg_dump"));

        let running = job_view(&job(JobStateDto::Running));
        assert!(!running.terminal);
        assert_eq!(running.state_symbol, "●");
        assert_eq!(short_hash("abc"), "abc");
    }
}
