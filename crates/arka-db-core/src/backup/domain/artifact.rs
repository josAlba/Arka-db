// SPDX-License-Identifier: GPL-3.0-or-later

use crate::backup::domain::path::validate_artifact_path;
use crate::backup::domain::DumpFormat;
use crate::shared::{AppResult, DomainError, Timestamp};

/// Archivo producido por un dump, con su tamaño y su hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupArtifact {
    path: String,
    format: DumpFormat,
    bytes: u64,
    sha256: String,
    created_at: Timestamp,
}

impl BackupArtifact {
    pub fn new(
        path: impl Into<String>,
        format: DumpFormat,
        bytes: u64,
        sha256: impl Into<String>,
        created_at: Timestamp,
    ) -> AppResult<Self> {
        let path = validate_artifact_path(&path.into(), format, "artefacto")?;
        let sha256 = sha256.into();
        if sha256.len() != 64
            || !sha256
                .chars()
                .all(|character| character.is_ascii_hexdigit())
        {
            return Err(DomainError::new(
                "backup.invalid-checksum",
                "El checksum del artefacto no es un SHA-256 hexadecimal",
            ));
        }

        Ok(Self {
            path,
            format,
            bytes,
            sha256: sha256.to_ascii_lowercase(),
            created_at,
        })
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn format(&self) -> DumpFormat {
        self.format
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    pub fn created_at(&self) -> Timestamp {
        self.created_at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_18_1_artifact_keeps_a_valid_checksum() {
        let sha = "A".repeat(64);
        let artifact = BackupArtifact::new(
            "/tmp/shop.sql",
            DumpFormat::Sql,
            10,
            sha,
            Timestamp::from_unix_millis(5),
        )
        .expect("artefacto válido");

        assert_eq!(artifact.path(), "/tmp/shop.sql");
        assert_eq!(artifact.bytes(), 10);
        assert_eq!(artifact.sha256(), "a".repeat(64));
        assert_eq!(artifact.created_at().as_unix_millis(), 5);
    }

    #[test]
    fn f_18_1_artifact_rejects_a_malformed_checksum_or_path() {
        let checksum = BackupArtifact::new(
            "/tmp/shop.sql",
            DumpFormat::Sql,
            10,
            "abc",
            Timestamp::default(),
        )
        .unwrap_err();
        assert_eq!(checksum.code(), "backup.invalid-checksum");

        let path = BackupArtifact::new(
            "/tmp/shop.sqlite",
            DumpFormat::Sql,
            10,
            "a".repeat(64),
            Timestamp::default(),
        )
        .unwrap_err();
        assert_eq!(path.code(), "backup.extension-mismatch");
    }
}
