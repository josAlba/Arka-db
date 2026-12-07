// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use arka_db_core::connections::application::ConnectionRepository;
use arka_db_core::connections::{
    ConnectionId, ConnectionLocation, ConnectionName, ConnectionProfile, EngineKind, Environment,
    ReadOnlyPolicy, ServerTarget, SqlitePath,
};
use arka_db_core::shared::{AppResult, DomainError};
use rusqlite::{params, Connection, ErrorCode, OptionalExtension};

/// Repositorio local de perfiles en SQLite. Nunca guarda secretos.
pub struct SqliteProfileRepository {
    connection: Arc<Mutex<Connection>>,
}

impl SqliteProfileRepository {
    pub fn open(path: impl AsRef<Path>) -> AppResult<Self> {
        let connection = Connection::open(path).map_err(|error| storage("open", error))?;
        Self::initialize(connection)
    }

    pub fn in_memory() -> AppResult<Self> {
        let connection = Connection::open_in_memory().map_err(|error| storage("open", error))?;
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

impl ConnectionRepository for SqliteProfileRepository {
    fn save(&self, profile: &ConnectionProfile) -> AppResult<()> {
        let connection = self.lock()?;
        let target = profile.location().display_target();

        let result = connection.execute(
            "INSERT INTO connection_profiles
                 (id, name, engine, location, username, environment, read_only)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                profile.id().as_str(),
                profile.name().as_str(),
                engine_to_str(profile.engine()),
                target,
                profile
                    .location()
                    .server_target()
                    .and_then(|target| target.username()),
                environment_to_str(profile.environment()),
                i64::from(profile.read_only().is_locked()),
            ],
        );

        match result {
            Ok(_) => Ok(()),
            Err(rusqlite::Error::SqliteFailure(inner, _))
                if inner.code == ErrorCode::ConstraintViolation =>
            {
                Err(DomainError::new(
                    "connections.duplicate-name",
                    "Ya existe una conexión con ese nombre",
                )
                .with_detail("name", profile.name().as_str()))
            }
            Err(error) => Err(storage("save", error)),
        }
    }

    fn list(&self) -> AppResult<Vec<ConnectionProfile>> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT id, name, engine, location, username, environment, read_only
                 FROM connection_profiles
                 ORDER BY name COLLATE NOCASE",
            )
            .map_err(|error| storage("list", error))?;

        let rows = statement
            .query_map([], stored_profile)
            .map_err(|error| storage("list", error))?;

        let mut profiles = Vec::new();
        for row in rows {
            profiles.push(profile_from_stored(
                row.map_err(|error| storage("list", error))?,
            )?);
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

        stored.map(profile_from_stored).transpose()
    }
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
                _ => unreachable!(),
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
        Environment::Dev => "dev",
        Environment::Staging => "staging",
        Environment::Prod => "prod",
    }
}

fn environment_from_str(value: &str) -> AppResult<Environment> {
    match value {
        "dev" => Ok(Environment::Dev),
        "staging" => Ok(Environment::Staging),
        "prod" => Ok(Environment::Prod),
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
    fn f_01_1_repository_rejects_duplicate_names() {
        let repository = SqliteProfileRepository::in_memory().expect("repo");
        repository.save(&profile("conn-1", "Tienda")).expect("save");

        let error = repository
            .save(&profile("conn-2", "Tienda"))
            .expect_err("duplicado");

        assert_eq!(error.code(), "connections.duplicate-name");
    }
}
