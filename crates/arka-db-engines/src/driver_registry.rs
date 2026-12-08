// SPDX-License-Identifier: GPL-3.0-or-later

//! Registro estático de motores para el catálogo visual (F-19, ADR-0013).
//!
//! Un adaptador por protocolo: los motores de la misma familia comparten `protocol` y solo
//! difieren en dialecto y capacidades. El registro **no** anuncia como disponible un motor
//! sin adaptador en [`IMPLEMENTED_ENGINES`](crate::IMPLEMENTED_ENGINES): la comprobación se
//! hace al construir la instancia.

use arka_db_core::connections::EngineKind;
use arka_db_core::drivers::application::DriverRegistry;
use arka_db_core::drivers::domain::{
    Capability, DriverDescriptor, DriverSpec, DriverStatus, EngineCapabilities, EngineFamily,
};
use arka_db_core::shared::{AppResult, DomainError};

use crate::is_implemented;

/// Registro inmutable con los descriptores del catálogo.
#[derive(Debug, Clone)]
pub struct StaticDriverRegistry {
    drivers: Vec<DriverDescriptor>,
}

impl StaticDriverRegistry {
    /// Construye el catálogo y falla si un motor seleccionable no tiene adaptador real.
    pub fn try_new() -> AppResult<Self> {
        let drivers = descriptors()?;

        for driver in &drivers {
            if driver.is_selectable() && !backing_engine(driver.id()).is_some_and(is_implemented) {
                return Err(DomainError::new(
                    "drivers.not-implemented",
                    "Un motor disponible o en beta debe tener un adaptador registrado",
                )
                .with_detail("driver", driver.id()));
            }
        }

        Ok(Self { drivers })
    }
}

impl DriverRegistry for StaticDriverRegistry {
    fn list(&self) -> Vec<DriverDescriptor> {
        self.drivers.clone()
    }
}

/// Motor de [`IMPLEMENTED_ENGINES`] que respalda un descriptor seleccionable.
///
/// Los motores previstos quedan fuera de esta tabla a propósito: no hay adaptador todavía.
fn backing_engine(id: &str) -> Option<EngineKind> {
    match id {
        "postgres" => Some(EngineKind::Postgres),
        "mysql" => Some(EngineKind::MySql),
        "mariadb" => Some(EngineKind::MariaDb),
        "sqlite" => Some(EngineKind::Sqlite),
        "redis" => Some(EngineKind::Redis),
        "influxdb" => Some(EngineKind::InfluxDb),
        _ => None,
    }
}

fn postgres_capabilities() -> EngineCapabilities {
    EngineCapabilities::of(&[
        Capability::Sql,
        Capability::Schemas,
        Capability::MultipleDatabases,
        Capability::MaterializedViews,
        Capability::Routines,
        Capability::Triggers,
        Capability::Sequences,
        Capability::UserTypes,
        Capability::Explain,
        Capability::Cancellation,
        Capability::Transactions,
        Capability::Returning,
        Capability::Ddl,
        Capability::Backup,
    ])
}

fn mysql_capabilities() -> EngineCapabilities {
    EngineCapabilities::of(&[
        Capability::Sql,
        Capability::Schemas,
        Capability::MultipleDatabases,
        Capability::Routines,
        Capability::Triggers,
        Capability::Explain,
        Capability::Cancellation,
        Capability::Transactions,
        Capability::Ddl,
        Capability::Backup,
    ])
}

fn mariadb_capabilities() -> EngineCapabilities {
    mysql_capabilities()
        .with(Capability::Sequences)
        .with(Capability::Returning)
}

fn sqlite_capabilities() -> EngineCapabilities {
    EngineCapabilities::of(&[
        Capability::Sql,
        Capability::Triggers,
        Capability::Explain,
        Capability::Cancellation,
        Capability::Transactions,
        Capability::Returning,
        Capability::Ddl,
        Capability::Backup,
    ])
}

fn redis_capabilities() -> EngineCapabilities {
    EngineCapabilities::of(&[
        Capability::MultipleDatabases,
        Capability::Transactions,
        Capability::Keyspace,
    ])
}

fn influxdb_capabilities() -> EngineCapabilities {
    EngineCapabilities::of(&[Capability::MultipleDatabases])
}

fn descriptors() -> AppResult<Vec<DriverDescriptor>> {
    Ok(vec![
        // Adaptadores reales de esta build.
        DriverDescriptor::new(
            DriverSpec::new(
                "postgres",
                "PostgreSQL",
                EngineFamily::Relational,
                DriverStatus::Available,
            )
            .protocol("postgres-wire")
            .default_port(5432)
            .min_version("12")
            .transports(&["tcp", "tls", "ssh"])
            .auth(&["password"])
            .capabilities(postgres_capabilities()),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "mysql",
                "MySQL",
                EngineFamily::Relational,
                DriverStatus::Available,
            )
            .protocol("mysql-wire")
            .default_port(3306)
            .min_version("8.0")
            .transports(&["tcp", "tls", "ssh"])
            .auth(&["password"])
            .capabilities(mysql_capabilities()),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "mariadb",
                "MariaDB",
                EngineFamily::Relational,
                DriverStatus::Available,
            )
            .protocol("mysql-wire")
            .default_port(3306)
            .min_version("10.5")
            .transports(&["tcp", "tls", "ssh"])
            .auth(&["password"])
            .capabilities(mariadb_capabilities()),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "sqlite",
                "SQLite",
                EngineFamily::File,
                DriverStatus::Available,
            )
            .protocol("sqlite")
            .min_version("3.35")
            .transports(&["file"])
            .auth(&["none"])
            .capabilities(sqlite_capabilities()),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "redis",
                "Redis",
                EngineFamily::KeyValue,
                DriverStatus::Available,
            )
            .protocol("redis")
            .default_port(6379)
            .min_version("6.0")
            .transports(&["tcp", "tls", "ssh"])
            .auth(&["password", "token", "none"])
            .capabilities(redis_capabilities()),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "influxdb",
                "InfluxDB",
                EngineFamily::TimeSeries,
                DriverStatus::Beta,
            )
            .protocol("http")
            .default_port(8086)
            .min_version("2.0")
            .transports(&["http", "tls"])
            .auth(&["token"])
            .capabilities(influxdb_capabilities()),
        )?,
        // Hojas de ruta: aparecen en el catálogo, no se pueden seleccionar.
        DriverDescriptor::new(
            DriverSpec::new(
                "sqlserver",
                "SQL Server",
                EngineFamily::Relational,
                DriverStatus::Planned,
            )
            .protocol("native")
            .default_port(1433)
            .min_version("2017")
            .transports(&["tcp", "tls"])
            .auth(&["password"]),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "mongodb",
                "MongoDB",
                EngineFamily::Document,
                DriverStatus::Planned,
            )
            .protocol("native")
            .default_port(27017)
            .min_version("4.4")
            .transports(&["tcp", "tls", "ssh"])
            .auth(&["password"]),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "cockroachdb",
                "CockroachDB",
                EngineFamily::Relational,
                DriverStatus::Planned,
            )
            .protocol("postgres-wire")
            .default_port(26257)
            .min_version("21.1")
            .transports(&["tcp", "tls"])
            .auth(&["password"]),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "timescaledb",
                "TimescaleDB",
                EngineFamily::Relational,
                DriverStatus::Planned,
            )
            .protocol("postgres-wire")
            .default_port(5432)
            .min_version("2.0")
            .transports(&["tcp", "tls", "ssh"])
            .auth(&["password"]),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "yugabytedb",
                "YugabyteDB",
                EngineFamily::Relational,
                DriverStatus::Planned,
            )
            .protocol("postgres-wire")
            .default_port(5433)
            .min_version("2.0")
            .transports(&["tcp", "tls"])
            .auth(&["password"]),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "redshift",
                "Amazon Redshift",
                EngineFamily::Analytics,
                DriverStatus::Planned,
            )
            .protocol("postgres-wire")
            .default_port(5439)
            .min_version("2021")
            .transports(&["tcp", "tls"])
            .auth(&["password"]),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "greenplum",
                "Greenplum",
                EngineFamily::Analytics,
                DriverStatus::Planned,
            )
            .protocol("postgres-wire")
            .default_port(5432)
            .min_version("6.0")
            .transports(&["tcp", "tls", "ssh"])
            .auth(&["password"]),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "questdb",
                "QuestDB",
                EngineFamily::TimeSeries,
                DriverStatus::Planned,
            )
            .protocol("postgres-wire")
            .default_port(8812)
            .min_version("7.0")
            .transports(&["tcp", "tls"])
            .auth(&["password", "none"]),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "tidb",
                "TiDB",
                EngineFamily::Relational,
                DriverStatus::Planned,
            )
            .protocol("mysql-wire")
            .default_port(4000)
            .min_version("5.0")
            .transports(&["tcp", "tls"])
            .auth(&["password"]),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "oceanbase",
                "OceanBase",
                EngineFamily::Relational,
                DriverStatus::Planned,
            )
            .protocol("mysql-wire")
            .default_port(2881)
            .min_version("4.0")
            .transports(&["tcp", "tls"])
            .auth(&["password"]),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "singlestore",
                "SingleStore",
                EngineFamily::Analytics,
                DriverStatus::Planned,
            )
            .protocol("mysql-wire")
            .default_port(3306)
            .min_version("7.0")
            .transports(&["tcp", "tls"])
            .auth(&["password"]),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "planetscale",
                "PlanetScale",
                EngineFamily::Relational,
                DriverStatus::Planned,
            )
            .protocol("mysql-wire")
            .default_port(3306)
            .transports(&["tcp", "tls"])
            .auth(&["password", "token"]),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "duckdb",
                "DuckDB",
                EngineFamily::Analytics,
                DriverStatus::Planned,
            )
            .protocol("native")
            .min_version("0.9")
            .transports(&["file"])
            .auth(&["none"]),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "clickhouse",
                "ClickHouse",
                EngineFamily::Analytics,
                DriverStatus::Planned,
            )
            .protocol("http")
            .default_port(8123)
            .min_version("22.0")
            .transports(&["http", "tls"])
            .auth(&["password", "token", "none"]),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "cassandra",
                "Apache Cassandra",
                EngineFamily::KeyValue,
                DriverStatus::Planned,
            )
            .protocol("native")
            .default_port(9042)
            .min_version("3.11")
            .transports(&["tcp", "tls"])
            .auth(&["password", "none"]),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "scylla",
                "ScyllaDB",
                EngineFamily::KeyValue,
                DriverStatus::Planned,
            )
            .protocol("native")
            .default_port(9042)
            .min_version("5.0")
            .transports(&["tcp", "tls"])
            .auth(&["password", "none"]),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "couchbase",
                "Couchbase",
                EngineFamily::Document,
                DriverStatus::Planned,
            )
            .protocol("http")
            .default_port(8091)
            .min_version("7.0")
            .transports(&["http", "tls"])
            .auth(&["password"]),
        )?,
        DriverDescriptor::new(
            DriverSpec::new(
                "elasticsearch",
                "Elasticsearch",
                EngineFamily::Search,
                DriverStatus::Planned,
            )
            .protocol("http")
            .default_port(9200)
            .min_version("8.0")
            .transports(&["http", "tls"])
            .auth(&["password", "token"]),
        )?,
        DriverDescriptor::new(
            DriverSpec::new("neo4j", "Neo4j", EngineFamily::Graph, DriverStatus::Planned)
                .protocol("native")
                .default_port(7687)
                .min_version("5.0")
                .transports(&["tcp", "tls"])
                .auth(&["password"]),
        )?,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::HashSet;

    use crate::IMPLEMENTED_ENGINES;

    fn registry() -> StaticDriverRegistry {
        StaticDriverRegistry::try_new().expect("el registro estático es válido")
    }

    fn driver(registry: &StaticDriverRegistry, id: &str) -> DriverDescriptor {
        registry
            .drivers
            .iter()
            .find(|driver| driver.id() == id)
            .unwrap_or_else(|| panic!("falta el motor {id}"))
            .clone()
    }

    #[test]
    fn f_19_4_every_selectable_driver_has_an_implemented_engine() {
        let registry = registry();
        let mut selectable = 0;

        for descriptor in &registry.drivers {
            if descriptor.is_selectable() {
                selectable += 1;
                let engine = backing_engine(descriptor.id())
                    .unwrap_or_else(|| panic!("{} no tiene motor de respaldo", descriptor.id()));
                assert!(
                    is_implemented(engine),
                    "{} se anuncia como seleccionable sin adaptador",
                    descriptor.id()
                );
            }
        }

        assert_eq!(selectable, 6, "hay seis adaptadores reales en esta build");
    }

    #[test]
    fn f_19_4_planned_drivers_are_not_selectable_and_have_no_adapter() {
        let registry = registry();
        let planned: Vec<&DriverDescriptor> = registry
            .drivers
            .iter()
            .filter(|driver| driver.status() == DriverStatus::Planned)
            .collect();

        assert!(!planned.is_empty());
        for descriptor in planned {
            assert!(
                !descriptor.is_selectable(),
                "{} es previsto y no debe poder seleccionarse",
                descriptor.id()
            );
            assert!(
                backing_engine(descriptor.id()).is_none(),
                "{} es previsto pero tiene un adaptador",
                descriptor.id()
            );
        }
    }

    #[test]
    fn f_19_1_catalog_lists_the_real_engines() {
        let registry = registry();

        for id in [
            "postgres", "mysql", "mariadb", "sqlite", "redis", "influxdb",
        ] {
            assert!(
                registry.drivers.iter().any(|driver| driver.id() == id),
                "falta el motor real {id}"
            );
        }

        assert_eq!(
            driver(&registry, "influxdb").status(),
            DriverStatus::Beta,
            "InfluxDB solo expone catálogo por ahora"
        );
        assert!(is_implemented(EngineKind::InfluxDb));
    }

    #[test]
    fn f_19_5_catalog_targets_between_twenty_and_thirty_native_engines() {
        let registry = registry();

        assert!(
            (20..=30).contains(&registry.drivers.len()),
            "el catálogo debe apuntar a 20–30 motores, tiene {}",
            registry.drivers.len()
        );
    }

    #[test]
    fn f_19_1_driver_ids_are_unique() {
        let registry = registry();
        let unique: HashSet<&str> = registry.drivers.iter().map(|driver| driver.id()).collect();

        assert_eq!(unique.len(), registry.drivers.len());
    }

    #[test]
    fn f_19_4_engines_with_the_same_protocol_share_the_wire_format() {
        let registry = registry();

        for id in [
            "cockroachdb",
            "timescaledb",
            "yugabytedb",
            "redshift",
            "greenplum",
            "questdb",
        ] {
            assert_eq!(
                driver(&registry, id).protocol(),
                Some("postgres-wire"),
                "{id} debe compartir el protocolo PostgreSQL"
            );
        }

        for id in ["tidb", "oceanbase", "singlestore", "planetscale"] {
            assert_eq!(
                driver(&registry, id).protocol(),
                Some("mysql-wire"),
                "{id} debe compartir el protocolo MySQL"
            );
        }
    }

    #[test]
    fn f_19_3_capabilities_describe_the_real_engines() {
        let registry = registry();

        let postgres = driver(&registry, "postgres").capabilities();
        assert!(postgres.has(Capability::Sql));
        assert!(postgres.has(Capability::Schemas));
        assert!(postgres.has(Capability::Transactions));
        assert!(postgres.has(Capability::Returning));
        assert!(postgres.has(Capability::Ddl));
        assert!(!postgres.has(Capability::Keyspace));

        let maria = driver(&registry, "mariadb").capabilities();
        assert!(maria.has(Capability::Sequences));
        assert!(!driver(&registry, "mysql")
            .capabilities()
            .has(Capability::Sequences));

        let sqlite = driver(&registry, "sqlite").capabilities();
        assert!(sqlite.has(Capability::Sql));
        assert!(sqlite.has(Capability::Backup));
        assert!(!sqlite.has(Capability::Schemas));

        let redis = driver(&registry, "redis").capabilities();
        assert!(redis.has(Capability::Keyspace));
        assert!(!redis.has(Capability::Sql));

        let influx = driver(&registry, "influxdb").capabilities();
        assert!(!influx.has(Capability::Sql));
    }

    #[test]
    fn f_19_4_implemented_engines_match_the_selectable_descriptors() {
        let registry = registry();
        let backed: Vec<EngineKind> = registry
            .drivers
            .iter()
            .filter_map(|d| backing_engine(d.id()))
            .collect();

        for engine in IMPLEMENTED_ENGINES {
            assert!(
                backed.contains(engine),
                "IMPLEMENTED_ENGINES anuncia {engine:?} sin descriptor seleccionable"
            );
        }
    }
}
