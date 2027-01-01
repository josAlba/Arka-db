// SPDX-License-Identifier: GPL-3.0-or-later

//! DTOs y mensajes del contexto `data` (F-08).
//!
//! La UI pide una página de filas con [`DataPageQuery`] y aplica cambios con [`DataApply`].
//! Los valores de celda y los metadatos de columna se reutilizan del contrato de `query`: una
//! fila del grid es el mismo valor tipado que devuelve una consulta SQL.

use serde::{Deserialize, Serialize};

use crate::query::{CellValueDto, ColumnMetaDto};
use crate::{CommandMessage, CommandOutput, Message, MessageKind, QueryMessage};

fn default_limit() -> u32 {
    100
}

/// Página de filas de una tabla o vista.
///
/// `limit` se acota en el dominio (1..=1000). `offset` y `order_by` son opcionales; el orden
/// siempre se aplica sobre una columna del catálogo, nunca sobre texto libre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataPageQuery {
    pub connection: String,
    /// Base de datos lógica. En SQLite identifica el esquema adjunto (`main` por defecto).
    #[serde(default)]
    pub database: String,
    /// Esquema del motor. Vacío significa el esquema por defecto del motor.
    #[serde(default)]
    pub schema: String,
    pub table: String,
    #[serde(default = "default_limit")]
    pub limit: u32,
    #[serde(default)]
    pub offset: u32,
    /// Columna de orden; si falta, se ordena por la clave primaria. La clave primaria también
    /// desempata, para que las páginas sean estables. Sin clave primaria no hay orden garantizado.
    #[serde(default)]
    pub order_by: Option<String>,
    #[serde(default)]
    pub descending: bool,
}

impl Message for DataPageQuery {
    const TYPE: &'static str = "data.page";
    const KIND: MessageKind = MessageKind::Query;
    type Output = DataPageDto;
}

impl QueryMessage for DataPageQuery {}

/// Página de datos lista para pintar en el grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataPageDto {
    pub columns: Vec<ColumnMetaDto>,
    pub rows: Vec<Vec<CellValueDto>>,
    /// Total de filas, solo en la primera página (`offset == 0`) y si el motor pudo contarlo
    /// dentro del presupuesto de tiempo. En las demás páginas es siempre `None`: la UI conserva
    /// el total de la primera mientras no cambie de tabla o recargue.
    #[serde(default)]
    pub total: Option<u64>,
    /// Offset de la página siguiente; `None` cuando ya no quedan filas.
    #[serde(default)]
    pub next_offset: Option<u32>,
}

/// Cambio de una celda identificada por su columna.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnChangeDto {
    pub column: String,
    pub value: CellValueDto,
}

/// Cambio de una fila: clave primaria original y columnas modificadas.
///
/// `changes` vacío significa borrar la fila. La clave primaria es obligatoria para editar y
/// para borrar; una tabla sin PK nunca se puede modificar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RowChangeDto {
    pub primary_key: Vec<ColumnChangeDto>,
    #[serde(default)]
    pub changes: Vec<ColumnChangeDto>,
    /// Valores originales de la fila (columnas editadas y versión/`updated_at` si existe) para
    /// la concurrencia optimista: si ya no coinciden, el motor devuelve `data.conflict`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expected: Vec<ColumnChangeDto>,
}

/// Aplica cambios de filas con seguridad.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataApply {
    pub connection: String,
    #[serde(default)]
    pub database: String,
    #[serde(default)]
    pub schema: String,
    pub table: String,
    pub changes: Vec<RowChangeDto>,
    /// Confirmación tipada obligatoria en producción: el nombre exacto de la conexión.
    #[serde(default)]
    pub confirm_typed: Option<String>,
}

impl Message for DataApply {
    const TYPE: &'static str = "data.apply";
    const KIND: MessageKind = MessageKind::Command;
    type Output = DataApplyResultDto;
}

impl CommandMessage for DataApply {}

/// Resultado de aplicar cambios: filas afectadas y el SQL que se ejecutó (con placeholders).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataApplyResultDto {
    pub affected: u64,
    pub sql_preview: String,
}

/// Recibo de comando (ADR-0018): filas afectadas y SQL ejecutado en esta aplicación.
impl CommandOutput for DataApplyResultDto {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_08_1_data_page_query_defaults_to_a_bounded_page() {
        let query: DataPageQuery = serde_json::from_value(
            serde_json::json!({ "connection": "conn-1", "table": "customers" }),
        )
        .expect("payload mínimo");

        assert_eq!(query.database, "");
        assert_eq!(query.schema, "");
        assert_eq!(query.limit, 100);
        assert_eq!(query.offset, 0);
        assert_eq!(query.order_by, None);
        assert!(!query.descending);
        assert_eq!(DataPageQuery::TYPE, "data.page");
        assert_eq!(DataPageQuery::KIND, MessageKind::Query);
    }

    #[test]
    fn f_08_2_data_apply_round_trips_primary_key_and_changes() {
        let message: DataApply = serde_json::from_value(serde_json::json!({
            "connection": "conn-1",
            "database": "shop",
            "schema": "public",
            "table": "customers",
            "changes": [{
                "primaryKey": [{ "column": "id", "value": { "kind": "int", "value": 7 } }],
                "changes": [{ "column": "name", "value": { "kind": "text", "value": "Ana" } }]
            }],
            "confirmTyped": "Tienda"
        }))
        .expect("comando");

        assert_eq!(message.changes.len(), 1);
        assert_eq!(message.changes[0].primary_key[0].column, "id");
        assert_eq!(message.changes[0].changes[0].column, "name");
        assert_eq!(message.confirm_typed.as_deref(), Some("Tienda"));
        assert_eq!(DataApply::TYPE, "data.apply");
        assert_eq!(DataApply::KIND, MessageKind::Command);
    }

    #[test]
    fn f_08_1_data_page_dto_uses_camel_case_and_keeps_nulls_explicit() {
        let dto = DataPageDto {
            columns: vec![ColumnMetaDto {
                name: "id".to_owned(),
                data_type: "INTEGER".to_owned(),
                nullable: false,
            }],
            rows: vec![vec![CellValueDto::Null]],
            total: Some(1),
            next_offset: None,
        };

        let value = serde_json::to_value(&dto).expect("serializa");
        assert_eq!(
            value["columns"][0]["dataType"],
            serde_json::json!("INTEGER")
        );
        assert_eq!(value["rows"][0][0]["kind"], serde_json::json!("null"));
        assert_eq!(value["total"], serde_json::json!(1));
        assert!(value["nextOffset"].is_null());
    }
}
