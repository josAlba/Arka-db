// SPDX-License-Identifier: GPL-3.0-or-later

//! DTOs y mensajes de `history` (F-11.1, F-11.2, F-11.3).
//!
//! Historial, consultas guardadas y auditoría comparten contexto en el motor, pero la UI los
//! consume como tres superficies independientes. Todo DTO viaja en `camelCase` y nunca contiene
//! secretos: el SQL del historial y de la auditoría ya viene redactado.

use serde::{Deserialize, Serialize};

use crate::query::StatementKindDto;
use crate::{CommandMessage, Message, MessageKind, MutationId, QueryMessage};

/// Estado final de una ejecución registrada en el historial.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueryHistoryStateDto {
    Ok,
    Error,
    Cancelled,
}

/// Entrada del historial local de consultas (F-11.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryHistoryEntryDto {
    pub id: String,
    pub connection: String,
    /// SQL con literales y credenciales sustituidos por marcadores.
    pub sql_redacted: String,
    pub started_at_unix_ms: i64,
    pub duration_ms: u64,
    pub rows: u64,
    pub state: QueryHistoryStateDto,
    #[serde(default)]
    pub error: Option<String>,
    pub kind: StatementKindDto,
}

/// Página del historial local.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPageDto {
    pub items: Vec<QueryHistoryEntryDto>,
    pub total: u64,
}

/// Lista el historial local, opcionalmente filtrado por conexión (F-11.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListHistory {
    #[serde(default)]
    pub connection: Option<String>,
    #[serde(default)]
    pub limit: u32,
    #[serde(default)]
    pub offset: u32,
}

impl Message for ListHistory {
    const TYPE: &'static str = "history.list";
    const KIND: MessageKind = MessageKind::Query;
    type Output = HistoryPageDto;
}

impl QueryMessage for ListHistory {}

/// Borra el historial completo o el de una conexión (F-11.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClearHistory {
    #[serde(default)]
    pub connection: Option<String>,
}

impl Message for ClearHistory {
    const TYPE: &'static str = "history.clear";
    const KIND: MessageKind = MessageKind::Command;
    type Output = ();
}

impl CommandMessage for ClearHistory {}

/// Consulta guardada por la persona usuaria (F-11.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedQueryDto {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub connection: Option<String>,
    pub sql: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub created_at_unix_ms: i64,
    pub updated_at_unix_ms: i64,
}

/// Lista las consultas guardadas, opcionalmente filtradas por conexión (F-11.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListSavedQueries {
    #[serde(default)]
    pub connection: Option<String>,
}

impl Message for ListSavedQueries {
    const TYPE: &'static str = "saved.list";
    const KIND: MessageKind = MessageKind::Query;
    type Output = Vec<SavedQueryDto>;
}

impl QueryMessage for ListSavedQueries {}

/// Guarda una consulta nueva (F-11.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveQuery {
    pub name: String,
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub connection: Option<String>,
    pub sql: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl Message for SaveQuery {
    const TYPE: &'static str = "saved.save";
    const KIND: MessageKind = MessageKind::Command;
    type Output = MutationId;
}

impl CommandMessage for SaveQuery {}

/// Elimina una consulta guardada (F-11.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteSavedQuery {
    pub id: String,
}

impl Message for DeleteSavedQuery {
    const TYPE: &'static str = "saved.delete";
    const KIND: MessageKind = MessageKind::Command;
    type Output = ();
}

impl CommandMessage for DeleteSavedQuery {}

/// Riesgo de una acción auditada (F-11.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuditRiskDto {
    Read,
    Write,
    Destructive,
}

/// Resultado de una acción auditada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuditOutcomeDto {
    Success,
    Error,
    Cancelled,
}

/// Entrada de auditoría (F-11.3). El SQL, si existe, viaja redactado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntryDto {
    pub id: String,
    #[serde(default)]
    pub connection: Option<String>,
    /// Acción estable, p. ej. `query.execute`.
    pub action: String,
    #[serde(default)]
    pub sql_redacted: Option<String>,
    pub risk: AuditRiskDto,
    pub started_at_unix_ms: i64,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub rows: Option<u64>,
    pub outcome: AuditOutcomeDto,
    /// Origen de la acción, p. ej. `query`, `backup` o `connection`.
    pub origin: String,
}

/// Página de auditoría.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditPageDto {
    pub items: Vec<AuditEntryDto>,
    pub total: u64,
}

/// Lista la auditoría, opcionalmente filtrada por conexión (F-11.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListAudit {
    #[serde(default)]
    pub connection: Option<String>,
    #[serde(default)]
    pub limit: u32,
    #[serde(default)]
    pub offset: u32,
}

impl Message for ListAudit {
    const TYPE: &'static str = "audit.list";
    const KIND: MessageKind = MessageKind::Query;
    type Output = AuditPageDto;
}

impl QueryMessage for ListAudit {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_11_1_history_messages_declare_their_cqrs_kind_and_type() {
        assert_eq!(ListHistory::TYPE, "history.list");
        assert_eq!(ListHistory::KIND, MessageKind::Query);
        assert_eq!(ClearHistory::TYPE, "history.clear");
        assert_eq!(ClearHistory::KIND, MessageKind::Command);
        assert_eq!(ListSavedQueries::TYPE, "saved.list");
        assert_eq!(ListSavedQueries::KIND, MessageKind::Query);
        assert_eq!(SaveQuery::TYPE, "saved.save");
        assert_eq!(SaveQuery::KIND, MessageKind::Command);
        assert_eq!(DeleteSavedQuery::TYPE, "saved.delete");
        assert_eq!(DeleteSavedQuery::KIND, MessageKind::Command);
        assert_eq!(ListAudit::TYPE, "audit.list");
        assert_eq!(ListAudit::KIND, MessageKind::Query);
    }

    #[test]
    fn f_11_1_history_entry_serializes_in_camel_case_and_keeps_optional_error() {
        let entry = QueryHistoryEntryDto {
            id: "h-1".to_owned(),
            connection: "conn-1".to_owned(),
            sql_redacted: "SELECT * FROM users WHERE id = ?".to_owned(),
            started_at_unix_ms: 1_700_000_000_123,
            duration_ms: 12,
            rows: 3,
            state: QueryHistoryStateDto::Error,
            error: Some("no existe la tabla".to_owned()),
            kind: StatementKindDto::Select,
        };

        let value = serde_json::to_value(&entry).expect("serializa");
        assert_eq!(
            value["startedAtUnixMs"],
            serde_json::json!(1_700_000_000_123i64)
        );
        assert_eq!(
            value["sqlRedacted"],
            serde_json::json!("SELECT * FROM users WHERE id = ?")
        );
        assert_eq!(value["state"], serde_json::json!("error"));
        assert_eq!(value["kind"], serde_json::json!("select"));
        assert_eq!(value["error"], serde_json::json!("no existe la tabla"));
    }

    #[test]
    fn f_11_2_saved_query_defaults_optional_fields_and_tags() {
        let query: SavedQueryDto = serde_json::from_value(serde_json::json!({
            "id": "q-1",
            "name": "Clientes activos",
            "sql": "SELECT * FROM customers",
            "createdAtUnixMs": 10,
            "updatedAtUnixMs": 20,
        }))
        .expect("consulta guardada");

        assert_eq!(query.folder, None);
        assert_eq!(query.connection, None);
        assert!(query.tags.is_empty());
        assert_eq!(query.created_at_unix_ms, 10);
        assert_eq!(query.updated_at_unix_ms, 20);
    }

    #[test]
    fn f_11_1_list_messages_tolerate_empty_payloads() {
        let history: ListHistory =
            serde_json::from_value(serde_json::json!({})).expect("historial");
        assert_eq!(history.connection, None);
        assert_eq!(history.limit, 0);

        let audit: ListAudit = serde_json::from_value(serde_json::json!({})).expect("auditoría");
        assert_eq!(audit.connection, None);
        assert_eq!(audit.offset, 0);
    }

    #[test]
    fn f_11_3_audit_entry_serializes_risk_outcome_and_origin() {
        let entry = AuditEntryDto {
            id: "a-1".to_owned(),
            connection: Some("conn-1".to_owned()),
            action: "query.execute".to_owned(),
            sql_redacted: Some("DELETE FROM customers WHERE id = ?".to_owned()),
            risk: AuditRiskDto::Destructive,
            started_at_unix_ms: 1_700_000_000_123,
            duration_ms: Some(40),
            rows: Some(1),
            outcome: AuditOutcomeDto::Success,
            origin: "query".to_owned(),
        };

        let value = serde_json::to_value(&entry).expect("serializa");
        assert_eq!(value["risk"], serde_json::json!("destructive"));
        assert_eq!(value["outcome"], serde_json::json!("success"));
        assert_eq!(value["origin"], serde_json::json!("query"));
        assert_eq!(
            value["startedAtUnixMs"],
            serde_json::json!(1_700_000_000_123i64)
        );
        assert_eq!(
            value["sqlRedacted"],
            serde_json::json!("DELETE FROM customers WHERE id = ?")
        );
    }
}
