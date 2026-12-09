// SPDX-License-Identifier: GPL-3.0-or-later

use arka_db_contract::backup::{
    BackupArtifactDto, BackupJobDto, BackupJobKindDto, DumpContentDto, DumpFormatDto,
    DumpRequestDto, DumpScopeDto, JobStateDto, RestoreRequestDto,
};

use crate::backup::domain::{
    BackupArtifact, BackupJob, DumpContent, DumpFormat, DumpRequest, DumpScope, JobKind, JobState,
    RestoreRequest,
};

pub fn scope_from_dto(scope: DumpScopeDto) -> DumpScope {
    match scope {
        DumpScopeDto::Database => DumpScope::Database,
        DumpScopeDto::Schema => DumpScope::Schema,
        DumpScopeDto::Tables => DumpScope::Tables,
    }
}

pub fn content_from_dto(content: DumpContentDto) -> DumpContent {
    match content {
        DumpContentDto::Schema => DumpContent::Schema,
        DumpContentDto::Data => DumpContent::Data,
        DumpContentDto::SchemaAndData => DumpContent::SchemaAndData,
    }
}

pub fn format_from_dto(format: DumpFormatDto) -> DumpFormat {
    match format {
        DumpFormatDto::Sql => DumpFormat::Sql,
        DumpFormatDto::PostgresCustom => DumpFormat::PostgresCustom,
        DumpFormatDto::SqliteFile => DumpFormat::SqliteFile,
    }
}

pub fn format_to_dto(format: DumpFormat) -> DumpFormatDto {
    match format {
        DumpFormat::Sql => DumpFormatDto::Sql,
        DumpFormat::PostgresCustom => DumpFormatDto::PostgresCustom,
        DumpFormat::SqliteFile => DumpFormatDto::SqliteFile,
    }
}

pub fn kind_to_dto(kind: JobKind) -> BackupJobKindDto {
    match kind {
        JobKind::Dump => BackupJobKindDto::Dump,
        JobKind::Restore => BackupJobKindDto::Restore,
    }
}

pub fn state_to_dto(state: JobState) -> JobStateDto {
    match state {
        JobState::Queued => JobStateDto::Queued,
        JobState::Running => JobStateDto::Running,
        JobState::Done => JobStateDto::Done,
        JobState::Failed => JobStateDto::Failed,
        JobState::Cancelled => JobStateDto::Cancelled,
    }
}

pub fn dump_request_from_dto(dto: DumpRequestDto) -> crate::shared::AppResult<DumpRequest> {
    DumpRequest::new(
        crate::connections::domain::ConnectionId::new(dto.connection)?,
        scope_from_dto(dto.scope),
        dto.schema,
        dto.tables,
        content_from_dto(dto.content),
        format_from_dto(dto.format),
        dto.destination,
        dto.overwrite,
    )
}

pub fn restore_request_from_dto(
    dto: RestoreRequestDto,
) -> crate::shared::AppResult<RestoreRequest> {
    RestoreRequest::new(
        crate::connections::domain::ConnectionId::new(dto.connection)?,
        dto.source,
        format_from_dto(dto.format),
        dto.destination,
        dto.confirm_typed,
    )
}

pub fn artifact_to_dto(artifact: &BackupArtifact) -> BackupArtifactDto {
    BackupArtifactDto {
        path: artifact.path().to_owned(),
        format: format_to_dto(artifact.format()),
        bytes: artifact.bytes(),
        sha256: artifact.sha256().to_owned(),
        created_at_unix_ms: artifact.created_at().as_unix_millis(),
    }
}

pub fn job_to_dto(job: &BackupJob) -> BackupJobDto {
    BackupJobDto {
        id: job.id().to_owned(),
        kind: kind_to_dto(job.kind()),
        state: state_to_dto(job.state()),
        started_at_unix_ms: job.started_at().map(|timestamp| timestamp.as_unix_millis()),
        duration_ms: job.duration_ms(),
        artifact: job.artifact().map(artifact_to_dto),
        error: job.error().map(str::to_owned),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_18_1_dto_enums_round_trip() {
        assert_eq!(
            format_to_dto(format_from_dto(DumpFormatDto::PostgresCustom)),
            DumpFormatDto::PostgresCustom
        );
        assert_eq!(scope_from_dto(DumpScopeDto::Tables), DumpScope::Tables);
        assert_eq!(
            content_from_dto(DumpContentDto::SchemaAndData),
            DumpContent::SchemaAndData
        );
        assert_eq!(kind_to_dto(JobKind::Restore), BackupJobKindDto::Restore);
        assert_eq!(state_to_dto(JobState::Cancelled), JobStateDto::Cancelled);
    }
}
