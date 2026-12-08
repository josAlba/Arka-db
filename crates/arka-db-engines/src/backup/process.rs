// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers de procesos externos y escritura atómica para dumps y restauraciones.
//!
//! Nunca hay shell: `tokio::process::Command` recibe argumentos en array. La cancelación mata
//! el hijo y el directorio temporal se elimina al salir del ámbito, incluso si hubo error.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use arka_db_core::shared::{AppResult, Ctx, DomainError};
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};

pub(crate) const CANCEL_POLL: Duration = Duration::from_millis(50);
const STDERR_TAIL: usize = 4_000;

pub(crate) fn cancelled() -> DomainError {
    DomainError::new("backup.cancelled", "La copia de seguridad se canceló")
}

pub(crate) fn timed_out(timeout: Duration) -> DomainError {
    DomainError::new(
        "backup.timeout",
        "La operación de copia superó el tiempo máximo",
    )
    .with_detail("timeoutSeconds", timeout.as_secs().to_string())
}

pub(crate) fn destination_exists(path: &Path) -> DomainError {
    DomainError::new(
        "backup.destination-exists",
        "El archivo de destino ya existe; confirma que quieres sobrescribirlo",
    )
    .with_detail("path", path.display().to_string())
}

pub(crate) fn io_error(code: &str, message: &str, error: impl std::fmt::Display) -> DomainError {
    DomainError::new(code, message).with_detail("cause", error.to_string())
}

pub(crate) fn command_failed(tool: &str, stderr: &str, redactions: &[&str]) -> DomainError {
    let cause = redact(stderr, redactions);
    let cause: String = cause.trim().chars().take(STDERR_TAIL).collect();
    DomainError::new(
        "backup.command-failed",
        "El cliente de copia de seguridad terminó con error",
    )
    .with_detail("tool", tool)
    .with_detail("cause", cause)
}

fn redact(text: &str, redactions: &[&str]) -> String {
    let mut result = text.to_owned();
    for secret in redactions.iter().filter(|secret| !secret.is_empty()) {
        result = result.replace(secret, "<redactado>");
    }
    result
}

/// Ejecuta un cliente externo con timeout y cancelación cooperativa.
///
/// El llamador configura `stdin` (nulo o un archivo); aquí solo se controlan `stdout`, `stderr`
/// y el ciclo de vida del hijo. `stderr` se lee en paralelo para que el hijo no se bloquee.
pub(crate) async fn run(
    command: Command,
    tool: &str,
    timeout: Duration,
    ctx: &Ctx,
    redactions: &[&str],
) -> AppResult<String> {
    let mut command = command;
    command
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = command.spawn().map_err(|error| {
        io_error(
            "backup.command-failed",
            "No se pudo iniciar el cliente de copia de seguridad",
            error,
        )
        .with_detail("tool", tool)
    })?;

    let mut stderr_task = child.stderr.take().map(|mut stderr| {
        tokio::spawn(async move {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text).await;
            text
        })
    });

    let started = Instant::now();
    loop {
        if ctx.is_cancelled() {
            terminate(&mut child).await;
            close(stderr_task.take()).await;
            return Err(cancelled());
        }
        if started.elapsed() > timeout {
            terminate(&mut child).await;
            close(stderr_task.take()).await;
            return Err(timed_out(timeout));
        }

        match child.try_wait() {
            Ok(Some(status)) => {
                let stderr = close(stderr_task.take()).await;
                if status.success() {
                    return Ok(stderr);
                }
                return Err(command_failed(tool, &stderr, redactions));
            }
            Ok(None) => tokio::time::sleep(CANCEL_POLL).await,
            Err(error) => {
                terminate(&mut child).await;
                close(stderr_task.take()).await;
                return Err(io_error(
                    "backup.command-failed",
                    "No se pudo consultar el cliente de copia de seguridad",
                    error,
                )
                .with_detail("tool", tool));
            }
        }
    }
}

async fn terminate(child: &mut Child) {
    let _ = child.kill().await;
}

async fn close(task: Option<tokio::task::JoinHandle<String>>) -> String {
    match task {
        Some(task) => tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default(),
        None => String::new(),
    }
}

/// Directorio de trabajo temporal en el mismo sistema de archivos que el destino.
pub(crate) fn temp_dir(parent: &Path) -> AppResult<tempfile::TempDir> {
    tempfile::Builder::new()
        .prefix(".arka-backup-")
        .tempdir_in(parent)
        .map_err(|error| {
            io_error(
                "backup.destination-failed",
                "No se pudo preparar el directorio temporal del dump",
                error,
            )
        })
}

pub(crate) fn destination_parent(destination: &Path) -> &Path {
    destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// Comprueba si se puede sobrescribir y crea el directorio del destino.
pub(crate) fn prepare_destination(destination: &Path, overwrite: bool) -> AppResult<()> {
    if destination.is_dir() {
        return Err(DomainError::new(
            "backup.invalid-destination",
            "El destino del dump es una carpeta, no un archivo",
        )
        .with_detail("path", destination.display().to_string()));
    }
    if destination.exists() && !overwrite {
        return Err(destination_exists(destination));
    }
    let parent = destination_parent(destination);
    fs::create_dir_all(parent).map_err(|error| {
        io_error(
            "backup.destination-failed",
            "No se pudo crear la carpeta del dump",
            error,
        )
    })
}

/// Mueve el temporal al destino y devuelve tamaño y SHA-256.
pub(crate) async fn finalize(
    temp: PathBuf,
    destination: PathBuf,
    overwrite: bool,
) -> AppResult<(u64, String)> {
    tokio::task::spawn_blocking(move || finalize_sync(&temp, &destination, overwrite))
        .await
        .map_err(|error| {
            io_error(
                "backup.destination-failed",
                "La escritura del dump se interrumpió",
                error,
            )
        })?
}

/// Reemplaza el destino sin calcular el checksum (restauración de SQLite).
pub(crate) async fn move_into_place(
    temp: PathBuf,
    destination: PathBuf,
    overwrite: bool,
) -> AppResult<()> {
    tokio::task::spawn_blocking(move || move_sync(&temp, &destination, overwrite))
        .await
        .map_err(|error| {
            io_error(
                "backup.destination-failed",
                "La restauración se interrumpió",
                error,
            )
        })?
}

fn finalize_sync(temp: &Path, destination: &Path, overwrite: bool) -> AppResult<(u64, String)> {
    let bytes = fs::metadata(temp)
        .map_err(|error| {
            io_error(
                "backup.destination-failed",
                "No se pudo leer el tamaño del dump",
                error,
            )
        })?
        .len();
    let sha256 = sha256_file_sync(temp)?;
    move_sync(temp, destination, overwrite)?;
    Ok((bytes, sha256))
}

fn move_sync(temp: &Path, destination: &Path, overwrite: bool) -> AppResult<()> {
    if destination.exists() && !overwrite {
        return Err(destination_exists(destination));
    }
    #[cfg(windows)]
    if destination.exists() {
        fs::remove_file(destination).map_err(|error| {
            io_error(
                "backup.destination-failed",
                "No se pudo reemplazar el archivo anterior",
                error,
            )
        })?;
    }
    fs::rename(temp, destination).map_err(|error| {
        io_error(
            "backup.destination-failed",
            "No se pudo mover el archivo a su destino",
            error,
        )
    })
}

pub(crate) fn sha256_file_sync(path: &Path) -> AppResult<String> {
    let mut file = fs::File::open(path).map_err(|error| {
        io_error(
            "backup.destination-failed",
            "No se pudo abrir el dump para calcular su checksum",
            error,
        )
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|error| {
            io_error(
                "backup.destination-failed",
                "No se pudo leer el dump para calcular su checksum",
                error,
            )
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_18_1_redaction_hides_secrets_from_errors() {
        let text = "password=hunter2 host=db";
        assert_eq!(redact(text, &["hunter2"]), "password=<redactado> host=db");
    }

    #[test]
    fn f_18_1_destination_parent_falls_back_to_the_current_directory() {
        assert_eq!(destination_parent(Path::new("copia.sql")), Path::new("."));
        assert_eq!(
            destination_parent(Path::new("/tmp/copia.sql")),
            Path::new("/tmp")
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn f_18_1_cancellation_kills_the_child_and_leaves_no_temporary_files() {
        let directory = tempfile::tempdir().expect("dir");
        let tempdir = temp_dir(directory.path()).expect("temporal");
        let temp = tempdir.path().join("dump.tmp");

        let mut command = Command::new("sleep");
        command.arg("5").stdin(Stdio::null());
        let ctx = Ctx::new();
        let canceller = ctx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            canceller.cancel();
        });

        let started = Instant::now();
        let error = run(command, "sleep", Duration::from_secs(30), &ctx, &[])
            .await
            .expect_err("cancelado");

        assert_eq!(error.code(), "backup.cancelled");
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "no se espera al hijo: se mata"
        );
        drop(tempdir);
        assert!(!temp.exists(), "el temporal se borra al cancelar");
    }
}
