// SPDX-License-Identifier: GPL-3.0-or-later

//! DTOs y mensajes del catálogo normalizado.

use serde::{Deserialize, Serialize};

use crate::{Message, MessageKind, QueryMessage};

use crate::connection::EngineKindDto;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TableKindDto {
    Table,
    View,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CatalogStateDto {
    Fresh,
    Stale,
    Refreshing,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnDto {
    pub name: String,
    pub ordinal: u32,
    pub data_type: String,
    pub nullable: bool,
    pub is_primary_key: bool,
    pub default_value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForeignKeyDto {
    pub name: Option<String>,
    pub columns: Vec<String>,
    pub referenced_table: String,
    pub referenced_columns: Vec<String>,
    pub on_delete: Option<String>,
    pub on_update: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableDto {
    pub name: String,
    pub kind: TableKindDto,
    pub columns: Vec<ColumnDto>,
    pub primary_key: Vec<String>,
    pub foreign_keys: Vec<ForeignKeyDto>,
    /// Bytes en disco (datos + índices), si el motor lo informa.
    #[serde(default)]
    pub size_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaDto {
    pub name: String,
    pub tables: Vec<TableDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseDto {
    pub name: String,
    pub schemas: Vec<SchemaDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogSnapshotDto {
    pub connection: String,
    pub engine: EngineKindDto,
    pub server_version: String,
    pub databases: Vec<DatabaseDto>,
    pub refreshed_at_unix_ms: i64,
    pub state: CatalogStateDto,
}

/// Lee la instantánea de catálogo de una conexión.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadCatalog {
    pub connection: String,
}

impl Message for ReadCatalog {
    const TYPE: &'static str = "catalog.snapshot";
    const KIND: MessageKind = MessageKind::Query;
    type Output = CatalogSnapshotDto;
}

impl QueryMessage for ReadCatalog {}

/// Fuerza una nueva instantánea de catálogo para una conexión.
///
/// No hay caché en el motor: el refresco vuelve a introspeccionar el esquema y devuelve la
/// instantánea nueva con `refreshed_at_unix_ms` actualizado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshCatalog {
    pub connection: String,
}

impl Message for RefreshCatalog {
    const TYPE: &'static str = "catalog.refresh";
    const KIND: MessageKind = MessageKind::Query;
    type Output = CatalogSnapshotDto;
}

impl QueryMessage for RefreshCatalog {}
