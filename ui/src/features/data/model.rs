// SPDX-License-Identifier: GPL-3.0-or-later

//! Lógica pura del explorador de datos (F-08): paginación, orden, formato de celdas, borrador
//! por fila y mensajes de error. No conoce Tauri, la red, el DOM ni el motor.

use crate::features::data_type::{base_type, is_array};
use std::collections::BTreeMap;

use arka_db_contract::catalog::TableDto;
use arka_db_contract::connection::EnvironmentDto;
use arka_db_contract::data::{ColumnChangeDto, RowChangeDto};
use arka_db_contract::query::{CellValueDto, ColumnMetaDto};

use crate::i18n::{t, tf};

/// Filas por página del grid de datos. El dominio acota como máximo a 1000.
pub const PAGE_SIZE: u32 = 100;

/// Orden activo de una tabla.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sort {
    pub column: String,
    pub descending: bool,
}

impl Sort {
    pub fn new(column: impl Into<String>, descending: bool) -> Self {
        Self {
            column: column.into(),
            descending,
        }
    }
}

/// Clic en una cabecera: la misma columna alterna ascendente/descendente; otra columna empieza
/// ascendente. No hay tercer estado: el orden siempre está activo en el grid.
pub fn next_sort(current: Option<&Sort>, column: &str) -> Sort {
    match current {
        Some(sort) if sort.column == column => Sort {
            column: sort.column.clone(),
            descending: !sort.descending,
        },
        _ => Sort::new(column, false),
    }
}

/// Valor de `aria-sort` para la cabecera, o `"none"` si esa columna no ordena.
pub fn sort_aria(current: Option<&Sort>, column: &str) -> &'static str {
    match current {
        Some(sort) if sort.column == column && sort.descending => "descending",
        Some(sort) if sort.column == column => "ascending",
        _ => "none",
    }
}

/// Texto de la cabecera: nombre + dirección visible, nunca solo el color.
pub fn sort_label(current: Option<&Sort>, column: &str) -> String {
    match current {
        Some(sort) if sort.column == column && sort.descending => format!("{column} ↓"),
        Some(sort) if sort.column == column => format!("{column} ↑"),
        _ => column.to_owned(),
    }
}

/// Offset de la página anterior; `None` en la primera página.
pub fn previous_page_offset(offset: u32) -> Option<u32> {
    (offset > 0).then(|| offset.saturating_sub(PAGE_SIZE))
}

/// Total que se conoce de la tabla: el motor solo lo cuenta con la primera página, así que al
/// paginar se conserva el último.
pub fn known_total(previous: Option<u64>, incoming: Option<u64>) -> Option<u64> {
    incoming.or(previous)
}

/// Resumen legible del rango visible y, si se conoce, del total.
pub fn page_summary(offset: u32, rows: usize, total: Option<u64>) -> String {
    if rows == 0 {
        return t("data.page.no_rows").to_owned();
    }
    let start = u64::from(offset) + 1;
    let end = u64::from(offset) + rows as u64;
    match total {
        Some(total) if total > 0 => tf(
            "data.page.range_total",
            &[
                ("start", &format_count(start)),
                ("end", &format_count(end)),
                ("total", &format_count(total)),
            ],
        ),
        _ => tf(
            "data.page.range",
            &[("start", &format_count(start)), ("end", &format_count(end))],
        ),
    }
}

/// Texto del resultado de `data.apply`, con singular y plural correctos.
pub fn result_label(affected: u64) -> String {
    if affected == 1 {
        t("data.result.one").to_owned()
    } else {
        tf("data.result.many", &[("count", &format_count(affected))])
    }
}

/// Miles con punto en español y con coma en inglés.
pub fn format_count(value: u64) -> String {
    let separator = match crate::i18n::language() {
        crate::i18n::Language::Es => '.',
        crate::i18n::Language::En => ',',
    };
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(character);
    }
    out
}

/// Tipo de editor de una celda, derivado del tipo de columna del catálogo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellKind {
    Text,
    Integer,
    Decimal,
    Boolean,
    Json,
    Date,
    Time,
    Timestamp,
    Bytes,
}

impl CellKind {
    /// `true` si el editor debería pedir un teclado numérico.
    pub fn numeric(self) -> bool {
        matches!(self, Self::Integer | Self::Decimal)
    }

    /// Pista breve del tipo de entrada para el editor en línea.
    pub fn hint(self) -> &'static str {
        match self {
            Self::Text => t("data.kind.text"),
            Self::Integer => t("data.kind.integer"),
            Self::Decimal => t("data.kind.decimal"),
            Self::Boolean => t("data.kind.boolean"),
            Self::Json => "JSON",
            Self::Date => t("data.kind.date"),
            Self::Time => t("data.kind.time"),
            Self::Timestamp => t("data.kind.timestamp"),
            Self::Bytes => t("data.kind.bytes"),
        }
    }
}

/// Clasifica un tipo de motor (`INTEGER`, `numeric(10,2)`, `timestamp with time zone`…) en el
/// editor adecuado. Lo desconocido cae a texto: nunca se bloquea una edición válida.
pub fn cell_kind(data_type: &str) -> CellKind {
    if is_array(data_type) {
        return CellKind::Text;
    }
    let tokens: Vec<String> = base_type(data_type)
        .split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_owned)
        .collect();

    let has = |candidates: &[&str]| {
        tokens
            .iter()
            .any(|token| candidates.contains(&token.as_str()))
    };

    if has(&["bool", "boolean"]) {
        CellKind::Boolean
    } else if has(&["json", "jsonb"]) {
        CellKind::Json
    } else if has(&[
        "bytea",
        "blob",
        "tinyblob",
        "mediumblob",
        "longblob",
        "binary",
        "varbinary",
        "image",
    ]) {
        CellKind::Bytes
    } else if has(&["timestamp", "timestamptz", "datetime"]) {
        CellKind::Timestamp
    } else if has(&["time", "timetz"]) {
        CellKind::Time
    } else if has(&["date"]) {
        CellKind::Date
    } else if has(&[
        "int",
        "integer",
        "smallint",
        "bigint",
        "int2",
        "int4",
        "int8",
        "tinyint",
        "mediumint",
        "serial",
        "smallserial",
        "bigserial",
    ]) {
        CellKind::Integer
    } else if has(&[
        "numeric", "decimal", "real", "double", "float", "float4", "float8", "money", "number",
    ]) {
        CellKind::Decimal
    } else {
        CellKind::Text
    }
}

/// Editor de una celda concreta: el valor recibido desempata cuando el tipo no basta (un `BIT` o un
/// `tinyint(1)` de MySQL puede llegar como entero o como booleano).
pub fn editor_kind(data_type: &str, original: &CellValueDto) -> CellKind {
    match (cell_kind(data_type), original) {
        (CellKind::Text | CellKind::Boolean, CellValueDto::Int(_)) => CellKind::Integer,
        (CellKind::Integer | CellKind::Text, CellValueDto::Bool(_)) => CellKind::Boolean,
        (kind, _) => kind,
    }
}

/// Convierte el texto del editor en el valor tipado que viaja al backend.
///
/// El `NULL` no se deduce de una cadena: la UI lo pide con un control explícito y este
/// conversor solo parsea valores no nulos.
pub fn parse_cell_input(kind: CellKind, text: &str) -> Result<CellValueDto, &'static str> {
    let trimmed = text.trim();
    match kind {
        CellKind::Text => Ok(CellValueDto::Text(text.to_owned())),
        CellKind::Integer => trimmed
            .parse::<i64>()
            .map(CellValueDto::Int)
            .map_err(|_| t("data.invalid.integer")),
        CellKind::Decimal => {
            if trimmed.is_empty() {
                return Err(t("data.invalid.number_empty"));
            }
            match trimmed.parse::<f64>() {
                Ok(number) if number.is_finite() => Ok(CellValueDto::Decimal(trimmed.to_owned())),
                _ => Err(t("data.invalid.decimal")),
            }
        }
        CellKind::Boolean => match trimmed.to_ascii_lowercase().as_str() {
            // i18n-ignore: se aceptan ambos idiomas al teclear un booleano.
            "true" | "t" | "1" | "si" | "sí" | "yes" | "y" => Ok(CellValueDto::Bool(true)), // i18n-ignore
            "false" | "f" | "0" | "no" | "n" => Ok(CellValueDto::Bool(false)),
            _ => Err(t("data.invalid.boolean")),
        },
        CellKind::Json => {
            if trimmed.is_empty() {
                return Err(t("data.invalid.json_empty"));
            }
            serde_json::from_str::<serde_json::Value>(trimmed)
                .map(|_| CellValueDto::Json(trimmed.to_owned()))
                .map_err(|_| t("data.invalid.json"))
        }
        CellKind::Date => non_empty(trimmed)
            .map(|value| CellValueDto::Date(value.to_owned()))
            .ok_or(t("data.invalid.date_empty")),
        CellKind::Time => non_empty(trimmed)
            .map(|value| CellValueDto::Time(value.to_owned()))
            .ok_or(t("data.invalid.time_empty")),
        CellKind::Timestamp => non_empty(trimmed)
            .map(|value| CellValueDto::Timestamp(value.to_owned()))
            .ok_or(t("data.invalid.timestamp_empty")),
        CellKind::Bytes => non_empty(trimmed)
            .map(|value| CellValueDto::Bytes(value.to_owned()))
            .ok_or(t("data.invalid.bytes_empty")),
    }
}

fn non_empty(text: &str) -> Option<&str> {
    (!text.is_empty()).then_some(text)
}

/// Texto que se coloca en el editor al empezar a editar. `NULL` deja el campo vacío.
pub fn input_text(value: &CellValueDto) -> String {
    match value {
        CellValueDto::Null => String::new(),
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

/// Texto visible de una celda: `NULL` se muestra explícito.
pub fn cell_text(value: &CellValueDto) -> String {
    match value {
        CellValueDto::Null => "NULL".to_owned(),
        other => input_text(other),
    }
}

/// Clase de tono de una celda. El texto de `NULL` acompaña siempre al color.
pub fn cell_tone(value: &CellValueDto) -> &'static str {
    match value {
        CellValueDto::Null => "is-null",
        CellValueDto::Bool(_) => "is-bool",
        CellValueDto::Int(_) | CellValueDto::Float(_) | CellValueDto::Decimal(_) => "is-number",
        CellValueDto::Bytes(_) => "is-bytes",
        CellValueDto::Json(_) => "is-json",
        CellValueDto::Date(_) | CellValueDto::Time(_) | CellValueDto::Timestamp(_) => "is-date",
        CellValueDto::Text(_) => "is-text",
    }
}

/// Columnas de la clave primaria. Usa `TableDto::primary_key` y, si viene vacío, las columnas
/// marcadas como PK para tolerar catálogos que solo rellenan una de las dos formas.
pub fn primary_key(table: &TableDto) -> Vec<String> {
    if !table.primary_key.is_empty() {
        return table.primary_key.clone();
    }
    table
        .columns
        .iter()
        .filter(|column| column.is_primary_key)
        .map(|column| column.name.clone())
        .collect()
}

/// Qué puede hacer la persona con la tabla, sin depender del color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Editability {
    Writable,
    ReadOnly,
    NoPrimaryKey,
}

impl Editability {
    pub fn editable(self) -> bool {
        self == Self::Writable
    }

    /// Explicación visible cuando la edición no está disponible.
    pub fn explanation(self) -> Option<&'static str> {
        match self {
            Self::Writable => None,
            Self::ReadOnly => Some(t("data.editability.read_only")),
            Self::NoPrimaryKey => Some(t("data.editability.no_pk")),
        }
    }
}

/// La conexión solo lectura manda: aunque haya PK, no se edita.
pub fn editability(read_only: bool, primary_key: &[String]) -> Editability {
    if read_only {
        Editability::ReadOnly
    } else if primary_key.is_empty() {
        Editability::NoPrimaryKey
    } else {
        Editability::Writable
    }
}

/// Producción exige el nombre exacto de la conexión en `confirmTyped`.
pub fn confirmation_required(environment: EnvironmentDto) -> bool {
    matches!(environment, EnvironmentDto::Prod)
}

/// Compara la confirmación tipada. El valor se recorta al enviarlo, igual que aquí.
pub fn confirmation_satisfied(production: bool, name: &str, typed: &str) -> bool {
    !production || typed.trim() == name
}

/// Error del portapapeles de datos, ya con código estable y mensaje del motor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataIssue {
    pub code: String,
    pub message: String,
}

impl DataIssue {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    /// Título corto para el estado de error; el mensaje del backend va aparte.
    pub fn title(&self) -> &'static str {
        let code = self.code.as_str();
        if code.starts_with("data.invalid") {
            return t("data.issue.invalid");
        }
        match code {
            "data.read-only" => t("sidebar.read_only"),
            "data.confirmation-required" => t("data.issue.confirmation"),
            "data.no-primary-key" | "data.primary-key-required" => t("data.issue.pk_required"),
            "data.no-changes" => t("migration.no_changes"),
            "data.duplicate-column" => t("data.issue.duplicate_column"),
            "data.execution-failed" => t("data.issue.execution_failed"),
            "data.conflict" => t("data.issue.conflict"),
            "ipc.not-tauri" => t("data.issue.not_tauri"),
            _ => t("data.issue.unknown"),
        }
    }

    /// Explicación accionable; añade el mensaje del motor cuando aporta detalle.
    pub fn explanation(&self) -> String {
        let hint = match self.code.as_str() {
            "data.read-only" => Some(t("data.hint.read_only")),
            "data.confirmation-required" => Some(t("data.hint.confirmation")),
            "data.no-primary-key" | "data.primary-key-required" => Some(t("data.hint.pk")),
            "data.no-changes" => Some(t("data.hint.no_changes")),
            "data.conflict" => Some(t("data.hint.conflict")),
            "data.execution-failed" => Some(t("data.hint.execution_failed")),
            "ipc.not-tauri" => Some(t("data.hint.not_tauri")),
            _ => None,
        };
        let message = self.message.trim();
        match (hint, message.is_empty()) {
            (Some(hint), true) => hint.to_owned(),
            (Some(hint), false) => format!("{hint} {message}"),
            (None, false) => message.to_owned(),
            (None, true) => t("data.hint.generic").to_owned(),
        }
    }
}

/// Error al construir o modificar un borrador. Nunca se envía al backend: se explica en la UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftError {
    UnknownColumn,
    UnknownRow,
    NoPrimaryKey,
    NullPrimaryKey,
    PrimaryKeyColumn,
}

impl DraftError {
    pub fn message(self) -> &'static str {
        match self {
            Self::UnknownColumn => t("data.draft.unknown_column"),
            Self::UnknownRow => t("data.draft.unknown_row"),
            Self::NoPrimaryKey => t("data.draft.no_pk"),
            Self::NullPrimaryKey => t("data.draft.null_pk"),
            Self::PrimaryKeyColumn => t("data.draft.pk_column"),
        }
    }
}

/// Borrador de una fila: PK original y columnas modificadas. `changes` vacío es un borrado.
///
/// `expected` lleva los valores originales de las columnas editadas y de la columna de versión
/// (`version`, `updated_at`…) si existe: el motor los pone en el `WHERE` y devuelve
/// `data.conflict` si otra persona cambió la fila (F-08.4, #67).
#[derive(Debug, Clone, PartialEq)]
pub struct RowDraft {
    pub row: usize,
    pub primary_key: Vec<ColumnChangeDto>,
    pub changes: Vec<ColumnChangeDto>,
    pub expected: Vec<ColumnChangeDto>,
}

impl RowDraft {
    pub fn is_delete(&self) -> bool {
        self.changes.is_empty()
    }

    pub fn to_dto(&self) -> RowChangeDto {
        RowChangeDto {
            primary_key: self.primary_key.clone(),
            changes: self.changes.clone(),
            expected: self.expected.clone(),
        }
    }
}

/// Columnas que suelen versionar una fila; si existen, su valor original también se protege.
const VERSION_COLUMNS: &[&str] = &[
    "version",
    "row_version",
    "rowversion",
    "lock_version",
    "updated_at",
    "modified_at",
    "last_modified",
];

/// Valores originales para la concurrencia optimista: las columnas editadas (en orden) y las de
/// versión, sin repetir columnas ni incluir la PK, que ya va en el `WHERE`.
fn expected_values(
    columns: &[ColumnMetaDto],
    values: &[CellValueDto],
    primary_key: &[String],
    changes: &[ColumnChangeDto],
) -> Vec<ColumnChangeDto> {
    let changed = changes.iter().map(|change| change.column.as_str());
    let versions = columns
        .iter()
        .map(|column| column.name.as_str())
        .filter(|name| {
            VERSION_COLUMNS
                .iter()
                .any(|version| name.eq_ignore_ascii_case(version))
        });
    let mut expected: Vec<ColumnChangeDto> = Vec::new();
    for name in changed.chain(versions) {
        if primary_key.iter().any(|key| key == name)
            || expected.iter().any(|existing| existing.column == name)
        {
            continue;
        }
        let Some(index) = columns.iter().position(|column| column.name == name) else {
            continue;
        };
        if let Some(value) = values.get(index) {
            expected.push(ColumnChangeDto {
                column: name.to_owned(),
                value: value.clone(),
            });
        }
    }
    expected
}

/// Borrador acumulado por índice de fila visible. Se vacía al cambiar de tabla.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Draft {
    rows: BTreeMap<usize, RowDraft>,
}

impl Draft {
    /// Añade o reemplaza un cambio de celda. Volver al valor original retira el cambio.
    #[allow(clippy::too_many_arguments)]
    pub fn set_cell(
        &mut self,
        row: usize,
        columns: &[ColumnMetaDto],
        values: &[CellValueDto],
        primary_key: &[String],
        column: &str,
        value: CellValueDto,
    ) -> Result<(), DraftError> {
        let index = columns
            .iter()
            .position(|candidate| candidate.name == column)
            .ok_or(DraftError::UnknownColumn)?;
        if primary_key.iter().any(|key| key == column) {
            return Err(DraftError::PrimaryKeyColumn);
        }
        let original = values.get(index).ok_or(DraftError::UnknownRow)?.clone();
        let key = self.key_changes(columns, values, primary_key)?;

        let mut changes = self
            .rows
            .get(&row)
            .map(|draft| draft.changes.clone())
            .unwrap_or_default();
        if value == original {
            changes.retain(|change| change.column != column);
        } else if let Some(existing) = changes.iter_mut().find(|change| change.column == column) {
            existing.value = value;
        } else {
            changes.push(ColumnChangeDto {
                column: column.to_owned(),
                value,
            });
        }

        if changes.is_empty() {
            self.rows.remove(&row);
        } else {
            let expected = expected_values(columns, values, primary_key, &changes);
            self.rows.insert(
                row,
                RowDraft {
                    row,
                    primary_key: key,
                    changes,
                    expected,
                },
            );
        }
        Ok(())
    }

    /// Marca una fila para borrar. Sustituye cualquier edición pendiente de esa fila.
    pub fn delete(
        &mut self,
        row: usize,
        columns: &[ColumnMetaDto],
        values: &[CellValueDto],
        primary_key: &[String],
    ) -> Result<(), DraftError> {
        let key = self.key_changes(columns, values, primary_key)?;
        let expected = expected_values(columns, values, primary_key, &[]);
        self.rows.insert(
            row,
            RowDraft {
                row,
                primary_key: key,
                changes: Vec::new(),
                expected,
            },
        );
        Ok(())
    }

    fn key_changes(
        &self,
        columns: &[ColumnMetaDto],
        values: &[CellValueDto],
        primary_key: &[String],
    ) -> Result<Vec<ColumnChangeDto>, DraftError> {
        if primary_key.is_empty() {
            return Err(DraftError::NoPrimaryKey);
        }
        primary_key
            .iter()
            .map(|column| {
                let index = columns
                    .iter()
                    .position(|candidate| &candidate.name == column)
                    .ok_or(DraftError::UnknownColumn)?;
                let value = values.get(index).ok_or(DraftError::UnknownRow)?;
                if matches!(value, CellValueDto::Null) {
                    return Err(DraftError::NullPrimaryKey);
                }
                Ok(ColumnChangeDto {
                    column: column.clone(),
                    value: value.clone(),
                })
            })
            .collect()
    }

    pub fn remove_row(&mut self, row: usize) {
        self.rows.remove(&row);
    }

    pub fn clear(&mut self) {
        self.rows.clear();
    }

    pub fn row(&self, row: usize) -> Option<&RowDraft> {
        self.rows.get(&row)
    }

    pub fn contains(&self, row: usize) -> bool {
        self.rows.contains_key(&row)
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Filas en el orden visible para enviarlas a `data.apply`.
    pub fn changes(&self) -> Vec<RowChangeDto> {
        self.rows.values().map(RowDraft::to_dto).collect()
    }

    /// Resumen para la barra de acciones: no es SQL, solo intención.
    pub fn summary(&self) -> DraftSummary {
        let deletes = self.rows.values().filter(|draft| draft.is_delete()).count();
        let updates = self.rows.len() - deletes;
        DraftSummary { updates, deletes }
    }
}

/// Cuántas filas se actualizan y cuántas se borran en el borrador.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DraftSummary {
    pub updates: usize,
    pub deletes: usize,
}

impl DraftSummary {
    pub fn total(self) -> usize {
        self.updates + self.deletes
    }

    pub fn is_empty(self) -> bool {
        self.total() == 0
    }

    pub fn label(self) -> String {
        if self.is_empty() {
            return t("data.draft.none").to_owned();
        }
        let mut parts = Vec::new();
        if self.updates > 0 {
            parts.push(plural(
                self.updates,
                "data.draft.update_one",
                "data.draft.update_many",
            ));
        }
        if self.deletes > 0 {
            parts.push(plural(
                self.deletes,
                "data.draft.delete_one",
                "data.draft.delete_many",
            ));
        }
        parts.join(" · ")
    }
}

fn plural(count: usize, singular: &'static str, plural: &'static str) -> String {
    let key = if count == 1 { singular } else { plural };
    tf(key, &[("count", &count.to_string())])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::fixtures::table as fixture_table;

    fn columns(names: &[(&str, &str)]) -> Vec<ColumnMetaDto> {
        names
            .iter()
            .map(|(name, data_type)| ColumnMetaDto {
                name: (*name).to_owned(),
                data_type: (*data_type).to_owned(),
                nullable: true,
            })
            .collect()
    }

    fn values() -> Vec<CellValueDto> {
        vec![
            CellValueDto::Int(7),
            CellValueDto::Text("Ana".to_owned()),
            CellValueDto::Null,
        ]
    }

    fn pk() -> Vec<String> {
        vec!["id".to_owned()]
    }

    #[test]
    fn f_08_3_types_with_arguments_pick_the_editor_of_their_base() {
        assert_eq!(cell_kind("varchar(50)"), CellKind::Text);
        assert_eq!(cell_kind("numeric(10,2)"), CellKind::Decimal);
        assert_eq!(cell_kind("int unsigned"), CellKind::Integer);
        assert_eq!(cell_kind("integer[]"), CellKind::Text);
        assert_eq!(cell_kind("enum('date','int')"), CellKind::Text);
        assert_eq!(cell_kind("longblob"), CellKind::Bytes);
        assert_eq!(
            editor_kind("bit(1)", &CellValueDto::Int(1)),
            CellKind::Integer
        );
        assert_eq!(
            editor_kind("tinyint(1)", &CellValueDto::Bool(true)),
            CellKind::Boolean
        );
        assert_eq!(
            editor_kind("tinyint(1)", &CellValueDto::Int(1)),
            CellKind::Integer
        );
    }

    #[test]
    fn f_08_1_paging_keeps_the_last_known_total() {
        assert_eq!(known_total(Some(500), None), Some(500));
        assert_eq!(known_total(Some(500), Some(498)), Some(498));
        assert_eq!(known_total(None, None), None);
    }

    #[test]
    fn f_08_1_sorting_toggles_the_same_column_and_starts_ascending() {
        let name = next_sort(None, "name");
        assert_eq!(name, Sort::new("name", false));

        let descending = next_sort(Some(&name), "name");
        assert!(descending.descending);
        assert_eq!(sort_aria(Some(&descending), "name"), "descending");
        assert_eq!(sort_label(Some(&descending), "name"), "name ↓");

        let ascending = next_sort(Some(&descending), "name");
        assert!(!ascending.descending);
        assert_eq!(sort_aria(Some(&ascending), "name"), "ascending");

        let other = next_sort(Some(&ascending), "email");
        assert_eq!(other, Sort::new("email", false));
        assert_eq!(sort_aria(Some(&ascending), "email"), "none");
    }

    #[test]
    fn f_08_1_pagination_walks_pages_and_summarizes_the_range() {
        assert_eq!(previous_page_offset(0), None);
        assert_eq!(previous_page_offset(PAGE_SIZE), Some(0));
        assert_eq!(previous_page_offset(PAGE_SIZE * 3), Some(PAGE_SIZE * 2));

        assert_eq!(page_summary(0, 0, Some(0)), "Sin filas");
        assert_eq!(page_summary(0, 100, None), "Filas 1–100");
        assert_eq!(page_summary(200, 35, Some(1_234)), "Filas 201–235 de 1.234");
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(1_234_567), "1.234.567");
    }

    #[test]
    fn f_08_2_result_label_reports_the_affected_rows() {
        assert_eq!(result_label(0), "0 filas afectadas");
        assert_eq!(result_label(1), "1 fila afectada");
        assert_eq!(result_label(2), "2 filas afectadas");
        assert_eq!(result_label(1_234), "1.234 filas afectadas");
    }

    #[test]
    fn f_08_2_cell_kind_maps_engine_types_to_editors() {
        assert_eq!(cell_kind("INTEGER"), CellKind::Integer);
        assert_eq!(cell_kind("bigint"), CellKind::Integer);
        assert_eq!(cell_kind("numeric(10,2)"), CellKind::Decimal);
        assert_eq!(cell_kind("double precision"), CellKind::Decimal);
        assert_eq!(cell_kind("BOOLEAN"), CellKind::Boolean);
        assert_eq!(cell_kind("jsonb"), CellKind::Json);
        assert_eq!(cell_kind("bytea"), CellKind::Bytes);
        assert_eq!(cell_kind("date"), CellKind::Date);
        assert_eq!(cell_kind("time with time zone"), CellKind::Time);
        assert_eq!(cell_kind("timestamp with time zone"), CellKind::Timestamp);
        // Tipos que contienen «int» como subcadena no se confunden con enteros.
        assert_eq!(cell_kind("interval"), CellKind::Text);
        assert_eq!(cell_kind("point"), CellKind::Text);
        assert_eq!(cell_kind("character varying(40)"), CellKind::Text);
        assert!(CellKind::Integer.numeric());
        assert!(!CellKind::Text.numeric());
    }

    #[test]
    fn f_08_2_parse_cell_input_keeps_types_and_rejects_invalid_values() {
        assert_eq!(
            parse_cell_input(CellKind::Integer, " 42 "),
            Ok(CellValueDto::Int(42))
        );
        assert!(parse_cell_input(CellKind::Integer, "4.2").is_err());
        assert_eq!(
            parse_cell_input(CellKind::Decimal, "12.3400"),
            Ok(CellValueDto::Decimal("12.3400".to_owned()))
        );
        assert!(parse_cell_input(CellKind::Decimal, "no").is_err());
        assert_eq!(
            parse_cell_input(CellKind::Boolean, "Sí"),
            Ok(CellValueDto::Bool(true))
        );
        assert_eq!(
            parse_cell_input(CellKind::Boolean, "0"),
            Ok(CellValueDto::Bool(false))
        );
        assert_eq!(
            parse_cell_input(CellKind::Json, " {\"a\": 1} "),
            Ok(CellValueDto::Json("{\"a\": 1}".to_owned()))
        );
        assert!(parse_cell_input(CellKind::Json, "{").is_err());
        assert_eq!(
            parse_cell_input(CellKind::Date, "2026-12-09"),
            Ok(CellValueDto::Date("2026-12-09".to_owned()))
        );
        assert_eq!(
            parse_cell_input(CellKind::Timestamp, "2026-12-09T10:30:00Z"),
            Ok(CellValueDto::Timestamp("2026-12-09T10:30:00Z".to_owned()))
        );
        assert_eq!(
            parse_cell_input(CellKind::Bytes, "deadbeef"),
            Ok(CellValueDto::Bytes("deadbeef".to_owned()))
        );
        // El texto conserva espacios; los tipos no textuales no aceptan vacío.
        assert_eq!(
            parse_cell_input(CellKind::Text, "  Ana  "),
            Ok(CellValueDto::Text("  Ana  ".to_owned()))
        );
        assert!(parse_cell_input(CellKind::Date, "   ").is_err());
    }

    #[test]
    fn f_08_2_cell_text_and_tone_make_null_and_types_explicit() {
        assert_eq!(cell_text(&CellValueDto::Null), "NULL");
        assert_eq!(input_text(&CellValueDto::Null), "");
        assert_eq!(cell_text(&CellValueDto::Int(7)), "7");
        assert_eq!(cell_text(&CellValueDto::Bool(true)), "true");
        assert_eq!(cell_tone(&CellValueDto::Null), "is-null");
        assert_eq!(cell_tone(&CellValueDto::Int(7)), "is-number");
        assert_eq!(cell_tone(&CellValueDto::Text("x".to_owned())), "is-text");
        assert_eq!(cell_tone(&CellValueDto::Json("{}".to_owned())), "is-json");
    }

    #[test]
    fn f_08_3_primary_key_prefers_the_explicit_list_and_falls_back_to_columns() {
        let explicit = fixture_table("t", &["id", "name"], &["id"], &[]);
        assert_eq!(primary_key(&explicit), ["id"]);

        let mut fallback = fixture_table("t", &["a", "b"], &[], &[]);
        if let Some(column) = fallback.columns.get_mut(1) {
            column.is_primary_key = true;
        }
        assert_eq!(primary_key(&fallback), ["b"]);
    }

    #[test]
    fn f_08_2_editability_prioritizes_read_only_and_explains_no_pk() {
        assert_eq!(editability(true, &pk()), Editability::ReadOnly);
        assert_eq!(editability(false, &[]), Editability::NoPrimaryKey);
        assert_eq!(editability(false, &pk()), Editability::Writable);
        assert!(Editability::Writable.editable());
        assert!(Editability::ReadOnly.explanation().is_some());
        assert!(Editability::NoPrimaryKey.explanation().is_some());
    }

    #[test]
    fn f_08_4_production_requires_the_exact_connection_name() {
        assert!(!confirmation_required(EnvironmentDto::Dev));
        assert!(confirmation_required(EnvironmentDto::Prod));
        assert!(confirmation_satisfied(false, "Tienda", ""));
        assert!(!confirmation_satisfied(true, "Tienda", ""));
        assert!(!confirmation_satisfied(true, "Tienda", "tienda"));
        assert!(confirmation_satisfied(true, "Tienda", " Tienda "));
    }

    #[test]
    fn f_08_2_draft_keeps_the_original_pk_and_only_real_changes() {
        let columns = columns(&[("id", "INTEGER"), ("name", "TEXT"), ("email", "TEXT")]);
        let mut draft = Draft::default();

        draft
            .set_cell(
                0,
                &columns,
                &values(),
                &pk(),
                "name",
                CellValueDto::Text("Bea".to_owned()),
            )
            .expect("cambio");
        assert_eq!(draft.len(), 1);
        let row = draft.row(0).expect("fila");
        assert_eq!(
            row.primary_key,
            pk().into_iter()
                .map(|column| ColumnChangeDto {
                    column,
                    value: CellValueDto::Int(7)
                })
                .collect::<Vec<_>>()
        );
        assert_eq!(row.changes[0].column, "name");

        // Volver al valor original retira el borrador por completo.
        draft
            .set_cell(
                0,
                &columns,
                &values(),
                &pk(),
                "name",
                CellValueDto::Text("Ana".to_owned()),
            )
            .expect("vuelta");
        assert!(draft.is_empty());
    }

    #[test]
    fn f_08_4_issue_67_drafts_send_the_original_values_and_the_version_column() {
        let columns = columns(&[
            ("id", "INTEGER"),
            ("name", "TEXT"),
            ("email", "TEXT"),
            ("updated_at", "TIMESTAMP"),
        ]);
        let mut row = values();
        row.push(CellValueDto::Timestamp("2026-01-01 10:00:00".to_owned()));
        let mut draft = Draft::default();

        draft
            .set_cell(
                0,
                &columns,
                &row,
                &pk(),
                "email",
                CellValueDto::Text("ana@example.com".to_owned()),
            )
            .expect("cambio");
        let dto = &draft.changes()[0];
        let expected: Vec<_> = dto
            .expected
            .iter()
            .map(|change| (change.column.as_str(), change.value.clone()))
            .collect();
        assert_eq!(
            expected,
            vec![
                ("email", CellValueDto::Null),
                (
                    "updated_at",
                    CellValueDto::Timestamp("2026-01-01 10:00:00".to_owned())
                ),
            ],
            "el original (aunque sea NULL) y la versión protegen contra lost updates"
        );

        draft.delete(0, &columns, &row, &pk()).expect("borrado");
        let dto = &draft.changes()[0];
        assert_eq!(dto.expected.len(), 1);
        assert_eq!(dto.expected[0].column, "updated_at");
    }

    #[test]
    fn f_08_4_issue_67_conflicts_are_explained() {
        let conflict = DataIssue::new("data.conflict", "");
        assert_eq!(conflict.title(), "Conflicto de edición");
        assert!(conflict.explanation().contains("Recarga"));
    }

    #[test]
    fn f_08_2_draft_rejects_pk_edits_unknown_columns_and_missing_pk() {
        let columns = columns(&[("id", "INTEGER"), ("name", "TEXT")]);
        let mut draft = Draft::default();

        assert_eq!(
            draft.set_cell(0, &columns, &values(), &pk(), "id", CellValueDto::Int(8)),
            Err(DraftError::PrimaryKeyColumn)
        );
        assert_eq!(
            draft.set_cell(
                0,
                &columns,
                &values(),
                &pk(),
                "nope",
                CellValueDto::Text("x".to_owned())
            ),
            Err(DraftError::UnknownColumn)
        );
        assert_eq!(
            draft.set_cell(
                0,
                &columns,
                &values(),
                &[],
                "name",
                CellValueDto::Text("x".to_owned())
            ),
            Err(DraftError::NoPrimaryKey)
        );
    }

    #[test]
    fn f_08_3_delete_uses_the_pk_and_reports_the_summary() {
        let columns = columns(&[("id", "INTEGER"), ("name", "TEXT"), ("email", "TEXT")]);
        let mut draft = Draft::default();

        draft
            .delete(3, &columns, &values(), &pk())
            .expect("borrado");
        draft
            .set_cell(
                5,
                &columns,
                &values(),
                &pk(),
                "name",
                CellValueDto::Text("Bea".to_owned()),
            )
            .expect("cambio");

        let summary = draft.summary();
        assert_eq!(summary.updates, 1);
        assert_eq!(summary.deletes, 1);
        assert_eq!(summary.total(), 2);
        assert_eq!(summary.label(), "1 actualización · 1 borrado");

        let changes = draft.changes();
        assert_eq!(changes.len(), 2);
        assert!(changes[0].changes.is_empty(), "la fila 3 es un borrado");
        assert_eq!(changes[1].changes[0].column, "name");
    }

    #[test]
    fn f_08_2_draft_rejects_a_null_primary_key() {
        let columns = columns(&[("id", "INTEGER"), ("name", "TEXT")]);
        let values = vec![CellValueDto::Null, CellValueDto::Text("Ana".to_owned())];
        let mut draft = Draft::default();

        assert_eq!(
            draft.set_cell(
                0,
                &columns,
                &values,
                &pk(),
                "name",
                CellValueDto::Text("Bea".to_owned())
            ),
            Err(DraftError::NullPrimaryKey)
        );
    }

    #[test]
    fn f_08_2_data_issue_titles_and_explanations_are_actionable() {
        let readonly = DataIssue::new("data.read-only", "La conexión está en solo lectura");
        assert_eq!(readonly.title(), "Solo lectura");
        assert!(readonly.explanation().contains("Desbloquea la sesión"));

        let invalid = DataIssue::new("data.invalid-value", "valor fuera de rango");
        assert_eq!(invalid.title(), "Valor no válido");
        assert_eq!(invalid.explanation(), "valor fuera de rango");

        let conflict = DataIssue::new("data.execution-failed", "");
        assert_eq!(conflict.title(), "El motor rechazó la operación");
        assert!(conflict.explanation().contains("conflicto"));
    }
}
