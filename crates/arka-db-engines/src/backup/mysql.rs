// SPDX-License-Identifier: GPL-3.0-or-later

//! Dump y restauración de MySQL/MariaDB con `mysqldump`/`mariadb-dump` y `mysql`/`mariadb`.
//!
//! Las credenciales, el host y el modo TLS viajan por un `--defaults-extra-file` temporal; nunca
//! por `argv`.

use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;

use arka_db_core::backup::application::{BackupRunner, RestoreRunner};
use arka_db_core::backup::domain::{
    BackupArtifact, DumpContent, DumpFormat, DumpRequest, DumpScope, RestoreRequest,
};
use arka_db_core::connections::{
    ConnectionProfile, ConnectionSecrets, EngineKind, ServerTarget, TlsMode,
};
use arka_db_core::shared::{AppResult, Clock, Ctx, DomainError};
use tokio::process::Command;

use crate::backup::process::{destination_parent, finalize, prepare_destination, run, temp_dir};
use crate::backup::secret::SecretFile;
use crate::backup::settings::{resolve_destination, BackupSettings};
use crate::backup::tool::{resolve_tool, MySqlFlavor, MYSQL_INSTALL};
use crate::mysql::catalog::connect_cancellable;

/// Adaptador MySQL/MariaDB para `BackupRunner` y `RestoreRunner`.
pub struct MySqlBackup {
    clock: Arc<dyn Clock>,
    settings: BackupSettings,
}

impl MySqlBackup {
    pub fn new(clock: Arc<dyn Clock>, settings: BackupSettings) -> Self {
        Self { clock, settings }
    }
}

#[async_trait::async_trait]
impl BackupRunner for MySqlBackup {
    async fn dump(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        request: &DumpRequest,
        ctx: &Ctx,
    ) -> AppResult<BackupArtifact> {
        ensure_dump_format(request.format())?;
        let target = target(profile)?;
        let database =
            dump_database(request, target).ok_or_else(|| database_missing("MySQL/MariaDB"))?;
        let tool = dump_tool(profile.engine()).await?;

        let destination = resolve_destination(&self.settings, request.destination());
        prepare_destination(&destination, request.overwrite())?;
        let parent = destination_parent(&destination);
        let tempdir = temp_dir(parent)?;
        let temp = tempdir.path().join("dump.sql");

        let flavor = MySqlFlavor::detect(&tool).await;
        ensure_tls_available(flavor, target, profile.tls(), secrets, ctx).await?;
        let credentials = SecretFile::new(&defaults_content(
            target,
            secrets.password.as_deref(),
            profile.tls(),
            flavor,
        ))?;
        let args = mysqldump_args(request, database, &temp, credentials.path())?;

        let mut command = Command::new(&tool);
        command.args(&args);
        command.env_remove("MYSQL_PWD");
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
impl RestoreRunner for MySqlBackup {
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
            .ok_or_else(|| database_missing("MySQL/MariaDB"))?;
        let source = Path::new(request.source());
        if !source.is_file() {
            return Err(source_missing(source));
        }

        let tool = restore_tool(profile.engine()).await?;
        let flavor = MySqlFlavor::detect(&tool).await;
        ensure_tls_available(flavor, target, profile.tls(), secrets, ctx).await?;
        let credentials = SecretFile::new(&defaults_content(
            target,
            secrets.password.as_deref(),
            profile.tls(),
            flavor,
        ))?;
        let args = mysql_restore_args(database, credentials.path());

        let mut command = Command::new(&tool);
        command.args(&args);
        command.env_remove("MYSQL_PWD");
        let input = std::fs::File::open(source).map_err(|error| {
            DomainError::new(
                "backup.source-not-found",
                "No se pudo abrir el archivo de origen",
            )
            .with_detail("path", source.display().to_string())
            .with_detail("cause", error.to_string())
        })?;
        command.stdin(Stdio::from(input));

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
            "La conexión MySQL/MariaDB no tiene destino de red",
        )
    })
}

fn dump_database<'a>(request: &'a DumpRequest, target: &'a ServerTarget) -> Option<&'a str> {
    match request.scope() {
        DumpScope::Schema => request.schema(),
        DumpScope::Database | DumpScope::Tables => request.schema().or_else(|| target.database()),
    }
}

fn ensure_dump_format(format: DumpFormat) -> AppResult<()> {
    match format {
        DumpFormat::Sql => Ok(()),
        DumpFormat::PostgresCustom | DumpFormat::SqliteFile => Err(unsupported_format(format)),
    }
}

fn ensure_restore_format(format: DumpFormat) -> AppResult<()> {
    match format {
        DumpFormat::Sql => Ok(()),
        DumpFormat::PostgresCustom | DumpFormat::SqliteFile => Err(unsupported_format(format)),
    }
}

fn unsupported_format(format: DumpFormat) -> DomainError {
    DomainError::new(
        "backup.format-unsupported",
        "MySQL/MariaDB solo restaura y exporta SQL plano",
    )
    .with_detail("format", format.label())
    .with_detail("engine", "MySQL/MariaDB")
    .with_detail("supported", "sql")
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

async fn dump_tool(engine: EngineKind) -> AppResult<std::path::PathBuf> {
    match engine {
        EngineKind::MariaDb => {
            resolve_tool(
                "ARKA_MYSQL_DUMP",
                &["mariadb-dump", "mysqldump"],
                MYSQL_INSTALL,
            )
            .await
        }
        _ => {
            resolve_tool(
                "ARKA_MYSQL_DUMP",
                &["mysqldump", "mariadb-dump"],
                MYSQL_INSTALL,
            )
            .await
        }
    }
}

async fn restore_tool(engine: EngineKind) -> AppResult<std::path::PathBuf> {
    match engine {
        EngineKind::MariaDb => {
            resolve_tool("ARKA_MYSQL", &["mariadb", "mysql"], MYSQL_INSTALL).await
        }
        _ => resolve_tool("ARKA_MYSQL", &["mysql", "mariadb"], MYSQL_INSTALL).await,
    }
}

/// El cliente de MariaDB no sabe exigir TLS sin verificar el certificado: si el servidor no lo
/// ofrece, sigue en claro sin avisar. En modo «requerir» se comprueba antes con la conexión
/// propia, que sí falla, para no mandar los datos sin cifrar.
async fn ensure_tls_available(
    flavor: MySqlFlavor,
    target: &ServerTarget,
    tls: TlsMode,
    secrets: &ConnectionSecrets,
    ctx: &Ctx,
) -> AppResult<()> {
    if flavor != MySqlFlavor::MariaDb || tls != TlsMode::Require {
        return Ok(());
    }
    let (pool, connection) = connect_cancellable(target, tls, secrets, true, ctx).await?;
    drop(connection);
    let _ = pool.disconnect().await;
    Ok(())
}

pub(crate) fn defaults_content(
    target: &ServerTarget,
    password: Option<&str>,
    tls: TlsMode,
    flavor: MySqlFlavor,
) -> String {
    let mut content = String::from("[client]\n");
    content.push_str(&format!("host={}\n", option_value(target.host())));
    content.push_str(&format!("port={}\n", target.port()));
    if let Some(username) = target.username() {
        content.push_str(&format!("user={}\n", option_value(username)));
    }
    if let Some(password) = password {
        content.push_str(&format!("password={}\n", option_value(password)));
    }
    match flavor {
        MySqlFlavor::MySql => {
            content.push_str(&format!("ssl-mode={}\n", mysql_ssl_mode(tls)));
        }
        MySqlFlavor::MariaDb => content.push_str(mariadb_ssl_options(tls)),
    }
    content
}

/// `ssl-mode` no existe en los clientes de MariaDB: abortan con «unknown variable».
fn mariadb_ssl_options(tls: TlsMode) -> &'static str {
    match tls {
        TlsMode::Disable => "skip-ssl\n",
        TlsMode::Prefer | TlsMode::Require => "ssl=1\nssl-verify-server-cert=0\n",
        TlsMode::VerifyFull => "ssl=1\nssl-verify-server-cert=1\n",
    }
}

pub(crate) fn option_value(value: &str) -> String {
    let escaped = value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t");
    format!("\"{escaped}\"")
}

pub(crate) fn mysqldump_args(
    request: &DumpRequest,
    database: &str,
    output: &Path,
    defaults: &Path,
) -> AppResult<Vec<String>> {
    ensure_dump_format(request.format())?;
    // `--defaults-extra-file` debe ser la primera opción del cliente.
    let mut args = vec![
        format!("--defaults-extra-file={}", defaults.to_string_lossy()),
        "--single-transaction".to_owned(),
        "--triggers".to_owned(),
        "--no-tablespaces".to_owned(),
    ];
    // Rutinas y eventos pertenecen a la base completa; al elegir tablas se omiten.
    if request.scope() != DumpScope::Tables {
        args.push("--routines".to_owned());
        args.push("--events".to_owned());
    }
    match request.content() {
        DumpContent::Schema => args.push("--no-data".to_owned()),
        DumpContent::Data => args.push("--no-create-info".to_owned()),
        DumpContent::SchemaAndData => {}
    }
    args.push(format!("--result-file={}", output.to_string_lossy()));
    args.push(database.to_owned());
    if request.scope() == DumpScope::Tables {
        args.push("--tables".to_owned());
        args.extend(request.tables().iter().cloned());
    }
    Ok(args)
}

pub(crate) fn mysql_restore_args(database: &str, defaults: &Path) -> Vec<String> {
    vec![
        format!("--defaults-extra-file={}", defaults.to_string_lossy()),
        format!("--database={database}"),
    ]
}

pub(crate) fn mysql_ssl_mode(tls: TlsMode) -> &'static str {
    match tls {
        TlsMode::Disable => "DISABLED",
        TlsMode::Prefer => "PREFERRED",
        TlsMode::Require => "REQUIRED",
        TlsMode::VerifyFull => "VERIFY_IDENTITY",
    }
}

fn secret_values(secrets: &ConnectionSecrets) -> Vec<&str> {
    secrets.password.as_deref().into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_core::backup::domain::DumpRequest;
    use arka_db_core::connections::{
        ConnectionId, ConnectionName, EngineKind, Environment, SqlitePath,
    };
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
            3306,
            Some("shop".to_owned()),
            Some("ana".to_owned()),
        )
        .expect("destino")
    }

    fn dump_request() -> DumpRequest {
        DumpRequest::new(
            ConnectionId::new("conn-1").expect("id"),
            DumpScope::Tables,
            None,
            vec!["customers".to_owned(), "orders".to_owned()],
            DumpContent::Data,
            DumpFormat::Sql,
            "/tmp/shop.sql",
            false,
        )
        .expect("petición")
    }

    #[test]
    fn f_18_1_defaults_file_holds_the_password_and_never_the_argv() {
        let content = defaults_content(
            &target(),
            Some("p:a\"ss\\word"),
            TlsMode::Require,
            MySqlFlavor::MySql,
        );
        assert!(content.contains("[client]"));
        assert!(content.contains("host=\"db.local\""));
        assert!(content.contains("user=\"ana\""));
        assert!(content.contains("password=\"p:a\\\"ss\\\\word\""));
        assert!(content.contains("ssl-mode=REQUIRED"));

        let args = mysqldump_args(
            &dump_request(),
            "shop",
            Path::new("/tmp/dump.sql"),
            Path::new("/tmp/defaults.cnf"),
        )
        .expect("argumentos");
        assert_eq!(args[0], "--defaults-extra-file=/tmp/defaults.cnf");
        assert!(
            args.iter().all(|argument| !argument.contains("p:a")),
            "la contraseña queda fuera de argv"
        );
        assert!(args.contains(&"--no-create-info".to_owned()));
        assert!(args.contains(&"--result-file=/tmp/dump.sql".to_owned()));
        assert!(args.contains(&"--tables".to_owned()));
        assert!(args.contains(&"customers".to_owned()));
        assert!(args.contains(&"orders".to_owned()));
    }

    #[test]
    fn f_18_1_mariadb_clients_get_the_tls_options_they_understand() {
        let options = |tls| defaults_content(&target(), None, tls, MySqlFlavor::MariaDb);
        for tls in [
            TlsMode::Disable,
            TlsMode::Prefer,
            TlsMode::Require,
            TlsMode::VerifyFull,
        ] {
            assert!(!options(tls).contains("ssl-mode"), "{tls:?}");
        }
        assert!(options(TlsMode::Disable).contains("skip-ssl\n"));
        assert!(options(TlsMode::Prefer).contains("ssl=1\nssl-verify-server-cert=0\n"));
        assert!(options(TlsMode::VerifyFull).contains("ssl=1\nssl-verify-server-cert=1\n"));
    }

    #[test]
    fn f_18_1_mysql_ssl_mode_covers_every_tls_level() {
        assert_eq!(mysql_ssl_mode(TlsMode::Disable), "DISABLED");
        assert_eq!(mysql_ssl_mode(TlsMode::Prefer), "PREFERRED");
        assert_eq!(mysql_ssl_mode(TlsMode::Require), "REQUIRED");
        assert_eq!(mysql_ssl_mode(TlsMode::VerifyFull), "VERIFY_IDENTITY");
    }

    #[test]
    fn f_18_1_mysql_restore_uses_the_defaults_file_and_database() {
        let args = mysql_restore_args("shop_restore", Path::new("/tmp/defaults.cnf"));
        assert_eq!(args[0], "--defaults-extra-file=/tmp/defaults.cnf");
        assert!(args.contains(&"--database=shop_restore".to_owned()));
    }

    #[tokio::test]
    async fn f_18_1_locked_profiles_reject_mysql_restore_before_running_anything() {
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

        let error = MySqlBackup::new(Arc::new(FixedClock), BackupSettings::default())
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

    #[test]
    fn f_18_1_mysql_and_postgres_formats_are_declared_incompatible() {
        let error = ensure_dump_format(DumpFormat::PostgresCustom).unwrap_err();
        assert_eq!(error.code(), "backup.format-unsupported");
        assert_eq!(
            error.details().get("engine").map(String::as_str),
            Some("MySQL/MariaDB")
        );
        assert_eq!(EngineKind::MariaDb.display_name(), "MariaDB");
    }
}
