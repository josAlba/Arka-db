// SPDX-License-Identifier: GPL-3.0-or-later

//! DTOs y mensajes de copias de seguridad, dumps y restauración (F-18).

use serde::{Deserialize, Serialize};

use crate::{CommandMessage, Message, MessageKind, MutationId, QueryMessage};

/// Alcance de un dump: la base completa, un esquema o una lista de tablas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DumpScopeDto {
    Database,
    Schema,
    Tables,
}

/// Qué incluye el dump.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DumpContentDto {
    Schema,
    Data,
    SchemaAndData,
}

/// Formato del artefacto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DumpFormatDto {
    /// SQL plano, restaurable con `psql`, `mysql` o SQLite.
    Sql,
    /// Formato `custom` de PostgreSQL, restaurable con `pg_restore`.
    PostgresCustom,
    /// Archivo SQLite completo, restaurable con la API de backup.
    SqliteFile,
}

/// Tipo de trabajo en segundo plano.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackupJobKindDto {
    Dump,
    Restore,
}

/// Estado de un trabajo de copia o restauración.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobStateDto {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

/// Petición de dump.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DumpRequestDto {
    pub connection: String,
    pub scope: DumpScopeDto,
    #[serde(default)]
    pub schema: Option<String>,
    #[serde(default)]
    pub tables: Vec<String>,
    pub content: DumpContentDto,
    pub format: DumpFormatDto,
    pub destination: String,
    /// Debe ser explícito: nunca se sobrescribe un archivo sin confirmarlo.
    pub overwrite: bool,
}

/// Petición de restauración.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreRequestDto {
    pub connection: String,
    pub source: String,
    pub format: DumpFormatDto,
    /// Base de datos de destino para motores de red o archivo para SQLite.
    #[serde(default)]
    pub destination: Option<String>,
    /// En producción debe coincidir con el nombre de la base o de la conexión.
    #[serde(default)]
    pub confirm_typed: Option<String>,
}

/// Artefacto producido por un dump.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupArtifactDto {
    pub path: String,
    pub format: DumpFormatDto,
    pub bytes: u64,
    pub sha256: String,
    pub created_at_unix_ms: i64,
}

/// Estado de un trabajo de copia o restauración.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupJobDto {
    pub id: String,
    pub kind: BackupJobKindDto,
    pub state: JobStateDto,
    #[serde(default)]
    pub started_at_unix_ms: Option<i64>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub artifact: Option<BackupArtifactDto>,
    #[serde(default)]
    pub error: Option<String>,
}

/// Inicia un dump en segundo plano.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartDump(pub DumpRequestDto);

impl Message for StartDump {
    const TYPE: &'static str = "backup.dump.start";
    const KIND: MessageKind = MessageKind::Command;
    type Output = MutationId;
}

impl CommandMessage for StartDump {}

/// Inicia una restauración en segundo plano.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartRestore(pub RestoreRequestDto);

impl Message for StartRestore {
    const TYPE: &'static str = "backup.restore.start";
    const KIND: MessageKind = MessageKind::Command;
    type Output = MutationId;
}

impl CommandMessage for StartRestore {}

/// Lee el estado de un trabajo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadBackupJob {
    pub id: String,
}

impl Message for ReadBackupJob {
    const TYPE: &'static str = "backup.job.read";
    const KIND: MessageKind = MessageKind::Query;
    type Output = BackupJobDto;
}

impl QueryMessage for ReadBackupJob {}

/// Lista los artefactos guardados para una conexión.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListBackups {
    pub connection: String,
}

impl Message for ListBackups {
    const TYPE: &'static str = "backup.list";
    const KIND: MessageKind = MessageKind::Query;
    type Output = Vec<BackupArtifactDto>;
}

impl QueryMessage for ListBackups {}
