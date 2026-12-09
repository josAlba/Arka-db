// SPDX-License-Identifier: GPL-3.0-or-later

//! Archivo temporal de credenciales con permisos `0600` y borrado garantizado.
//!
//! El secreto viaja a `pg_dump`/`psql`/`mysqldump`/`mysql` por `PGPASSFILE` o
//! `--defaults-extra-file`, nunca por `argv`. El archivo vive en un directorio temporal privado
//! que se elimina al soltar [`SecretFile`], también cuando la operación termina en error.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use arka_db_core::shared::{AppResult, DomainError};

pub(crate) struct SecretFile {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

impl SecretFile {
    pub(crate) fn new(contents: &str) -> AppResult<Self> {
        let dir = tempfile::Builder::new()
            .prefix("arka-secret-")
            .tempdir()
            .map_err(storage)?;
        let path = dir.path().join("credentials");

        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&path).map_err(storage)?;
        file.write_all(contents.as_bytes()).map_err(storage)?;
        file.flush().map_err(storage)?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).map_err(storage)?;
        }

        Ok(Self { _dir: dir, path })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for SecretFile {
    fn drop(&mut self) {
        // El `TempDir` también lo borra; hacerlo explícitamente deja claro el contrato.
        let _ = fs::remove_file(&self.path);
    }
}

fn storage(error: impl std::fmt::Display) -> DomainError {
    DomainError::new(
        "backup.credentials-file-failed",
        "No se pudo preparar el archivo temporal de credenciales",
    )
    .with_detail("cause", error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    #[cfg(unix)]
    #[test]
    fn f_18_1_secret_file_is_private_and_disappears_on_drop() {
        let file = SecretFile::new("password=hunter2\n").expect("archivo");
        let path = file.path().to_path_buf();

        assert!(path.is_file());
        let mode = fs::metadata(&path).expect("metadata").permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "las credenciales son solo del usuario");

        drop(file);
        assert!(!path.exists(), "el archivo temporal se borra al terminar");
    }

    #[test]
    fn f_18_1_secret_file_is_removed_even_when_the_operation_returns_an_error() {
        fn failing(path: &mut Option<PathBuf>) -> AppResult<()> {
            let file = SecretFile::new("password=hunter2\n")?;
            *path = Some(file.path().to_path_buf());
            Err(DomainError::new("test.failure", "fallo simulado"))
        }

        let mut path = None;
        assert!(failing(&mut path).is_err());
        let path = path.expect("el helper dejó la ruta");
        assert!(!path.exists(), "un error no deja credenciales en el disco");
    }
}
