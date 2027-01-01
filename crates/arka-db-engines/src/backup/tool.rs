// SPDX-License-Identifier: GPL-3.0-or-later

//! Detección de los clientes oficiales instalados en el equipo.
//!
//! Arka DB no empaqueta ni redistribuye `pg_dump`, `psql`, `pg_restore`, `mysqldump` ni
//! `mysql`. Si no están, el error `backup.tool-missing` explica cómo instalarlos y qué variable
//! de entorno permite fijar su ruta (`ARKA_PG_DUMP`, `ARKA_MYSQL_DUMP`, etc.).

use std::path::{Path, PathBuf};
use std::process::Stdio;

use arka_db_core::shared::{AppResult, DomainError};
use tokio::process::Command;

pub(crate) const PG_INSTALL: &str = "Instala el cliente de PostgreSQL (postgresql-client en Debian/Ubuntu o postgresql en macOS/Homebrew) o define ARKA_PG_DUMP, ARKA_PSQL y ARKA_PG_RESTORE con la ruta del binario.";
pub(crate) const MYSQL_INSTALL: &str = "Instala el cliente de MySQL/MariaDB (mysql-client o mariadb-client) o define ARKA_MYSQL_DUMP y ARKA_MYSQL con la ruta del binario.";

/// Busca el binario en la variable de entorno y, si no está, en los nombres candidatos del PATH.
pub(crate) async fn resolve_tool(
    env_var: &str,
    candidates: &[&str],
    install: &str,
) -> AppResult<PathBuf> {
    if let Some(configured) = std::env::var_os(env_var) {
        if !configured.is_empty() {
            let path = PathBuf::from(configured);
            if works(&path).await {
                return Ok(path);
            }
            return Err(tool_missing(
                path.to_string_lossy().as_ref(),
                env_var,
                install,
            ));
        }
    }

    for candidate in candidates {
        let path = PathBuf::from(candidate);
        if works(&path).await {
            return Ok(path);
        }
    }

    Err(tool_missing(
        candidates.first().copied().unwrap_or("cliente"),
        env_var,
        install,
    ))
}

/// Familia del cliente instalado: `mysqldump` puede ser el de Oracle o el de MariaDB, y no
/// aceptan las mismas opciones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MySqlFlavor {
    MySql,
    MariaDb,
}

impl MySqlFlavor {
    pub(crate) async fn detect(program: &Path) -> Self {
        let output = Command::new(program)
            .arg("--version")
            .stdin(Stdio::null())
            .output()
            .await
            .map(|output| output.stdout)
            .unwrap_or_default();
        Self::from_version(&String::from_utf8_lossy(&output))
    }

    fn from_version(version: &str) -> Self {
        if version.to_ascii_lowercase().contains("mariadb") {
            Self::MariaDb
        } else {
            Self::MySql
        }
    }
}

async fn works(program: &Path) -> bool {
    Command::new(program)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .map(|status| status.success())
        .unwrap_or(false)
}

pub(crate) fn tool_missing(tool: &str, env_var: &str, install: &str) -> DomainError {
    DomainError::new(
        "backup.tool-missing",
        "No se encontró el cliente de copia de seguridad necesario",
    )
    .with_detail("tool", tool)
    .with_detail("env", env_var)
    .with_detail("install", install)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_18_4_tool_missing_explains_the_binary_and_how_to_install_it() {
        let error = tool_missing("pg_dump", "ARKA_PG_DUMP", PG_INSTALL);

        assert_eq!(error.code(), "backup.tool-missing");
        assert_eq!(
            error.details().get("tool").map(String::as_str),
            Some("pg_dump")
        );
        assert_eq!(
            error.details().get("env").map(String::as_str),
            Some("ARKA_PG_DUMP")
        );
        assert!(error
            .details()
            .get("install")
            .is_some_and(|hint| hint.contains("postgresql-client")));
    }

    #[test]
    fn f_18_1_the_client_family_comes_from_its_version() {
        for version in [
            "mariadb-dump from 13.1.2-MariaDB, client 10.20 for debian-linux-gnu (x86_64)",
            "mysqldump  Ver 10.19 Distrib 10.11.20-MariaDB, for debian-linux-gnu (x86_64)",
        ] {
            assert_eq!(MySqlFlavor::from_version(version), MySqlFlavor::MariaDb);
        }
        assert_eq!(
            MySqlFlavor::from_version("mysqldump  Ver 8.4.6 for Linux on x86_64 (MySQL Community)"),
            MySqlFlavor::MySql
        );
    }

    #[tokio::test]
    async fn f_18_4_an_absent_binary_is_reported_as_tool_missing() {
        let error = resolve_tool(
            "ARKA_TEST_ONLY_UNUSED_ENV",
            &["arka-db-definitely-missing-tool"],
            "instala el cliente",
        )
        .await
        .expect_err("no existe");

        assert_eq!(error.code(), "backup.tool-missing");
        assert_eq!(
            error.details().get("tool").map(String::as_str),
            Some("arka-db-definitely-missing-tool")
        );
    }
}
