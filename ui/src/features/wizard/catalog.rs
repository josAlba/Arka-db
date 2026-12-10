// SPDX-License-Identifier: GPL-3.0-or-later

//! Catálogo visual de motores (F-19): filtros, mapeo al `EngineKindDto` y capacidades.
//!
//! Solo `available` y `beta` se pueden elegir. Los `planned` se muestran para transparencia,
//! pero no son seleccionables ni habilitan el paso siguiente.

use crate::i18n::t;
use arka_db_contract::connection::EngineKindDto;
use arka_db_contract::driver::{
    DriverDescriptorDto, DriverStatusDto, EngineCapabilitiesDto, EngineFamilyDto,
};

/// Familias en orden estable para el filtro.
pub const FAMILIES: [EngineFamilyDto; 8] = [
    EngineFamilyDto::Relational,
    EngineFamilyDto::Document,
    EngineFamilyDto::KeyValue,
    EngineFamilyDto::Analytics,
    EngineFamilyDto::TimeSeries,
    EngineFamilyDto::File,
    EngineFamilyDto::Search,
    EngineFamilyDto::Graph,
];

/// Etiqueta visible de una familia.
pub fn family_label(family: EngineFamilyDto) -> &'static str {
    match family {
        EngineFamilyDto::Relational => t("wizard.family.relational"),
        EngineFamilyDto::Document => t("wizard.family.document"),
        EngineFamilyDto::KeyValue => t("wizard.family.key_value"),
        EngineFamilyDto::Analytics => t("wizard.family.analytics"),
        EngineFamilyDto::TimeSeries => t("wizard.family.time_series"),
        EngineFamilyDto::File => t("wizard.family.file"),
        EngineFamilyDto::Search => t("wizard.family.search"),
        EngineFamilyDto::Graph => t("wizard.family.graph"),
    }
}

/// Clave estable (la del contrato en minúsculas) para el `<select>`.
pub fn family_key(family: EngineFamilyDto) -> &'static str {
    match family {
        EngineFamilyDto::Relational => "relational",
        EngineFamilyDto::Document => "document",
        EngineFamilyDto::KeyValue => "keyvalue",
        EngineFamilyDto::Analytics => "analytics",
        EngineFamilyDto::TimeSeries => "timeseries",
        EngineFamilyDto::File => "file",
        EngineFamilyDto::Search => "search",
        EngineFamilyDto::Graph => "graph",
    }
}

pub fn family_from_key(key: &str) -> Option<EngineFamilyDto> {
    FAMILIES
        .iter()
        .copied()
        .find(|family| family_key(*family) == key)
}

/// Etiqueta visible del estado de madurez.
pub fn status_label(status: DriverStatusDto) -> &'static str {
    match status {
        DriverStatusDto::Available => t("wizard.status.available"),
        DriverStatusDto::Beta => "Beta",
        DriverStatusDto::Planned => t("wizard.status.planned"),
    }
}

/// Insignia de un driver concreto. Un motor en beta sin SQL (InfluxDB hoy) solo lista su catálogo
/// (buckets): la insignia lo dice para no prometer consultas ni datos que no existen (#77).
pub fn driver_status_label(driver: &DriverDescriptorDto) -> &'static str {
    if driver.status == DriverStatusDto::Beta && !driver.capabilities.sql {
        t("wizard.status.beta_catalog")
    } else {
        status_label(driver.status)
    }
}

/// Solo los motores probados o en beta se pueden elegir.
pub fn is_selectable(status: DriverStatusDto) -> bool {
    matches!(status, DriverStatusDto::Available | DriverStatusDto::Beta)
}

/// Driver id → motor del contrato. `None` para motores de hoja de ruta que aún no tienen
/// adaptador (CockroachDB, TimescaleDB…). `sqlserver`/`mongodb` se mapean para poder resaltar
/// una conexión existente, aunque su estado `planned` impide elegirlos.
pub fn engine_for_driver(id: &str) -> Option<EngineKindDto> {
    match id.to_ascii_lowercase().as_str() {
        "postgres" | "postgresql" => Some(EngineKindDto::Postgres),
        "mysql" => Some(EngineKindDto::Mysql),
        "mariadb" => Some(EngineKindDto::Mariadb),
        "sqlite" => Some(EngineKindDto::Sqlite),
        "redis" => Some(EngineKindDto::Redis),
        "influxdb" => Some(EngineKindDto::Influxdb),
        "sqlserver" => Some(EngineKindDto::Sqlserver),
        "mongodb" => Some(EngineKindDto::Mongodb),
        _ => None,
    }
}

/// Motor del contrato → driver id del catálogo (para resaltar el elegido).
pub fn driver_for_engine(engine: EngineKindDto) -> &'static str {
    match engine {
        EngineKindDto::Postgres => "postgres",
        EngineKindDto::Mysql => "mysql",
        EngineKindDto::Mariadb => "mariadb",
        EngineKindDto::Sqlite => "sqlite",
        EngineKindDto::Redis => "redis",
        EngineKindDto::Influxdb => "influxdb",
        EngineKindDto::Sqlserver => "sqlserver",
        EngineKindDto::Mongodb => "mongodb",
    }
}

/// Búsqueda por nombre o protocolo, sin distinguir mayúsculas.
pub fn matches_query(driver: &DriverDescriptorDto, needle: &str) -> bool {
    let needle = needle.trim().to_lowercase();
    needle.is_empty()
        || driver.name.to_lowercase().contains(&needle)
        || driver.protocol.to_lowercase().contains(&needle)
}

/// Filtra el catálogo por búsqueda, familia y estado; conserva el orden del backend.
pub fn visible<'a>(
    drivers: &'a [DriverDescriptorDto],
    needle: &str,
    family: Option<EngineFamilyDto>,
    status: Option<DriverStatusDto>,
) -> Vec<&'a DriverDescriptorDto> {
    drivers
        .iter()
        .filter(|driver| matches_query(driver, needle))
        .filter(|driver| family.is_none_or(|family| driver.family == family))
        .filter(|driver| status.is_none_or(|status| driver.status == status))
        .collect()
}

/// Monograma para los motores sin `EngineKindDto` (planned de hoja de ruta).
pub fn initials(name: &str) -> String {
    let mut words = name.split_whitespace();
    let Some(first) = words.next() else {
        return "?".to_owned();
    };
    let mut initials = String::new();
    initials.extend(first.chars().take(1));
    match words.next() {
        Some(second) => initials.extend(second.chars().take(1)),
        None => initials.extend(first.chars().skip(1).take(1)),
    }
    initials.to_uppercase()
}

/// Matriz de capacidades que se pinta como chips Sí/No en la ficha del motor (claves i18n).
type CapabilityCheck = fn(EngineCapabilitiesDto) -> bool;
pub const CAPABILITY_MATRIX: [(&str, CapabilityCheck); 15] = [
    ("wizard.cap.sql", |capabilities| capabilities.sql),
    ("wizard.cap.schemas", |capabilities| capabilities.schemas),
    ("wizard.cap.multiple_databases", |capabilities| {
        capabilities.multiple_databases
    }),
    ("wizard.cap.materialized_views", |capabilities| {
        capabilities.materialized_views
    }),
    ("wizard.cap.routines", |capabilities| capabilities.routines),
    ("wizard.cap.triggers", |capabilities| capabilities.triggers),
    ("wizard.cap.sequences", |capabilities| {
        capabilities.sequences
    }),
    ("wizard.cap.user_types", |capabilities| {
        capabilities.user_types
    }),
    ("wizard.cap.explain", |capabilities| capabilities.explain),
    ("wizard.cap.cancellation", |capabilities| {
        capabilities.cancellation
    }),
    ("wizard.cap.transactions", |capabilities| {
        capabilities.transactions
    }),
    ("wizard.cap.returning", |capabilities| {
        capabilities.returning
    }),
    ("wizard.cap.ddl", |capabilities| capabilities.ddl),
    ("wizard.cap.backup", |capabilities| capabilities.backup),
    ("wizard.cap.keyspace", |capabilities| capabilities.keyspace),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn driver(
        id: &str,
        name: &str,
        family: EngineFamilyDto,
        protocol: &str,
        status: DriverStatusDto,
        default_port: Option<u16>,
    ) -> DriverDescriptorDto {
        DriverDescriptorDto {
            id: id.to_owned(),
            name: name.to_owned(),
            family,
            protocol: protocol.to_owned(),
            status,
            default_port,
            min_version: Some("1.0".to_owned()),
            transports: vec!["tcp".to_owned()],
            auth: vec!["password".to_owned()],
            capabilities: EngineCapabilitiesDto::default(),
        }
    }

    fn catalog() -> Vec<DriverDescriptorDto> {
        vec![
            driver(
                "postgres",
                "PostgreSQL",
                EngineFamilyDto::Relational,
                "postgres-wire",
                DriverStatusDto::Available,
                Some(5432),
            ),
            driver(
                "redis",
                "Redis",
                EngineFamilyDto::KeyValue,
                "redis",
                DriverStatusDto::Available,
                Some(6379),
            ),
            driver(
                "influxdb",
                "InfluxDB",
                EngineFamilyDto::TimeSeries,
                "http",
                DriverStatusDto::Beta,
                Some(8086),
            ),
            driver(
                "mongodb",
                "MongoDB",
                EngineFamilyDto::Document,
                "native",
                DriverStatusDto::Planned,
                Some(27017),
            ),
        ]
    }

    #[test]
    fn f_19_2_search_matches_name_and_protocol_then_family_and_status_filter() {
        let drivers = catalog();
        let ids = |needle, family, status| {
            visible(&drivers, needle, family, status)
                .into_iter()
                .map(|driver| driver.id.clone())
                .collect::<Vec<_>>()
        };

        assert_eq!(ids("post", None, None), ["postgres"]);
        assert_eq!(ids("redis", None, None), ["redis"]);
        assert_eq!(ids("WIRE", None, None), ["postgres"]);
        assert_eq!(ids("", Some(EngineFamilyDto::KeyValue), None), ["redis"]);
        assert_eq!(ids("", None, Some(DriverStatusDto::Planned)), ["mongodb"]);
        assert_eq!(
            ids(
                "",
                Some(EngineFamilyDto::Relational),
                Some(DriverStatusDto::Planned)
            ),
            Vec::<String>::new()
        );
    }

    /// #77 · Un motor en beta sin SQL (InfluxDB) no promete consultas: su insignia lo dice.
    #[test]
    fn f_19_2_beta_drivers_without_sql_are_labelled_catalog_only() {
        let drivers = catalog();
        let by_id = |id: &str| {
            drivers
                .iter()
                .find(|driver| driver.id == id)
                .expect("driver")
                .clone()
        };

        assert_eq!(
            driver_status_label(&by_id("influxdb")),
            "Beta · solo catálogo"
        );

        let mut sql_beta = by_id("influxdb");
        sql_beta.capabilities.sql = true;
        assert_eq!(driver_status_label(&sql_beta), "Beta");

        let mut postgres = by_id("postgres");
        postgres.capabilities.sql = true;
        assert_eq!(driver_status_label(&postgres), "Disponible");
        assert_eq!(driver_status_label(&by_id("mongodb")), "Previsto");
    }

    #[test]
    fn f_19_2_only_available_and_beta_are_selectable() {
        assert!(is_selectable(DriverStatusDto::Available));
        assert!(is_selectable(DriverStatusDto::Beta));
        assert!(!is_selectable(DriverStatusDto::Planned));
        assert_eq!(status_label(DriverStatusDto::Planned), "Previsto");
    }

    #[test]
    fn f_19_4_driver_ids_map_to_engine_kinds_and_back() {
        let pairs = [
            ("postgres", EngineKindDto::Postgres),
            ("mysql", EngineKindDto::Mysql),
            ("mariadb", EngineKindDto::Mariadb),
            ("sqlite", EngineKindDto::Sqlite),
            ("redis", EngineKindDto::Redis),
            ("influxdb", EngineKindDto::Influxdb),
        ];
        for (id, engine) in pairs {
            assert_eq!(engine_for_driver(id), Some(engine));
            assert_eq!(driver_for_engine(engine), id);
        }
        assert_eq!(engine_for_driver("cockroachdb"), None);
        assert_eq!(
            engine_for_driver("postgresql"),
            Some(EngineKindDto::Postgres)
        );
    }

    #[test]
    fn f_19_3_capability_matrix_reports_every_contract_flag() {
        let capabilities = EngineCapabilitiesDto {
            sql: true,
            multiple_databases: true,
            keyspace: true,
            ..EngineCapabilitiesDto::default()
        };
        let states = CAPABILITY_MATRIX
            .iter()
            .map(|(label, supported)| (crate::i18n::t(label), supported(capabilities)))
            .collect::<Vec<_>>();

        assert_eq!(states.len(), 15);
        assert!(states.contains(&("SQL", true)));
        assert!(states.contains(&("Varias bases", true)));
        assert!(states.contains(&("Keyspace", true)));
        assert!(states.contains(&("Vistas materializadas", false)));
        assert_eq!(family_label(EngineFamilyDto::KeyValue), "Clave-valor");
        assert_eq!(family_key(EngineFamilyDto::TimeSeries), "timeseries");
        assert_eq!(
            family_from_key("timeseries"),
            Some(EngineFamilyDto::TimeSeries)
        );
        assert_eq!(family_from_key("nope"), None);
        assert_eq!(initials("Amazon Redshift"), "AR");
        assert_eq!(initials("CockroachDB"), "CO");
        assert_eq!(initials(""), "?");
    }
}
