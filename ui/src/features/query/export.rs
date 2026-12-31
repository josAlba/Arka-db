// SPDX-License-Identifier: GPL-3.0-or-later

//! Exportación de resultados de consulta (F-16): CSV, JSON, NDJSON y `INSERT` SQL.
//!
//! El formato es lógica pura y se prueba sin DOM. La descarga vive en [`download`] y solo se
//! usa desde el panel. Una exportación nunca incluye credenciales: el resultado no las tiene.

use arka_db_contract::query::{CellValueDto, ColumnMetaDto};

use super::editor::SqlDialect;
use super::model::cell_text;
use super::sql_text::quote_identifier;
use crate::features::download::build_filename;

pub use crate::features::download::download;

/// Formatos de exportación de resultados admitidos por la barra del grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Csv,
    Json,
    Ndjson,
    SqlInsert,
}

impl ExportFormat {
    pub const ALL: [Self; 4] = [Self::Csv, Self::Json, Self::Ndjson, Self::SqlInsert];

    /// Etiqueta visible en el menú.
    pub fn label(self) -> &'static str {
        match self {
            Self::Csv => "CSV",
            Self::Json => "JSON",
            Self::Ndjson => "NDJSON",
            Self::SqlInsert => "SQL (INSERT)",
        }
    }

    /// Extensión del archivo, sin punto.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Json => "json",
            Self::Ndjson => "ndjson",
            Self::SqlInsert => "sql",
        }
    }

    /// Tipo MIME de la descarga.
    pub fn mime(self) -> &'static str {
        match self {
            Self::Csv => "text/csv;charset=utf-8",
            Self::Json => "application/json;charset=utf-8",
            Self::Ndjson => "application/x-ndjson;charset=utf-8",
            Self::SqlInsert => "application/sql;charset=utf-8",
        }
    }
}

/// Serializa las filas en el formato pedido.
///
/// `table` son los segmentos del nombre (`["esquema", "tabla"]`) y solo se usa en SQL, citado
/// según `dialect`; si viene vacío se cae a `query_result`. Las filas con menos
/// celdas que columnas se completan con `NULL` para que nunca se desalineen los campos.
pub fn export_rows(
    columns: &[ColumnMetaDto],
    rows: &[Vec<CellValueDto>],
    table: &[String],
    dialect: SqlDialect,
    format: ExportFormat,
) -> String {
    match format {
        ExportFormat::Csv => to_csv(columns, rows),
        ExportFormat::Json => to_json(columns, rows),
        ExportFormat::Ndjson => to_ndjson(columns, rows),
        ExportFormat::SqlInsert => to_sql_insert(columns, rows, table, dialect),
    }
}

/// Nombre estable de una exportación de resultados: `conexión-base-YYYYMMDD-HHMM.ext`.
pub fn default_filename(connection: &str, database: &str, format: ExportFormat) -> String {
    build_filename(&[connection, database], format.extension())
}

/// Nombre cuando se conoce la tabla: `conexión-base-tabla-YYYYMMDD-HHMM.ext`.
pub fn results_filename(
    connection: &str,
    database: &str,
    table: &str,
    format: ExportFormat,
) -> String {
    let table = table.trim();
    let table = if table.is_empty() {
        "query_result"
    } else {
        table
    };
    build_filename(&[connection, database, table], format.extension())
}

fn cell(row: &[CellValueDto], index: usize) -> &CellValueDto {
    static NULL: CellValueDto = CellValueDto::Null;
    row.get(index).unwrap_or(&NULL)
}

/* CSV ------------------------------------------------------------------- */

fn to_csv(columns: &[ColumnMetaDto], rows: &[Vec<CellValueDto>]) -> String {
    let mut out = String::new();
    push_csv_record(&mut out, columns.iter().map(|column| column.name.as_str()));
    for row in rows {
        let fields: Vec<String> = (0..columns.len())
            .map(|index| match cell(row, index) {
                // El vacío es lo que entienden las hojas de cálculo y los importadores.
                CellValueDto::Null => String::new(),
                value => cell_text(value),
            })
            .collect();
        push_csv_record(&mut out, fields.iter().map(String::as_str));
    }
    out
}

fn push_csv_record<'a>(out: &mut String, fields: impl Iterator<Item = &'a str>) {
    for (index, field) in fields.enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&csv_field(field));
    }
    out.push('\n');
}

/// Escapa un campo CSV: comillas dobles duplicadas y entrecomillado si hay separadores.
fn csv_field(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

/* JSON y NDJSON --------------------------------------------------------- */

fn to_json(columns: &[ColumnMetaDto], rows: &[Vec<CellValueDto>]) -> String {
    let objects = rows
        .iter()
        .map(|row| json_object(columns, row))
        .collect::<Vec<_>>();
    format!("[{}]", objects.join(","))
}

fn to_ndjson(columns: &[ColumnMetaDto], rows: &[Vec<CellValueDto>]) -> String {
    if rows.is_empty() || columns.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for row in rows {
        out.push_str(&json_object(columns, row));
        out.push('\n');
    }
    out
}

/// Objeto JSON con el orden de columnas del grid; se escribe a mano para respetarlo.
fn json_object(columns: &[ColumnMetaDto], row: &[CellValueDto]) -> String {
    let mut out = String::from("{");
    for (index, column) in columns.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&json_string(&column.name));
        out.push(':');
        out.push_str(&json_value(cell(row, index)));
    }
    out.push('}');
    out
}

fn json_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned())
}

/// Valor JSON. Decimales y fechas se emiten como cadena para no perder precisión; los bytes
/// ya viajan como hexadecimal desde el motor.
fn json_value(value: &CellValueDto) -> String {
    match value {
        CellValueDto::Null => "null".to_owned(),
        CellValueDto::Bool(value) => value.to_string(),
        CellValueDto::Int(value) => value.to_string(),
        // JSON no admite `NaN` ni `±∞`; se degradan a `null` en vez de producir un archivo inválido.
        CellValueDto::Float(value) if value.is_finite() => value.to_string(),
        CellValueDto::Float(_) => "null".to_owned(),
        CellValueDto::Decimal(value)
        | CellValueDto::Text(value)
        | CellValueDto::Bytes(value)
        | CellValueDto::Json(value)
        | CellValueDto::Date(value)
        | CellValueDto::Time(value)
        | CellValueDto::Timestamp(value) => json_string(value),
    }
}

/* SQL ------------------------------------------------------------------- */

fn to_sql_insert(
    columns: &[ColumnMetaDto],
    rows: &[Vec<CellValueDto>],
    table: &[String],
    dialect: SqlDialect,
) -> String {
    if columns.is_empty() || rows.is_empty() {
        return String::new();
    }
    let table = if table.is_empty() {
        quote_identifier("query_result", dialect)
    } else {
        table
            .iter()
            .map(|part| quote_identifier(part, dialect))
            .collect::<Vec<_>>()
            .join(".")
    };
    let names = columns
        .iter()
        .map(|column| quote_identifier(&column.name, dialect))
        .collect::<Vec<_>>()
        .join(", ");

    let mut out = String::new();
    for row in rows {
        let values = (0..columns.len())
            .map(|index| sql_literal(cell(row, index), dialect))
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str(&format!(
            "INSERT INTO {table} ({names}) VALUES ({values});\n"
        ));
    }
    out
}

fn sql_literal(value: &CellValueDto, dialect: SqlDialect) -> String {
    match value {
        CellValueDto::Null => "NULL".to_owned(),
        CellValueDto::Bool(true) => "TRUE".to_owned(),
        CellValueDto::Bool(false) => "FALSE".to_owned(),
        CellValueDto::Int(value) => value.to_string(),
        CellValueDto::Float(value) if value.is_finite() => value.to_string(),
        CellValueDto::Float(_) => "NULL".to_owned(),
        CellValueDto::Decimal(value) if is_number_literal(value) => value.clone(),
        CellValueDto::Decimal(value) | CellValueDto::Text(value) | CellValueDto::Json(value) => {
            sql_string(value, dialect)
        }
        CellValueDto::Bytes(value) => sql_bytes(value, dialect),
        CellValueDto::Date(value) | CellValueDto::Time(value) | CellValueDto::Timestamp(value) => {
            sql_string(value, dialect)
        }
    }
}

fn is_mysql(dialect: SqlDialect) -> bool {
    matches!(dialect, SqlDialect::MySql | SqlDialect::MariaDb)
}

/// Cadena SQL. En MySQL y MariaDB la barra invertida escapa: sin duplicarla se perdería.
fn sql_string(value: &str, dialect: SqlDialect) -> String {
    let value = value.replace('\'', "''");
    if is_mysql(dialect) {
        format!("'{}'", value.replace('\\', "\\\\"))
    } else {
        format!("'{value}'")
    }
}

/// Bytes como literal del motor (`X'…'`, o `'\x…'::bytea` en PostgreSQL, donde `X'…'` son bits).
///
/// Si el motor ya entregó hexadecimal (`0x…`, `\x…` o sin prefijo) se respeta; si no, se codifica.
fn sql_bytes(value: &str, dialect: SqlDialect) -> String {
    let digits = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("\\x"))
        .unwrap_or(value);
    let hex = if digits.len().is_multiple_of(2)
        && digits
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    {
        digits.to_ascii_lowercase()
    } else {
        value.bytes().map(|byte| format!("{byte:02x}")).collect()
    };
    if dialect == SqlDialect::Postgres {
        format!("'\\x{hex}'::bytea")
    } else {
        format!("X'{hex}'")
    }
}

/// Número decimal seguro para incrustar sin comillas (`-12.3400`, `+3`, `.5`).
fn is_number_literal(value: &str) -> bool {
    let mut seen_dot = false;
    let mut seen_digit = false;
    for (index, character) in value.chars().enumerate() {
        match character {
            '+' | '-' if index == 0 => {}
            '.' if !seen_dot => seen_dot = true,
            digit if digit.is_ascii_digit() => seen_digit = true,
            _ => return false,
        }
    }
    seen_digit
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(name: &str) -> ColumnMetaDto {
        ColumnMetaDto {
            name: name.to_owned(),
            data_type: "text".to_owned(),
            nullable: true,
        }
    }

    fn columns(names: &[&str]) -> Vec<ColumnMetaDto> {
        names.iter().map(|name| column(name)).collect()
    }

    #[test]
    fn f_16_csv_quotes_commas_quotes_and_newlines() {
        let columns = columns(&["id", "name", "note"]);
        let rows = vec![
            vec![
                CellValueDto::Int(1),
                CellValueDto::Text("a,b".to_owned()),
                CellValueDto::Null,
            ],
            vec![
                CellValueDto::Int(2),
                CellValueDto::Text("say \"hi\"".to_owned()),
                CellValueDto::Text("line1\nline2".to_owned()),
            ],
        ];

        assert_eq!(
            export_rows(
                &columns,
                &rows,
                &["orders".to_owned()],
                SqlDialect::Generic,
                ExportFormat::Csv
            ),
            "id,name,note\n1,\"a,b\",\n2,\"say \"\"hi\"\"\",\"line1\nline2\"\n",
        );
    }

    #[test]
    fn f_16_json_and_ndjson_keep_types_and_column_order() {
        let columns = columns(&["id", "ok", "price", "name"]);
        let rows = vec![
            vec![
                CellValueDto::Int(1),
                CellValueDto::Bool(true),
                CellValueDto::Decimal("12.50".to_owned()),
                CellValueDto::Text("a \"b\"\n".to_owned()),
            ],
            vec![
                CellValueDto::Null,
                CellValueDto::Bool(false),
                CellValueDto::Float(1.5),
                CellValueDto::Null,
            ],
        ];

        assert_eq!(
            export_rows(
                &columns,
                &rows,
                &["orders".to_owned()],
                SqlDialect::Generic,
                ExportFormat::Json
            ),
            "[{\"id\":1,\"ok\":true,\"price\":\"12.50\",\"name\":\"a \\\"b\\\"\\n\"},\
             {\"id\":null,\"ok\":false,\"price\":1.5,\"name\":null}]",
        );

        let ndjson = export_rows(
            &columns,
            &rows,
            &["orders".to_owned()],
            SqlDialect::Generic,
            ExportFormat::Ndjson,
        );
        let lines: Vec<&str> = ndjson.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("{\"id\":1,"));
        assert!(lines[1].starts_with("{\"id\":null,"));
        assert!(ndjson.ends_with('\n'));
    }

    #[test]
    fn f_16_sql_insert_quotes_identifiers_and_escapes_values() {
        let columns = columns(&["id", "na\"me", "note", "ok", "price", "payload", "raw"]);
        let rows = vec![
            vec![
                CellValueDto::Int(1),
                CellValueDto::Text("O'Brien".to_owned()),
                CellValueDto::Null,
                CellValueDto::Bool(true),
                CellValueDto::Decimal("12.3400".to_owned()),
                CellValueDto::Json("{\"a\":1}".to_owned()),
                CellValueDto::Bytes("deadbeef".to_owned()),
            ],
            vec![
                CellValueDto::Float(1.5),
                CellValueDto::Text("line1\nline2".to_owned()),
                CellValueDto::Text(String::new()),
                CellValueDto::Bool(false),
                CellValueDto::Decimal("10".to_owned()),
                CellValueDto::Bytes("hi".to_owned()),
                CellValueDto::Date("2026-12-08".to_owned()),
            ],
        ];

        let sql = export_rows(
            &columns,
            &rows,
            &["public".to_owned(), "orders".to_owned()],
            SqlDialect::Sqlite,
            ExportFormat::SqlInsert,
        );
        assert_eq!(
            sql.matches("INSERT INTO").count(),
            2,
            "una sentencia por fila"
        );
        assert!(
            sql.contains(
                "INSERT INTO \"public\".\"orders\" (\"id\", \"na\"\"me\", \"note\", \"ok\", \"price\", \"payload\", \"raw\") \
                 VALUES (1, 'O''Brien', NULL, TRUE, 12.3400, '{\"a\":1}', X'deadbeef');\n",
            ),
            "{sql}",
        );
        assert!(
            sql.contains("VALUES (1.5, 'line1\nline2', '', FALSE, 10, X'6869', '2026-12-08');\n",),
            "{sql}",
        );
    }

    #[test]
    fn f_16_empty_results_still_emit_headers_but_no_sql() {
        let columns = columns(&["id"]);
        assert_eq!(
            export_rows(
                &columns,
                &[],
                &["orders".to_owned()],
                SqlDialect::Generic,
                ExportFormat::Csv
            ),
            "id\n"
        );
        assert_eq!(
            export_rows(
                &columns,
                &[],
                &["orders".to_owned()],
                SqlDialect::Generic,
                ExportFormat::Json
            ),
            "[]"
        );
        assert_eq!(
            export_rows(
                &columns,
                &[],
                &["orders".to_owned()],
                SqlDialect::Generic,
                ExportFormat::Ndjson
            ),
            ""
        );
        assert_eq!(
            export_rows(
                &columns,
                &[],
                &["orders".to_owned()],
                SqlDialect::Generic,
                ExportFormat::SqlInsert
            ),
            ""
        );
    }

    #[test]
    fn f_16_default_filename_has_stable_shape_without_fixing_the_clock() {
        let name = default_filename("Mi Tienda", "shop", ExportFormat::Csv);
        assert!(name.starts_with("mi-tienda-shop-"), "{name}");
        assert!(name.ends_with(".csv"), "{name}");

        let stem = name.trim_end_matches(".csv");
        let stamp = &stem["mi-tienda-shop-".len()..];
        assert_eq!(stamp.len(), 13, "YYYYMMDD-HHMM: {stamp}");
        assert_eq!(&stamp[8..9], "-");
        assert!(stamp[..8]
            .chars()
            .all(|character| character.is_ascii_digit()));
        assert!(stamp[9..]
            .chars()
            .all(|character| character.is_ascii_digit()));

        let table = results_filename("Tienda", "shop", "orders", ExportFormat::SqlInsert);
        assert!(table.starts_with("tienda-shop-orders-"), "{table}");
        assert!(table.ends_with(".sql"), "{table}");

        // Sin tabla conocida se usa el nombre neutro.
        let fallback = results_filename("Tienda", "shop", "  ", ExportFormat::Json);
        assert!(
            fallback.starts_with("tienda-shop-query-result-"),
            "{fallback}"
        );
    }

    #[test]
    fn f_16_sql_literals_edge_cases() {
        assert_eq!(
            sql_literal(&CellValueDto::Float(f64::NAN), SqlDialect::Generic),
            "NULL"
        );
        assert_eq!(
            sql_literal(
                &CellValueDto::Decimal("-3.5".to_owned()),
                SqlDialect::Generic
            ),
            "-3.5"
        );
        assert_eq!(
            sql_literal(
                &CellValueDto::Decimal("no-num".to_owned()),
                SqlDialect::Generic
            ),
            "'no-num'"
        );
        assert_eq!(
            sql_literal(&CellValueDto::Bytes("".to_owned()), SqlDialect::Generic),
            "X''"
        );
        assert_eq!(
            sql_literal(&CellValueDto::Bytes("é".to_owned()), SqlDialect::Generic),
            "X'c3a9'"
        );
    }

    #[test]
    fn f_16_mysql_inserts_use_backticks_and_escape_backslashes() {
        let columns = columns(&["ruta", "raw"]);
        let rows = vec![vec![
            CellValueDto::Text("C:\\tmp\\it's".to_owned()),
            CellValueDto::Bytes("0xDEAD".to_owned()),
        ]];
        let table = ["shop".to_owned(), "files".to_owned()];
        let export =
            |dialect| export_rows(&columns, &rows, &table, dialect, ExportFormat::SqlInsert);
        assert_eq!(
            export(SqlDialect::MySql),
            "INSERT INTO `shop`.`files` (`ruta`, `raw`) VALUES ('C:\\\\tmp\\\\it''s', X'dead');\n"
        );
        assert_eq!(
            export(SqlDialect::Postgres),
            "INSERT INTO \"shop\".\"files\" (\"ruta\", \"raw\") VALUES ('C:\\tmp\\it''s', '\\xdead'::bytea);\n"
        );
    }
}
