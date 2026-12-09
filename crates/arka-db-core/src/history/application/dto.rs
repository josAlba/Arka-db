// SPDX-License-Identifier: GPL-3.0-or-later

//! Conversiones de dominio a DTO del contrato para `history`.

use arka_db_contract::history::{
    AuditEntryDto, AuditOutcomeDto, AuditPageDto, AuditRiskDto, HistoryPageDto,
    QueryHistoryEntryDto, QueryHistoryStateDto, SavedQueryDto,
};
use arka_db_contract::query::StatementKindDto;

use crate::history::domain::{
    AuditEntry, AuditOutcome, AuditPage, AuditRisk, HistoryPage, QueryHistoryEntry,
    QueryHistoryState, QueryKind, SavedQuery,
};

pub fn history_to_dto(entry: &QueryHistoryEntry) -> QueryHistoryEntryDto {
    QueryHistoryEntryDto {
        id: entry.id().to_owned(),
        connection: entry.connection().to_owned(),
        sql_redacted: entry.sql_redacted().to_owned(),
        started_at_unix_ms: entry.started_at().as_unix_millis(),
        duration_ms: entry.duration_ms(),
        rows: entry.rows(),
        state: state_to_dto(entry.state()),
        error: entry.error().map(str::to_owned),
        kind: kind_to_dto(entry.kind()),
    }
}

pub fn history_page_to_dto(page: &HistoryPage) -> HistoryPageDto {
    HistoryPageDto {
        items: page.items().iter().map(history_to_dto).collect(),
        total: page.total(),
    }
}

pub fn saved_to_dto(query: &SavedQuery) -> SavedQueryDto {
    SavedQueryDto {
        id: query.id().to_owned(),
        name: query.name().to_owned(),
        folder: query.folder().map(str::to_owned),
        connection: query.connection().map(str::to_owned),
        sql: query.sql().to_owned(),
        tags: query.tags().to_vec(),
        created_at_unix_ms: query.created_at().as_unix_millis(),
        updated_at_unix_ms: query.updated_at().as_unix_millis(),
    }
}

pub fn audit_to_dto(entry: &AuditEntry) -> AuditEntryDto {
    AuditEntryDto {
        id: entry.id().to_owned(),
        connection: entry.connection().map(str::to_owned),
        action: entry.action().to_owned(),
        sql_redacted: entry.sql_redacted().map(str::to_owned),
        risk: risk_to_dto(entry.risk()),
        started_at_unix_ms: entry.started_at().as_unix_millis(),
        duration_ms: entry.duration_ms(),
        rows: entry.rows(),
        outcome: outcome_to_dto(entry.outcome()),
        origin: entry.origin().to_owned(),
    }
}

pub fn audit_page_to_dto(page: &AuditPage) -> AuditPageDto {
    AuditPageDto {
        items: page.items().iter().map(audit_to_dto).collect(),
        total: page.total(),
    }
}

fn kind_to_dto(kind: QueryKind) -> StatementKindDto {
    match kind {
        QueryKind::Select => StatementKindDto::Select,
        QueryKind::Insert => StatementKindDto::Insert,
        QueryKind::Update => StatementKindDto::Update,
        QueryKind::Delete => StatementKindDto::Delete,
        QueryKind::Ddl => StatementKindDto::Ddl,
        QueryKind::Other => StatementKindDto::Other,
    }
}

fn state_to_dto(state: QueryHistoryState) -> QueryHistoryStateDto {
    match state {
        QueryHistoryState::Ok => QueryHistoryStateDto::Ok,
        QueryHistoryState::Error => QueryHistoryStateDto::Error,
        QueryHistoryState::Cancelled => QueryHistoryStateDto::Cancelled,
    }
}

fn risk_to_dto(risk: AuditRisk) -> AuditRiskDto {
    match risk {
        AuditRisk::Read => AuditRiskDto::Read,
        AuditRisk::Write => AuditRiskDto::Write,
        AuditRisk::Destructive => AuditRiskDto::Destructive,
    }
}

fn outcome_to_dto(outcome: AuditOutcome) -> AuditOutcomeDto {
    match outcome {
        AuditOutcome::Success => AuditOutcomeDto::Success,
        AuditOutcome::Error => AuditOutcomeDto::Error,
        AuditOutcome::Cancelled => AuditOutcomeDto::Cancelled,
    }
}
