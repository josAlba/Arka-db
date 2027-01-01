// SPDX-License-Identifier: GPL-3.0-or-later

//! Dump y restauración de PostgreSQL con `pg_dump`, `psql` y `pg_restore` (ADR-0012).

use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;

use arka_db_core::backup::application::{BackupRunner, RestoreRunner};
use arka_db_core::backup::domain::{
    BackupArtifact, DumpContent, DumpFormat, DumpRequest, DumpScope, RestoreRequest,
};
use arka_db_core::connections::{ConnectionProfile, ConnectionSecrets, ServerTarget, TlsMode};
use arka_db_core::shared::{AppResult, Clock, Ctx, DomainError};
use tokio::process::Command;

use crate::backup::process::{destination_parent, finalize, prepare_destination, run, temp_dir};
use crate::backup::secret::SecretFile;
use crate::backup::settings::{resolve_destination, BackupSettings};
use crate::backup::tool::{resolve_tool, PG_INSTALL};

/// Adaptador PostgreSQL para `BackupRunner` y `RestoreRunner`.
pub struct PostgresBackup {
    clock: Arc<dyn Clock>,
    settings: BackupSettings,
}

impl PostgresBackup {
    pub fn new(clock: Arc<dyn Clock>, settings: BackupSettings) -> Self {
        Self { clock, settings }
    }
}

#[async_trait::async_trait]
impl BackupRunner for PostgresBackup {
    async fn dump(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        request: &DumpRequest,
        ctx: &Ctx,
    ) -> AppResult<BackupArtifact> {
        ensure_dump_format(request.format())?;
        let target = target(profile)?;
        let database = target
            .database()
            .ok_or_else(|| database_missing("PostgreSQL"))?;
        let tool = resolve_tool("ARKA_PG_DUMP", &["pg_dump"], PG_INSTALL).await?;

        let destination = resolve_destination(&self.settings, request.destination());
        prepare_destination(&destination, request.overwrite())?;
        let parent = destination_parent(&destination);
        let tempdir = temp_dir(parent)?;
        let temp = tempdir
            .path()
            .join(format!("dump.{}", request.format().default_extension()));

        let credentials = credential_file(target, database, secrets)?;
        let args = pg_dump_args(request, target, database, &temp)?;
        let mut command = Command::new(&tool);
        command.args(&args);
        set_postgres_env(&mut command, profile, credentials.as_ref());
        command.stdin(Stdio::null());

        let redactions = secret_values(secrets);
        run(
            command,
            tool.to_string_lossy().as_ref(),
            self.settings.timeout,
            ctx,
            &redactions,
        )
        .await?;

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
impl RestoreRunner for PostgresBackup {
    async fn restore(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        request: &RestoreRequest,
        ctx: &Ctx,
    ) -> AppResult<()> {
        ensure_writable(profile)?;
        ensure_restore_format(request.format())?;
        let target = target(profile)?;
        let database = request
            .destination()
            .or_else(|| target.database())
            .ok_or_else(|| database_missing("PostgreSQL"))?;
        let source = Path::new(request.source());
        if !source.is_file() {
            return Err(source_missing(source));
        }

        let (env_var, candidates) = match request.format() {
            DumpFormat::Sql => ("ARKA_PSQL", &["psql"][..]),
            DumpFormat::PostgresCustom => ("ARKA_PG_RESTORE", &["pg_restore"][..]),
            DumpFormat::SqliteFile => return Err(unsupported_restore_format(request.format())),
        };
        let tool = resolve_tool(env_var, candidates, PG_INSTALL).await?;
        let credentials = credential_file(target, database, secrets)?;
        let args = pg_restore_args(request, target, database, source)?;

        let mut command = Command::new(&tool);
        command.args(&args);
        set_postgres_env(&mut command, profile, credentials.as_ref());
        command.stdin(Stdio::null());

        let redactions = secret_values(secrets);
        run(
            command,
            tool.to_string_lossy().as_ref(),
            self.settings.timeout,
            ctx,
            &redactions,
        )
        .await?;
        Ok(())
    }
}

fn target(profile: &ConnectionProfile) -> AppResult<&ServerTarget> {
    profile.location().server_target().ok_or_else(|| {
        DomainError::new(
            "backup.invalid-location",
            "La conexión PostgreSQL no tiene destino de red",
        )
    })
}

fn ensure_dump_format(format: DumpFormat) -> AppResult<()> {
    match format {
        DumpFormat::Sql | DumpFormat::PostgresCustom => Ok(()),
        DumpFormat::SqliteFile => Err(unsupported_dump_format(format)),
    }
}

fn ensure_restore_format(format: DumpFormat) -> AppResult<()> {
    match format {
        DumpFormat::Sql | DumpFormat::PostgresCustom => Ok(()),
        DumpFormat::SqliteFile => Err(unsupported_restore_format(format)),
    }
}

fn unsupported_dump_format(format: DumpFormat) -> DomainError {
    DomainError::new(
        "backup.format-unsupported",
        "El formato elegido no sirve para un dump de PostgreSQL",
    )
    .with_detail("format", format.label())
    .with_detail("engine", "PostgreSQL")
    .with_detail("supported", "sql|postgres_custom")
}

fn unsupported_restore_format(format: DumpFormat) -> DomainError {
    DomainError::new(
        "backup.format-unsupported",
        "El formato elegido no sirve para restaurar en PostgreSQL",
    )
    .with_detail("format", format.label())
    .with_detail("engine", "PostgreSQL")
    .with_detail("supported", "sql|postgres_custom")
}

fn database_missing(engine: &str) -> DomainError {
    DomainError::new(
        "backup.database-missing",
        "La conexión necesita una base de datos para el dump o la restauración",
    )
    .with_detail("engine", engine)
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

pub(crate) fn pg_dump_args(
    request: &DumpRequest,
    target: &ServerTarget,
    database: &str,
    output: &Path,
) -> AppResult<Vec<String>> {
    let format = match request.format() {
        DumpFormat::Sql => "--format=plain",
        DumpFormat::PostgresCustom => "--format=custom",
        DumpFormat::SqliteFile => return Err(unsupported_dump_format(request.format())),
    };

    let mut args = vec!["--no-password".to_owned(), format.to_owned()];
    match request.content() {
        DumpContent::Schema => args.push("--schema-only".to_owned()),
        DumpContent::Data => args.push("--data-only".to_owned()),
        DumpContent::SchemaAndData => {}
    }
    args.push(format!("--dbname={database}"));
    args.push(format!("--host={}", target.host()));
    args.push(format!("--port={}", target.port()));
    if let Some(username) = target.username() {
        args.push(format!("--username={username}"));
    }
    match request.scope() {
        DumpScope::Database => {}
        DumpScope::Schema => {
            let schema = request.schema().unwrap_or_default();
            args.push(format!("--schema={}", pg_pattern_ident(schema)));
        }
        DumpScope::Tables => {
            for table in request.tables() {
                let name = match request.schema() {
                    Some(schema) => {
                        format!("{}.{}", pg_pattern_ident(schema), pg_pattern_ident(table))
                    }
                    None => pg_pattern_ident(table),
                };
                args.push(format!("--table={name}"));
            }
        }
    }
    args.push(format!("--file={}", output.to_string_lossy()));
    Ok(args)
}

/// Nombre literal para los patrones de `pg_dump` (`--table`, `--schema`) (#71).
///
/// Sin comillas, `*`, `?` y `.` son comodines/separadores y un nombre como `clientes*`
/// volcaría otras tablas. Entre comillas dobles todo se compara literalmente; las comillas
/// internas se duplican.
pub(crate) fn pg_pattern_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

pub(crate) fn pg_restore_args(
    request: &RestoreRequest,
    target: &ServerTarget,
    database: &str,
    source: &Path,
) -> AppResult<Vec<String>> {
    let mut args = vec!["--no-password".to_owned()];
    match request.format() {
        // Todo o nada: un fallo a mitad no deja la base a medias. Y sin `.psqlrc`, que podría
        // cambiar el comportamiento o abrir su propia transacción.
        DumpFormat::Sql => args.extend([
            "--no-psqlrc".to_owned(),
            "--single-transaction".to_owned(),
            "--set=ON_ERROR_STOP=1".to_owned(),
        ]),
        DumpFormat::PostgresCustom => args.push("--exit-on-error".to_owned()),
        DumpFormat::SqliteFile => return Err(unsupported_restore_format(request.format())),
    }
    args.push(format!("--dbname={database}"));
    args.push(format!("--host={}", target.host()));
    args.push(format!("--port={}", target.port()));
    if let Some(username) = target.username() {
        args.push(format!("--username={username}"));
    }
    match request.format() {
        DumpFormat::Sql => args.push(format!("--file={}", source.to_string_lossy())),
        DumpFormat::PostgresCustom => args.push(source.to_string_lossy().into_owned()),
        DumpFormat::SqliteFile => return Err(unsupported_restore_format(request.format())),
    }
    Ok(args)
}

fn credential_file(
    target: &ServerTarget,
    database: &str,
    secrets: &ConnectionSecrets,
) -> AppResult<Option<SecretFile>> {
    let Some(password) = secrets.password.as_deref() else {
        return Ok(None);
    };
    let line = pgpass_line(target, database, password);
    Ok(Some(SecretFile::new(&line)?))
}

pub(crate) fn pgpass_line(target: &ServerTarget, database: &str, password: &str) -> String {
    let username = target.username().unwrap_or("*");
    format!(
        "{}:{}:{}:{}:{}\n",
        pgpass_escape(target.host()),
        target.port(),
        pgpass_escape(database),
        pgpass_escape(username),
        pgpass_escape(password)
    )
}

fn pgpass_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace(':', "\\:")
}

fn set_postgres_env(
    command: &mut Command,
    profile: &ConnectionProfile,
    credentials: Option<&SecretFile>,
) {
    match credentials {
        Some(credentials) => {
            command.env("PGPASSFILE", credentials.path());
        }
        None => {
            command.env_remove("PGPASSFILE");
        }
    }
    command.env("PGSSLMODE", pg_sslmode(profile.tls()));
    // Nunca se hereda una contraseña o un servicio del entorno del usuario.
    command.env_remove("PGPASSWORD");
    command.env_remove("PGSERVICE");
    command.env_remove("PGSERVICEFILE");
}

pub(crate) fn pg_sslmode(tls: TlsMode) -> &'static str {
    match tls {
        TlsMode::Disable => "disable",
        TlsMode::Prefer => "prefer",
        TlsMode::Require => "require",
        TlsMode::VerifyFull => "verify-full",
    }
}

fn secret_values(secrets: &ConnectionSecrets) -> Vec<&str> {
    secrets.password.as_deref().into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_core::backup::domain::DumpRequest;
    use arka_db_core::connections::{ConnectionId, ConnectionName, Environment, SqlitePath};
    use arka_db_core::shared::Timestamp;

    struct FixedClock;

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_unix_millis(1)
        }
    }

    fn target() -> ServerTarget {
        ServerTarget::new(
            "db.local",
            5432,
            Some("shop".to_owned()),
            Some("ana".to_owned()),
        )
        .expect("destino")
    }

    fn dump_request(format: DumpFormat, scope: DumpScope) -> DumpRequest {
        let (schema, tables) = match scope {
            DumpScope::Database => (None, Vec::new()),
            DumpScope::Schema => (Some("public".to_owned()), Vec::new()),
            DumpScope::Tables => (
                Some("public".to_owned()),
                vec!["customers".to_owned(), "orders".to_owned()],
            ),
        };
        DumpRequest::new(
            ConnectionId::new("conn-1").expect("id"),
            scope,
            schema,
            tables,
            DumpContent::Schema,
            format,
            format!("/tmp/shop.{}", format.default_extension()),
            false,
        )
        .expect("petición")
    }

    #[test]
    fn f_18_1_pg_dump_args_use_formats_scope_and_no_password_in_argv() {
        let request = dump_request(DumpFormat::PostgresCustom, DumpScope::Schema);
        let args = pg_dump_args(&request, &target(), "shop", Path::new("/tmp/dump.dump"))
            .expect("argumentos");

        assert!(args.contains(&"--format=custom".to_owned()));
        assert!(args.contains(&"--schema-only".to_owned()));
        assert!(args.contains(&"--dbname=shop".to_owned()));
        assert!(args.contains(&"--host=db.local".to_owned()));
        assert!(args.contains(&"--port=5432".to_owned()));
        assert!(args.contains(&"--username=ana".to_owned()));
        assert!(args.contains(&"--schema=\"public\"".to_owned()));
        assert!(args.contains(&"--file=/tmp/dump.dump".to_owned()));
        assert!(
            args.iter().all(|argument| !argument.contains("hunter2")),
            "la contraseña nunca viaja en argv"
        );
    }

    #[test]
    fn f_18_1_pg_dump_args_quote_each_table_as_its_own_argument() {
        let request = dump_request(DumpFormat::Sql, DumpScope::Tables);
        let args = pg_dump_args(&request, &target(), "shop", Path::new("/tmp/dump.sql"))
            .expect("argumentos");

        assert!(args.contains(&"--format=plain".to_owned()));
        assert!(args.contains(&"--table=\"public\".\"customers\"".to_owned()));
        assert!(args.contains(&"--table=\"public\".\"orders\"".to_owned()));
        assert!(args
            .iter()
            .all(|argument| !argument.starts_with("--table=.*")));
    }

    #[test]
    fn f_18_1_issue_71_pg_dump_patterns_match_names_literally() {
        let request = DumpRequest::new(
            ConnectionId::new("conn-1").expect("id"),
            DumpScope::Tables,
            Some("ventas.2024".to_owned()),
            vec!["clientes*".to_owned(), "dice \"hola\"?".to_owned()],
            DumpContent::Schema,
            DumpFormat::Sql,
            "/tmp/shop.sql",
            false,
        )
        .expect("petición");

        let args = pg_dump_args(&request, &target(), "shop", Path::new("/tmp/dump.sql"))
            .expect("argumentos");

        assert!(
            args.contains(&"--table=\"ventas.2024\".\"clientes*\"".to_owned()),
            "los comodines y el punto no se interpretan: {args:?}"
        );
        assert!(args.contains(&"--table=\"ventas.2024\".\"dice \"\"hola\"\"?\"".to_owned()));
        assert_eq!(pg_pattern_ident("a\"b"), "\"a\"\"b\"");
    }

    #[test]
    fn f_18_1_pgpass_line_escapes_separators_and_keeps_the_password_out_of_args() {
        let line = pgpass_line(&target(), "shop", "p:a\\ss");
        assert_eq!(line, "db.local:5432:shop:ana:p\\:a\\\\ss\n");

        let args = pg_dump_args(
            &dump_request(DumpFormat::Sql, DumpScope::Database),
            &target(),
            "shop",
            Path::new("/tmp/dump.sql"),
        )
        .expect("argumentos");
        assert!(args.iter().all(|argument| !argument.contains("p:a\\ss")));
    }

    #[test]
    fn f_18_1_pg_restore_args_use_psql_or_pg_restore() {
        let sql = RestoreRequest::new(
            ConnectionId::new("conn-1").expect("id"),
            "/tmp/shop.sql",
            DumpFormat::Sql,
            Some("shop_restore".to_owned()),
            None,
        )
        .expect("restore sql");
        let args = pg_restore_args(&sql, &target(), "shop_restore", Path::new("/tmp/shop.sql"))
            .expect("argumentos");
        assert!(args.contains(&"--set=ON_ERROR_STOP=1".to_owned()));
        assert!(args.contains(&"--single-transaction".to_owned()));
        assert!(args.contains(&"--no-psqlrc".to_owned()));
        assert!(args.contains(&"--file=/tmp/shop.sql".to_owned()));
        assert!(args.contains(&"--dbname=shop_restore".to_owned()));

        let custom = RestoreRequest::new(
            ConnectionId::new("conn-1").expect("id"),
            "/tmp/shop.dump",
            DumpFormat::PostgresCustom,
            None,
            None,
        )
        .expect("restore custom");
        let args = pg_restore_args(&custom, &target(), "shop", Path::new("/tmp/shop.dump"))
            .expect("argumentos");
        assert!(args.contains(&"--exit-on-error".to_owned()));
        assert!(args.contains(&"/tmp/shop.dump".to_owned()));
    }

    #[test]
    fn f_18_1_pg_sslmode_follows_the_profile() {
        assert_eq!(pg_sslmode(TlsMode::Disable), "disable");
        assert_eq!(pg_sslmode(TlsMode::Prefer), "prefer");
        assert_eq!(pg_sslmode(TlsMode::Require), "require");
        assert_eq!(pg_sslmode(TlsMode::VerifyFull), "verify-full");
    }

    #[tokio::test]
    async fn f_18_1_locked_profiles_reject_restore_before_running_anything() {
        let profile = ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            SqlitePath::new("/tmp/shop.sqlite").expect("ruta"),
            Environment::Prod,
        )
        .expect("perfil");
        let restore = RestoreRequest::new(
            ConnectionId::new("conn-1").expect("id"),
            "/tmp/shop.sql",
            DumpFormat::Sql,
            None,
            None,
        )
        .expect("restore");

        let error = PostgresBackup::new(Arc::new(FixedClock), BackupSettings::default())
            .restore(
                &profile,
                &ConnectionSecrets::default(),
                &restore,
                &Ctx::new(),
            )
            .await
            .expect_err("solo lectura");

        assert_eq!(error.code(), "backup.read-only");
    }
}
