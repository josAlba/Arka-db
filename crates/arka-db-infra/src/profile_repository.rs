// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::local_store;
use arka_db_core::connections::application::{ConnectionReader, ConnectionWriter};
use arka_db_core::connections::{
    Appearance, ConnectionGroup, ConnectionId, ConnectionLocation, ConnectionName,
    ConnectionProfile, EngineKind, Environment, EnvironmentLabel, ReadOnlyPolicy, ServerTarget,
    SqlitePath, SshAuth, SshTunnel, TlsMode,
};
use arka_db_core::shared::{AppResult, DomainError};
use rusqlite::{params, Connection, ErrorCode, OptionalExtension};

/// Repositorio local de perfiles en SQLite. Nunca guarda secretos.
pub struct SqliteProfileRepository {
    connection: Arc<Mutex<Connection>>,
}

impl SqliteProfileRepository {
    pub fn open(path: impl AsRef<Path>) -> AppResult<Self> {
        let connection = local_store::open(path).map_err(|error| storage("open", error))?;
        Self::initialize(connection)
    }

    pub fn in_memory() -> AppResult<Self> {
        let connection = local_store::open_in_memory().map_err(|error| storage("open", error))?;
        Self::initialize(connection)
    }

    fn initialize(connection: Connection) -> AppResult<Self> {
        connection
            .execute_batch(
                "PRAGMA foreign_keys = ON;
                 CREATE TABLE IF NOT EXISTS connection_profiles (
                     id          TEXT PRIMARY KEY,
                     name        TEXT NOT NULL UNIQUE,
                     engine      TEXT NOT NULL,
                     location    TEXT NOT NULL,
                     username    TEXT,
                     environment TEXT NOT NULL,
                     read_only   INTEGER NOT NULL
                 );",
            )
            .map_err(|error| storage("migrate", error))?;
        add_missing_columns(&connection)?;
        migrate_environment_values(&connection)?;

        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
        })
    }

    fn lock(&self) -> AppResult<MutexGuard<'_, Connection>> {
        self.connection.lock().map_err(|_| {
            DomainError::new(
                "connections.storage-poisoned",
                "El almacén local de conexiones no está disponible",
            )
        })
    }
}

/// Columnas añadidas después de la primera versión del almacén.
const ADDED_COLUMNS: [(&str, &str); 11] = [
    ("tls", "TEXT"),
    ("ssh_host", "TEXT"),
    ("ssh_port", "INTEGER"),
    ("ssh_user", "TEXT"),
    ("ssh_auth", "TEXT"),
    ("ssh_key", "TEXT"),
    ("color", "TEXT"),
    ("icon", "TEXT"),
    ("group_name", "TEXT"),
    ("favorite", "INTEGER NOT NULL DEFAULT 0"),
    ("environment_label", "TEXT"),
];

fn add_missing_columns(connection: &Connection) -> AppResult<()> {
    for (name, kind) in ADDED_COLUMNS {
        let exists: bool = connection
            .query_row(
                "SELECT COUNT(*) > 0 FROM pragma_table_info('connection_profiles') WHERE name = ?1",
                [name],
                |row| row.get(0),
            )
            .map_err(|error| storage("migrate", error))?;
        if !exists {
            // Nombre y tipo salen de la constante, no de entrada externa.
            connection
                .execute_batch(&format!(
                    "ALTER TABLE connection_profiles ADD COLUMN {name} {kind}"
                ))
                .map_err(|error| storage("migrate", error))?;
        }
    }
    Ok(())
}

/// Normaliza los entornos guardados por versiones anteriores a los valores canónicos del SDD.
fn migrate_environment_values(connection: &Connection) -> AppResult<()> {
    connection
        .execute_batch(
            "UPDATE connection_profiles SET environment = 'development' WHERE environment = 'dev';
             UPDATE connection_profiles SET environment = 'production' WHERE environment = 'prod';",
        )
        .map_err(|error| storage("migrate", error))?;
    Ok(())
}

fn write_options(connection: &Connection, profile: &ConnectionProfile) -> AppResult<()> {
    let ssh = profile.ssh();
    let (auth, key) = match ssh.map(SshTunnel::auth) {
        None => (None, None),
        Some(SshAuth::Agent) => (Some("agent"), None),
        Some(SshAuth::KeyFile(path)) => (Some("key"), Some(path.as_str())),
        Some(SshAuth::Password) => (Some("password"), None),
    };
    let tls = match profile.tls() {
        TlsMode::Disable => "disable",
        TlsMode::Prefer => "prefer",
        TlsMode::Require => "require",
        TlsMode::VerifyFull => "verify-full",
    };
    connection
        .execute(
            "UPDATE connection_profiles
             SET tls = ?2, ssh_host = ?3, ssh_port = ?4, ssh_user = ?5, ssh_auth = ?6,
                 ssh_key = ?7, color = ?8, icon = ?9
             WHERE id = ?1",
            params![
                profile.id().as_str(),
                tls,
                ssh.map(SshTunnel::host),
                ssh.map(SshTunnel::port),
                ssh.map(SshTunnel::user),
                auth,
                key,
                profile.appearance().color(),
                profile.appearance().icon(),
            ],
        )
        .map_err(|error| storage("save", error))?;
    Ok(())
}

fn read_options(
    connection: &Connection,
    profile: ConnectionProfile,
) -> AppResult<ConnectionProfile> {
    type Options = (
        Option<String>,
        Option<String>,
        Option<u16>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        i64,
        Option<String>,
    );
    let (tls, host, port, user, auth, key, color, icon, group, favorite, environment_label): Options =
        connection
            .query_row(
                "SELECT tls, ssh_host, ssh_port, ssh_user, ssh_auth, ssh_key, color, icon,
                        group_name, favorite, environment_label
                 FROM connection_profiles WHERE id = ?1",
                [profile.id().as_str()],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                        row.get(7)?,
                        row.get(8)?,
                        row.get(9)?,
                        row.get(10)?,
                    ))
                },
            )
            .map_err(|error| storage("read", error))?;

    let ssh = match (host, port, user) {
        (Some(host), Some(port), Some(user)) => {
            let auth = match (auth.as_deref(), key) {
                (Some("key"), Some(path)) => SshAuth::KeyFile(path),
                (Some("password"), _) => SshAuth::Password,
                _ => SshAuth::Agent,
            };
            Some(SshTunnel::new(host, port, user, auth)?)
        }
        _ => None,
    };
    let tls = match tls.as_deref() {
        Some("prefer") => TlsMode::Prefer,
        Some("require") => TlsMode::Require,
        Some("verify-full") => TlsMode::VerifyFull,
        _ => TlsMode::Disable,
    };
    let group = group.map(ConnectionGroup::new).transpose()?;
    let environment_label = environment_label.map(EnvironmentLabel::new).transpose()?;
    Ok(profile
        .with_tls(tls)
        .with_ssh(ssh)
        .with_environment_label(environment_label)
        .with_appearance(Appearance::new(color, icon)?)
        .with_group(group)
        .with_favorite(favorite != 0))
}

impl ConnectionReader for SqliteProfileRepository {
    fn list(&self) -> AppResult<Vec<ConnectionProfile>> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT id, name, engine, location, username, environment, read_only
                 FROM connection_profiles
                 ORDER BY favorite DESC, name COLLATE NOCASE",
            )
            .map_err(|error| storage("list", error))?;

        let rows = statement
            .query_map([], stored_profile)
            .map_err(|error| storage("list", error))?;

        let mut profiles = Vec::new();
        for row in rows {
            let loaded = profile_from_stored(row.map_err(|error| storage("list", error))?)
                .and_then(|profile| read_options(&connection, profile));
            match loaded {
                Ok(profile) => profiles.push(profile),
                // #59: un perfil guardado antes de endurecer la validación del host no debe
                // impedir cargar el resto; sigue accesible por id para editarlo o borrarlo.
                Err(error) if is_legacy_invalid_host(&error) => continue,
                Err(error) => return Err(error),
            }
        }
        Ok(profiles)
    }

    fn find(&self, id: &ConnectionId) -> AppResult<Option<ConnectionProfile>> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT id, name, engine, location, username, environment, read_only
                 FROM connection_profiles
                 WHERE id = ?1",
            )
            .map_err(|error| storage("find", error))?;

        let stored = statement
            .query_row([id.as_str()], stored_profile)
            .optional()
            .map_err(|error| storage("find", error))?;

        stored
            .map(profile_from_stored)
            .transpose()?
            .map(|profile| read_options(&connection, profile))
            .transpose()
    }
}

impl ConnectionWriter for SqliteProfileRepository {
    fn update(&self, profile: &ConnectionProfile) -> AppResult<()> {
        let mut connection = self.lock()?;
        write_profile(
            &mut connection,
            "update",
            "UPDATE connection_profiles
             SET name = ?2, engine = ?3, location = ?4, username = ?5,
                 environment = ?6, read_only = ?7, group_name = ?8, favorite = ?9,
                 environment_label = ?10
             WHERE id = ?1",
            profile,
        )
    }

    fn save(&self, profile: &ConnectionProfile) -> AppResult<()> {
        let mut connection = self.lock()?;
        write_profile(
            &mut connection,
            "save",
            "INSERT INTO connection_profiles
                 (id, name, engine, location, username, environment, read_only,
                  group_name, favorite, environment_label)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            profile,
        )
    }

    fn delete(&self, id: &ConnectionId) -> AppResult<()> {
        let connection = self.lock()?;
        let deleted = connection
            .execute(
                "DELETE FROM connection_profiles WHERE id = ?1",
                [id.as_str()],
            )
            .map_err(|error| storage("delete", error))?;
        if deleted == 0 {
            return Err(not_found(id));
        }
        Ok(())
    }
}

/// Escribe el perfil y sus opciones (TLS, SSH, apariencia) en una sola transacción (#53): si
/// falla cualquiera de las dos sentencias, no queda un perfil a medias. Un `UPDATE` que no toca
/// ninguna fila es `connections.not-found`, no un no-op silencioso.
fn write_profile(
    connection: &mut Connection,
    stage: &'static str,
    sql: &str,
    profile: &ConnectionProfile,
) -> AppResult<()> {
    let transaction = connection
        .transaction()
        .map_err(|error| storage(stage, error))?;
    let written = transaction
        .execute(
            sql,
            params![
                profile.id().as_str(),
                profile.name().as_str(),
                engine_to_str(profile.engine()),
                profile.location().display_target(),
                profile
                    .location()
                    .server_target()
                    .and_then(|target| target.username()),
                environment_to_str(profile.environment()),
                i64::from(profile.read_only().is_locked()),
                profile.group().map(ConnectionGroup::as_str),
                i64::from(profile.favorite()),
                profile.environment_label().map(EnvironmentLabel::as_str),
            ],
        )
        .map_err(|error| match error {
            rusqlite::Error::SqliteFailure(inner, _)
                if inner.code == ErrorCode::ConstraintViolation =>
            {
                DomainError::new(
                    "connections.duplicate-name",
                    "Ya existe una conexión con ese nombre",
                )
                .with_detail("name", profile.name().as_str())
            }
            error => storage(stage, error),
        })?;
    if written == 0 {
        return Err(not_found(profile.id()));
    }
    write_options(&transaction, profile)?;
    transaction.commit().map_err(|error| storage(stage, error))
}

fn not_found(id: &ConnectionId) -> DomainError {
    DomainError::new("connections.not-found", "La conexión no existe")
        .with_detail("id", id.as_str())
}

type StoredProfile = (String, String, String, String, Option<String>, String, i64);

fn stored_profile(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredProfile> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
    ))
}

/// Errores de validación de host que solo puede producir un perfil heredado (#59).
fn is_legacy_invalid_host(error: &DomainError) -> bool {
    matches!(
        error.code(),
        "connections.invalid-host" | "connections.invalid-ssh"
    )
}

fn profile_from_stored(stored: StoredProfile) -> AppResult<ConnectionProfile> {
    let (id, name, engine, location, username, environment, read_only) = stored;
    let engine = engine_from_str(&engine)?;
    let location = match engine {
        EngineKind::Sqlite => ConnectionLocation::Sqlite {
            path: SqlitePath::new(location)?,
        },
        EngineKind::MySql
        | EngineKind::MariaDb
        | EngineKind::Redis
        | EngineKind::Postgres
        | EngineKind::InfluxDb => {
            let (host_port, database) = location
                .split_once('/')
                .map_or((location.as_str(), None), |(a, b)| (a, Some(b)));
            let (host, port) = host_port.rsplit_once(':').ok_or_else(|| {
                DomainError::new(
                    "connections.storage-error",
                    "El destino de red guardado no es válido",
                )
            })?;
            let target = ServerTarget::new(
                host,
                port.parse().map_err(|_| {
                    DomainError::new(
                        "connections.storage-error",
                        "El puerto guardado no es válido",
                    )
                })?,
                database.map(str::to_owned),
                username,
            )?;
            match engine {
                EngineKind::MySql => ConnectionLocation::MySql { target },
                EngineKind::MariaDb => ConnectionLocation::MariaDb { target },
                EngineKind::Redis => ConnectionLocation::Redis { target },
                EngineKind::Postgres => ConnectionLocation::Postgres { target },
                EngineKind::InfluxDb => ConnectionLocation::InfluxDb { target },
                _ => {
                    return Err(DomainError::new(
                        "connections.storage-error",
                        "El destino de red guardado no corresponde al motor",
                    )
                    .with_detail("engine", engine_to_str(engine)))
                }
            }
        }
        _ => {
            return Err(DomainError::new(
                "connections.storage-error",
                "La ubicación guardada no corresponde al motor",
            )
            .with_detail("engine", engine_to_str(engine)))
        }
    };

    ConnectionProfile::restore(
        ConnectionId::new(id)?,
        ConnectionName::new(name)?,
        engine,
        location,
        environment_from_str(&environment)?,
        if read_only != 0 {
            ReadOnlyPolicy::Locked
        } else {
            ReadOnlyPolicy::Writable
        },
    )
}

fn engine_to_str(engine: EngineKind) -> &'static str {
    match engine {
        EngineKind::Postgres => "postgres",
        EngineKind::MySql => "mysql",
        EngineKind::MariaDb => "mariadb",
        EngineKind::Sqlite => "sqlite",
        EngineKind::Redis => "redis",
        EngineKind::SqlServer => "sqlserver",
        EngineKind::MongoDb => "mongodb",
        EngineKind::InfluxDb => "influxdb",
    }
}

fn engine_from_str(value: &str) -> AppResult<EngineKind> {
    match value {
        "postgres" => Ok(EngineKind::Postgres),
        "mysql" => Ok(EngineKind::MySql),
        "mariadb" => Ok(EngineKind::MariaDb),
        "sqlite" => Ok(EngineKind::Sqlite),
        "redis" => Ok(EngineKind::Redis),
        "sqlserver" => Ok(EngineKind::SqlServer),
        "mongodb" => Ok(EngineKind::MongoDb),
        "influxdb" => Ok(EngineKind::InfluxDb),
        other => Err(DomainError::new(
            "connections.storage-error",
            "Motor desconocido en el almacén",
        )
        .with_detail("engine", other)),
    }
}

fn environment_to_str(environment: Environment) -> &'static str {
    match environment {
        Environment::Dev => "development",
        Environment::Test => "test",
        Environment::Staging => "staging",
        Environment::Prod => "production",
    }
}

fn environment_from_str(value: &str) -> AppResult<Environment> {
    match value {
        // Los nombres canónicos del SDD y los alias legados se aceptan al leer.
        "development" | "dev" => Ok(Environment::Dev),
        "test" => Ok(Environment::Test),
        "staging" => Ok(Environment::Staging),
        "production" | "prod" => Ok(Environment::Prod),
        other => Err(DomainError::new(
            "connections.storage-error",
            "Entorno desconocido en el almacén",
        )
        .with_detail("environment", other)),
    }
}

fn storage(context: &'static str, error: rusqlite::Error) -> DomainError {
    DomainError::new(
        "connections.storage-error",
        "No se pudo acceder al almacén local de conexiones",
    )
    .with_detail("context", context)
    .with_detail("cause", error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(id: &str, name: &str) -> ConnectionProfile {
        ConnectionProfile::sqlite(
            ConnectionId::new(id).expect("id"),
            ConnectionName::new(name).expect("name"),
            SqlitePath::new("/tmp/shop.db").expect("path"),
            Environment::Dev,
        )
        .expect("perfil")
    }

    #[test]
    fn f_01_5_repository_save_waits_for_a_concurrent_writer_of_the_local_store() {
        use crate::local_store::tests::{hold_write_lock, journal_mode, temp_store};

        let path = temp_store("profiles-concurrent");
        let repository = SqliteProfileRepository::open(&path).expect("repo");

        assert_eq!(journal_mode(&path), "wal");
        let blocker = hold_write_lock(&path, std::time::Duration::from_millis(200));
        let saved = repository.save(&profile("conn-1", "Tienda"));
        blocker.join().expect("bloqueador");

        saved.expect("sin database is locked");
    }

    /// #53 · Actualizar o borrar un id inexistente no es un no-op silencioso.
    #[test]
    fn f_01_5_update_and_delete_of_a_missing_id_return_not_found() {
        let repository = SqliteProfileRepository::in_memory().expect("repo");
        let missing = profile("conn-404", "Fantasma");

        let update = repository.update(&missing).expect_err("no existe");
        assert_eq!(update.code(), "connections.not-found");
        assert_eq!(
            update.details().get("id").map(String::as_str),
            Some("conn-404")
        );

        let delete = repository
            .delete(&ConnectionId::new("conn-404").expect("id"))
            .expect_err("no existe");
        assert_eq!(delete.code(), "connections.not-found");
    }

    /// Hace fallar la escritura de opciones (TLS/SSH/apariencia) con un trigger de prueba.
    fn break_options_writes(repository: &SqliteProfileRepository) {
        repository
            .lock()
            .expect("lock")
            .execute_batch(
                "CREATE TRIGGER fail_options BEFORE UPDATE OF tls ON connection_profiles
                 BEGIN SELECT RAISE(ABORT, 'opciones rotas'); END;",
            )
            .expect("trigger");
    }

    /// #53 · Perfil y opciones se guardan en una transacción: si fallan las opciones, no queda
    /// un perfil nuevo a medias ni una edición aplicada solo en parte.
    #[test]
    fn f_01_5_a_failure_writing_options_does_not_leave_a_half_saved_profile() {
        let repository = SqliteProfileRepository::in_memory().expect("repo");
        repository
            .save(&profile("conn-1", "Tienda"))
            .expect("save inicial");
        break_options_writes(&repository);

        repository
            .save(&profile("conn-2", "Almacén"))
            .expect_err("las opciones fallan");
        assert!(
            repository
                .find(&ConnectionId::new("conn-2").expect("id"))
                .expect("find")
                .is_none(),
            "el insert del perfil se revierte"
        );

        repository
            .update(&profile("conn-1", "Tienda renombrada"))
            .expect_err("las opciones fallan");
        let kept = repository
            .find(&ConnectionId::new("conn-1").expect("id"))
            .expect("find")
            .expect("existe");
        assert_eq!(
            kept.name().as_str(),
            "Tienda",
            "el update del perfil se revierte"
        );
    }

    /// #59 · Un perfil antiguo con un host que hoy no pasa la validación no tumba la lista:
    /// el resto de conexiones se cargan y el perfil inválido se puede seguir buscando por id
    /// (para editarlo o borrarlo), que devuelve el error de dominio.
    #[test]
    fn f_01_5_issue_59_a_legacy_invalid_host_does_not_break_the_list() {
        let repository = SqliteProfileRepository::in_memory().expect("repo");
        repository
            .save(&profile("conn-1", "Tienda"))
            .expect("save válido");
        repository
            .lock()
            .expect("lock")
            .execute(
                "INSERT INTO connection_profiles
                     (id, name, engine, location, username, environment, read_only)
                 VALUES ('conn-legacy', 'Legado', 'postgres', 'db host:5432/shop', 'app',
                         'dev', 0)",
                [],
            )
            .expect("fila heredada");

        let profiles = repository.list().expect("la lista sigue cargando");
        let names: Vec<_> = profiles.iter().map(|p| p.name().as_str()).collect();
        assert_eq!(names, vec!["Tienda"]);

        let legacy = repository
            .find(&ConnectionId::new("conn-legacy").expect("id"))
            .expect_err("host inválido");
        assert_eq!(legacy.code(), "connections.invalid-host");
    }

    #[test]
    fn f_01_5_repository_round_trips_profiles_in_name_order() {
        let repository = SqliteProfileRepository::in_memory().expect("repo");
        repository.save(&profile("conn-2", "Zeta")).expect("save");
        repository.save(&profile("conn-1", "Alfa")).expect("save");

        let profiles = repository.list().expect("list");
        assert_eq!(profiles.len(), 2);
        assert_eq!(profiles[0].name().as_str(), "Alfa");
        assert_eq!(profiles[1].name().as_str(), "Zeta");

        let found = repository
            .find(&ConnectionId::new("conn-1").expect("id"))
            .expect("find")
            .expect("exists");
        assert_eq!(found.id().as_str(), "conn-1");
        assert_eq!(found.location().display_target(), "/tmp/shop.db");
    }

    #[test]
    fn f_01_6_repository_round_trips_tunnel_tls_and_appearance() {
        let repository = SqliteProfileRepository::in_memory().expect("repo");
        let ssh = SshTunnel::new("bastion", 2222, "ana", SshAuth::KeyFile("/k".into()));
        let saved = profile("conn-1", "Tienda")
            .with_tls(TlsMode::Require)
            .with_ssh(Some(ssh.expect("ssh")));
        repository.save(&saved).expect("save");
        let colored = saved.with_appearance(
            Appearance::new(Some("#FF7A18".into()), Some("shop".into())).expect("aspecto"),
        );
        repository.update(&colored).expect("update");

        assert_eq!(repository.list().expect("list"), [colored]);
    }

    #[test]
    fn f_01_1_repository_rejects_duplicate_names() {
        let repository = SqliteProfileRepository::in_memory().expect("repo");
        repository.save(&profile("conn-1", "Tienda")).expect("save");

        let error = repository
            .save(&profile("conn-2", "Tienda"))
            .expect_err("duplicado");

        assert_eq!(error.code(), "connections.duplicate-name");
    }

    #[test]
    fn f_01_3_repository_round_trips_group_and_favorite() {
        let repository = SqliteProfileRepository::in_memory().expect("repo");
        let saved = profile("conn-1", "Tienda")
            .with_group(Some(ConnectionGroup::new("Clientes").expect("grupo")))
            .with_favorite(true);
        repository.save(&saved).expect("save");

        let found = repository
            .find(&ConnectionId::new("conn-1").expect("id"))
            .expect("find")
            .expect("existe");
        assert_eq!(found.group().map(ConnectionGroup::as_str), Some("Clientes"));
        assert!(found.favorite());
        assert_eq!(repository.list().expect("list"), [saved]);
    }

    #[test]
    fn f_01_3_repository_lists_favorites_first() {
        let repository = SqliteProfileRepository::in_memory().expect("repo");
        repository.save(&profile("conn-1", "Alfa")).expect("save");
        repository
            .save(&profile("conn-2", "Zeta").with_favorite(true))
            .expect("save");

        let profiles = repository.list().expect("list");
        assert_eq!(profiles[0].name().as_str(), "Zeta");
        assert_eq!(profiles[1].name().as_str(), "Alfa");
    }

    #[test]
    fn f_01_1_repository_update_replaces_the_whole_profile() {
        let repository = SqliteProfileRepository::in_memory().expect("repo");
        let saved = ConnectionProfile::postgres(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("name"),
            ServerTarget::new(
                "db.local",
                5432,
                Some("app".to_owned()),
                Some("ana".to_owned()),
            )
            .expect("target"),
            Environment::Dev,
        )
        .expect("perfil");
        repository.save(&saved).expect("save");

        let updated = ConnectionProfile::postgres(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda nueva").expect("name"),
            ServerTarget::new(
                "db2.local",
                5433,
                Some("app2".to_owned()),
                Some("luis".to_owned()),
            )
            .expect("target"),
            Environment::Staging,
        )
        .expect("perfil")
        .with_group(Some(ConnectionGroup::new("Clientes").expect("grupo")))
        .with_favorite(true)
        .with_read_only(ReadOnlyPolicy::Locked);
        repository.update(&updated).expect("update");

        let found = repository
            .find(&ConnectionId::new("conn-1").expect("id"))
            .expect("find")
            .expect("existe");
        assert_eq!(found.name().as_str(), "Tienda nueva");
        assert_eq!(
            found.location().server_target().map(ServerTarget::host),
            Some("db2.local")
        );
        assert_eq!(found.environment(), Environment::Staging);
        assert!(found.read_only().is_locked());
        assert_eq!(found.group().map(ConnectionGroup::as_str), Some("Clientes"));
        assert!(found.favorite());
    }

    #[test]
    fn f_01_3_repository_delete_removes_the_row() {
        let repository = SqliteProfileRepository::in_memory().expect("repo");
        repository.save(&profile("conn-1", "Tienda")).expect("save");

        repository
            .delete(&ConnectionId::new("conn-1").expect("id"))
            .expect("delete");

        assert!(repository
            .find(&ConnectionId::new("conn-1").expect("id"))
            .expect("find")
            .is_none());
        assert!(repository.list().expect("list").is_empty());
    }

    #[test]
    fn f_01_3_repository_never_loads_production_as_writable() {
        let repository = SqliteProfileRepository::in_memory().expect("repo");
        repository.save(&profile("conn-1", "Tienda")).expect("save");
        {
            let connection = repository.lock().expect("lock");
            connection
                .execute(
                    "UPDATE connection_profiles
                     SET environment = 'prod', read_only = 0
                     WHERE id = 'conn-1'",
                    [],
                )
                .expect("fila corrupta");
        }

        let found = repository
            .find(&ConnectionId::new("conn-1").expect("id"))
            .expect("find")
            .expect("existe");

        assert_eq!(found.environment(), Environment::Prod);
        assert!(
            found.read_only().is_locked(),
            "una fila corrupta no desbloquea producción al cargarla"
        );
    }

    #[test]
    fn f_01_3_repository_round_trips_environment_label_and_test_environment() {
        let repository = SqliteProfileRepository::in_memory().expect("repo");
        let label = EnvironmentLabel::new("QA").expect("etiqueta válida");
        let saved = profile("conn-1", "Tienda")
            .with_environment(Environment::Test)
            .with_environment_label(Some(label))
            .with_read_only_override(Some(true));
        repository.save(&saved).expect("save");

        let found = repository
            .find(&ConnectionId::new("conn-1").expect("id"))
            .expect("find")
            .expect("existe");

        assert_eq!(found.environment(), Environment::Test);
        assert_eq!(found.display_environment(), "QA");
        assert!(found.read_only().is_locked());

        let raw: String = repository
            .lock()
            .expect("lock")
            .query_row(
                "SELECT environment FROM connection_profiles WHERE id = 'conn-1'",
                [],
                |row| row.get(0),
            )
            .expect("environment");
        assert_eq!(raw, "test", "se persiste el valor canónico del entorno");
    }

    #[test]
    fn f_01_3_repository_migrates_legacy_environment_values() {
        let repository = SqliteProfileRepository::in_memory().expect("repo");
        repository
            .save(&profile("conn-1", "Antigua"))
            .expect("save");
        {
            let connection = repository.lock().expect("lock");
            connection
                .execute(
                    "UPDATE connection_profiles
                     SET environment = CASE id WHEN 'conn-1' THEN 'dev' END
                     WHERE id = 'conn-1'",
                    [],
                )
                .expect("fila legada");
            migrate_environment_values(&connection).expect("migración");
            let migrated: String = connection
                .query_row(
                    "SELECT environment FROM connection_profiles WHERE id = 'conn-1'",
                    [],
                    |row| row.get(0),
                )
                .expect("environment");
            assert_eq!(migrated, "development");
        }
        assert_eq!(
            Environment::Dev,
            environment_from_str("dev").expect("alias heredado")
        );
        assert_eq!(
            Environment::Prod,
            environment_from_str("prod").expect("alias heredado")
        );
    }

    #[test]
    fn f_01_3_environment_values_use_canonical_names_and_accept_legacy_ones() {
        assert_eq!(environment_to_str(Environment::Dev), "development");
        assert_eq!(environment_to_str(Environment::Test), "test");
        assert_eq!(environment_to_str(Environment::Staging), "staging");
        assert_eq!(environment_to_str(Environment::Prod), "production");

        for (raw, expected) in [
            ("dev", Environment::Dev),
            ("development", Environment::Dev),
            ("test", Environment::Test),
            ("staging", Environment::Staging),
            ("prod", Environment::Prod),
            ("production", Environment::Prod),
        ] {
            assert_eq!(
                environment_from_str(raw).expect("entorno válido"),
                expected,
                "valor {raw}"
            );
        }
    }

    #[test]
    fn f_01_3_repository_rejects_an_engine_location_mismatch() {
        let repository = SqliteProfileRepository::in_memory().expect("repo");
        repository.save(&profile("conn-1", "Tienda")).expect("save");
        {
            let connection = repository.lock().expect("lock");
            connection
                .execute(
                    "UPDATE connection_profiles
                     SET engine = 'sqlserver', location = 'db.local:1433'
                     WHERE id = 'conn-1'",
                    [],
                )
                .expect("fila incoherente");
        }

        let error = repository
            .find(&ConnectionId::new("conn-1").expect("id"))
            .expect_err("motor incoherente");

        assert_eq!(error.code(), "connections.storage-error");
    }
}
