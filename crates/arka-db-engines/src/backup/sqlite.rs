// SPDX-License-Identifier: GPL-3.0-or-later

//! Dump y restauración de SQLite sin binarios externos (ADR-0012).
//!
//! El dump usa `VACUUM INTO` sobre un archivo temporal y la restauración usa la API de backup de
//! `rusqlite` hacia un temporal que después se renombra de forma atómica. La cancelación
//! interrumpe la operación con `sqlite3_interrupt`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use arka_db_core::backup::application::{BackupRunner, RestoreRunner};
use arka_db_core::backup::domain::{BackupArtifact, DumpFormat, DumpRequest, RestoreRequest};
use arka_db_core::connections::{ConnectionProfile, ConnectionSecrets};
use arka_db_core::shared::{AppResult, Clock, Ctx, DomainError};
use rusqlite::backup::{Backup, StepResult};
use rusqlite::{Connection, ErrorCode, OpenFlags};

use crate::backup::process::{
    cancelled, destination_parent, finalize, move_into_place, prepare_destination, temp_dir,
};
use crate::backup::settings::{resolve_destination, BackupSettings};

const CANCEL_POLL: Duration = Duration::from_millis(50);
const BACKUP_STEP_PAGES: i32 = 128;

/// Adaptador SQLite para `BackupRunner` y `RestoreRunner`.
pub struct SqliteBackup {
    clock: Arc<dyn Clock>,
    settings: BackupSettings,
}

impl SqliteBackup {
    pub fn new(clock: Arc<dyn Clock>, settings: BackupSettings) -> Self {
        Self { clock, settings }
    }
}

#[async_trait::async_trait]
impl BackupRunner for SqliteBackup {
    async fn dump(
        &self,
        profile: &ConnectionProfile,
        _secrets: &ConnectionSecrets,
        request: &DumpRequest,
        ctx: &Ctx,
    ) -> AppResult<BackupArtifact> {
        ensure_format(request.format())?;
        let source = sqlite_path(profile)?;
        if !Path::new(&source).is_file() {
            return Err(source_missing(Path::new(&source)));
        }

        let destination = resolve_destination(&self.settings, request.destination());
        prepare_destination(&destination, request.overwrite())?;
        let parent = destination_parent(&destination);
        let tempdir = temp_dir(parent)?;
        let temp = tempdir.path().join("dump.sqlite");

        let source_for_task = source.clone();
        let temp_for_task = temp.clone();
        let task_ctx = ctx.clone();
        tokio::task::spawn_blocking(move || {
            vacuum_into(&source_for_task, &temp_for_task, &task_ctx)
        })
        .await
        .map_err(|error| {
            DomainError::new("backup.dump-failed", "El dump de SQLite se interrumpió")
                .with_detail("cause", error.to_string())
        })??;

        let (bytes, sha256) = finalize(temp, destination.clone(), request.overwrite()).await?;
        BackupArtifact::new(
            destination.to_string_lossy().into_owned(),
            request.format(),
            bytes,
            sha256,
            self.clock.now(),
        )
    }
}

#[async_trait::async_trait]
impl RestoreRunner for SqliteBackup {
    async fn restore(
        &self,
        profile: &ConnectionProfile,
        _secrets: &ConnectionSecrets,
        request: &RestoreRequest,
        ctx: &Ctx,
    ) -> AppResult<()> {
        ensure_writable(profile)?;
        ensure_format(request.format())?;
        let source = PathBuf::from(request.source());
        if !source.is_file() {
            return Err(source_missing(&source));
        }

        let target = match request.destination() {
            Some(destination) => {
                ensure_sqlite_extension(Path::new(destination))?;
                PathBuf::from(destination)
            }
            None => PathBuf::from(sqlite_path(profile)?),
        };
        prepare_destination(&target, true)?;

        let parent = destination_parent(&target);
        let tempdir = temp_dir(parent)?;
        let temp = tempdir.path().join("restore.sqlite");

        let source_for_task = source.clone();
        let temp_for_task = temp.clone();
        let task_ctx = ctx.clone();
        tokio::task::spawn_blocking(move || {
            backup_database(&source_for_task, &temp_for_task, &task_ctx)
        })
        .await
        .map_err(|error| {
            DomainError::new(
                "backup.restore-failed",
                "La restauración de SQLite se interrumpió",
            )
            .with_detail("cause", error.to_string())
        })??;

        move_into_place(temp, target, true).await?;
        Ok(())
    }
}

fn sqlite_path(profile: &ConnectionProfile) -> AppResult<String> {
    profile
        .location()
        .sqlite_path()
        .map(|path| path.as_str().to_owned())
        .ok_or_else(|| {
            DomainError::new(
                "backup.invalid-location",
                "La conexión no apunta a un archivo SQLite",
            )
        })
}

fn ensure_format(format: DumpFormat) -> AppResult<()> {
    match format {
        DumpFormat::SqliteFile => Ok(()),
        DumpFormat::Sql | DumpFormat::PostgresCustom => Err(DomainError::new(
            "backup.format-unsupported",
            "SQLite usa el formato de archivo completo; el SQL portable todavía no está disponible",
        )
        .with_detail("format", format.label())
        .with_detail("engine", "SQLite")
        .with_detail("supported", "sqlite_file")),
    }
}

fn ensure_sqlite_extension(path: &Path) -> AppResult<()> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase);
    if extension
        .as_deref()
        .is_some_and(|extension| DumpFormat::SqliteFile.extensions().contains(&extension))
    {
        return Ok(());
    }
    Err(DomainError::new(
        "backup.extension-mismatch",
        "El destino de SQLite debe ser un archivo .sqlite, .sqlite3 o .db",
    )
    .with_detail("path", path.display().to_string()))
}

fn source_missing(path: &Path) -> DomainError {
    DomainError::new("backup.source-not-found", "El archivo de origen no existe")
        .with_detail("path", path.display().to_string())
}

fn ensure_writable(profile: &ConnectionProfile) -> AppResult<()> {
    if profile.read_only().is_locked() {
        return Err(DomainError::new(
            "backup.read-only",
            "La conexión está en solo lectura: desbloquea la sesión para restaurar",
        )
        .with_detail("connection", profile.id().as_str()));
    }
    Ok(())
}

fn vacuum_into(source: &str, destination: &Path, ctx: &Ctx) -> AppResult<()> {
    if ctx.is_cancelled() {
        return Err(cancelled());
    }

    let connection = Connection::open_with_flags(
        source,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| {
        sqlite_error(
            "backup.dump-failed",
            "No se pudo abrir la base SQLite",
            error,
            ctx,
        )
    })?;

    let _interrupt = InterruptGuard::start(connection.get_interrupt_handle(), ctx.clone());
    let destination = destination.to_string_lossy().into_owned();
    connection
        .execute("VACUUM INTO ?1", [destination])
        .map_err(|error| {
            sqlite_error(
                "backup.dump-failed",
                "No se pudo escribir el dump SQLite",
                error,
                ctx,
            )
        })?;
    Ok(())
}

fn backup_database(source: &Path, destination: &Path, ctx: &Ctx) -> AppResult<()> {
    let source = Connection::open_with_flags(
        source,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| {
        sqlite_error(
            "backup.restore-failed",
            "No se pudo abrir el dump SQLite",
            error,
            ctx,
        )
    })?;
    let mut target = Connection::open(destination).map_err(|error| {
        sqlite_error(
            "backup.restore-failed",
            "No se pudo preparar la base SQLite de destino",
            error,
            ctx,
        )
    })?;

    let backup = Backup::new(&source, &mut target).map_err(|error| {
        sqlite_error(
            "backup.restore-failed",
            "No se pudo iniciar la copia SQLite",
            error,
            ctx,
        )
    })?;

    loop {
        if ctx.is_cancelled() {
            return Err(cancelled());
        }
        match backup.step(BACKUP_STEP_PAGES).map_err(|error| {
            sqlite_error(
                "backup.restore-failed",
                "No se pudo restaurar el archivo SQLite",
                error,
                ctx,
            )
        })? {
            StepResult::Done => break,
            StepResult::More => {}
            StepResult::Busy | StepResult::Locked => std::thread::sleep(CANCEL_POLL),
            _ => std::thread::sleep(CANCEL_POLL),
        }
    }
    Ok(())
}

fn sqlite_error(code: &str, message: &str, error: rusqlite::Error, ctx: &Ctx) -> DomainError {
    if ctx.is_cancelled()
        || matches!(
            error.sqlite_error_code(),
            Some(ErrorCode::OperationInterrupted)
        )
    {
        return cancelled();
    }
    if matches!(
        error.sqlite_error_code(),
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
    ) {
        return DomainError::new(
            "sqlite.busy",
            "La base SQLite está ocupada por otra operación",
        )
        .with_detail("cause", error.to_string());
    }
    DomainError::new(code, message).with_detail("cause", error.to_string())
}

/// Hilo que interrumpe `VACUUM INTO` cuando el contexto se cancela.
struct InterruptGuard {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl InterruptGuard {
    fn start(interrupt: rusqlite::InterruptHandle, ctx: Ctx) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            while !thread_stop.load(Ordering::SeqCst) {
                if ctx.is_cancelled() {
                    interrupt.interrupt();
                    break;
                }
                std::thread::sleep(CANCEL_POLL);
            }
        });
        Self {
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for InterruptGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::backup::process::sha256_file_sync;
    use arka_db_core::backup::domain::{DumpContent, DumpScope};
    use arka_db_core::connections::{ConnectionId, ConnectionName, Environment, SqlitePath};
    use arka_db_core::shared::Timestamp;

    struct FixedClock;

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_unix_millis(1_000)
        }
    }

    fn profile(path: &Path, environment: Environment) -> ConnectionProfile {
        ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            SqlitePath::new(path.display().to_string()).expect("ruta"),
            environment,
        )
        .expect("perfil")
    }

    fn seed(path: &Path) {
        let connection = Connection::open(path).expect("abrir");
        connection
            .execute_batch(
                "CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
                 INSERT INTO customers (name) VALUES ('Ana'), ('Luis'), ('Marta');",
            )
            .expect("datos");
    }

    fn names(path: &Path) -> Vec<String> {
        let connection = Connection::open(path).expect("abrir");
        let mut statement = connection
            .prepare("SELECT name FROM customers ORDER BY id")
            .expect("consulta");
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .expect("filas");
        rows.map(|row| row.expect("valor")).collect()
    }

    fn dump_request(destination: &str) -> DumpRequest {
        DumpRequest::new(
            ConnectionId::new("conn-1").expect("id"),
            DumpScope::Database,
            None,
            Vec::new(),
            DumpContent::SchemaAndData,
            DumpFormat::SqliteFile,
            destination,
            false,
        )
        .expect("petición")
    }

    #[tokio::test]
    async fn f_18_1_sqlite_dump_and_restore_round_trip_with_checksum() {
        let directory = tempfile::tempdir().expect("dir");
        let source = directory.path().join("shop.sqlite");
        let backup = directory.path().join("copia.sqlite");
        seed(&source);

        let runner = SqliteBackup::new(Arc::new(FixedClock), BackupSettings::default());
        let shop = profile(&source, Environment::Dev);
        let artifact = runner
            .dump(
                &shop,
                &ConnectionSecrets::default(),
                &dump_request(backup.to_str().expect("ruta utf-8")),
                &Ctx::new(),
            )
            .await
            .expect("dump");

        assert!(artifact.bytes() > 0);
        assert_eq!(artifact.sha256().len(), 64);
        assert_eq!(
            artifact.sha256(),
            sha256_file_sync(&backup).expect("checksum")
        );
        assert_eq!(names(&backup), vec!["Ana", "Luis", "Marta"]);

        let connection = Connection::open(&source).expect("abrir");
        connection
            .execute_batch("DELETE FROM customers; INSERT INTO customers (name) VALUES ('Otra');")
            .expect("modificar");
        drop(connection);
        assert_eq!(names(&source), vec!["Otra"]);

        runner
            .restore(
                &shop,
                &ConnectionSecrets::default(),
                &RestoreRequest::new(
                    ConnectionId::new("conn-1").expect("id"),
                    backup.to_str().expect("ruta utf-8"),
                    DumpFormat::SqliteFile,
                    Some(source.to_str().expect("ruta utf-8").to_owned()),
                    None,
                )
                .expect("restore"),
                &Ctx::new(),
            )
            .await
            .expect("restaurar");

        assert_eq!(names(&source), vec!["Ana", "Luis", "Marta"]);
    }

    #[tokio::test]
    async fn f_18_1_cancelled_sqlite_dump_leaves_no_temporary_file() {
        let directory = tempfile::tempdir().expect("dir");
        let source = directory.path().join("shop.sqlite");
        let backup = directory.path().join("copia.sqlite");
        seed(&source);
        let profile = profile(&source, Environment::Dev);
        let runner = SqliteBackup::new(Arc::new(FixedClock), BackupSettings::default());
        let ctx = Ctx::new();
        ctx.cancel();

        let error = runner
            .dump(
                &profile,
                &ConnectionSecrets::default(),
                &dump_request(backup.to_str().expect("ruta utf-8")),
                &ctx,
            )
            .await
            .expect_err("cancelado");

        assert_eq!(error.code(), "backup.cancelled");
        assert!(!backup.exists(), "no se publica un archivo a medias");
        let leftovers: Vec<_> = std::fs::read_dir(directory.path())
            .expect("dir")
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".arka-backup-")
            })
            .collect();
        assert!(leftovers.is_empty(), "no queda el directorio temporal");
    }

    #[tokio::test]
    async fn f_18_1_sqlite_rejects_sql_format_and_locked_restore() {
        let directory = tempfile::tempdir().expect("dir");
        let source = directory.path().join("shop.sqlite");
        seed(&source);
        let runner = SqliteBackup::new(Arc::new(FixedClock), BackupSettings::default());
        let shop = profile(&source, Environment::Dev);

        let request = DumpRequest::new(
            ConnectionId::new("conn-1").expect("id"),
            DumpScope::Database,
            None,
            Vec::new(),
            DumpContent::SchemaAndData,
            DumpFormat::Sql,
            "/tmp/shop.sql",
            false,
        )
        .expect("petición");
        let error = runner
            .dump(&shop, &ConnectionSecrets::default(), &request, &Ctx::new())
            .await
            .expect_err("formato no soportado");
        assert_eq!(error.code(), "backup.format-unsupported");

        let restore = RestoreRequest::new(
            ConnectionId::new("conn-1").expect("id"),
            source.to_str().expect("ruta utf-8"),
            DumpFormat::SqliteFile,
            None,
            None,
        )
        .expect("restore");
        let error = runner
            .restore(
                &profile(&source, Environment::Prod),
                &ConnectionSecrets::default(),
                &restore,
                &Ctx::new(),
            )
            .await
            .expect_err("solo lectura");
        assert_eq!(error.code(), "backup.read-only");
    }
}
