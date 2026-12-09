// SPDX-License-Identifier: GPL-3.0-or-later

//! DTOs y mensajes del catálogo de motores (F-19).
//!
//! El catálogo es estático (ADR-0013): describe qué motores existen, con qué protocolo,
//! transporte y capacidades. Solo los motores `available`/`beta` se pueden elegir; los
//! `planned` se muestran para transparencia sin prometer una conexión.

use serde::{Deserialize, Serialize};

use crate::{Message, MessageKind, QueryMessage};

/// Estado de madurez de un motor en el catálogo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DriverStatusDto {
    Available,
    Beta,
    Planned,
}

/// Familia funcional de un motor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineFamilyDto {
    Relational,
    Document,
    KeyValue,
    Analytics,
    TimeSeries,
    File,
    Search,
    Graph,
}

/// Matriz de capacidades declarada por un motor. El backend no finge capacidades (F-19.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EngineCapabilitiesDto {
    pub sql: bool,
    pub schemas: bool,
    pub multiple_databases: bool,
    pub materialized_views: bool,
    pub routines: bool,
    pub triggers: bool,
    pub sequences: bool,
    pub user_types: bool,
    pub explain: bool,
    pub cancellation: bool,
    pub transactions: bool,
    pub returning: bool,
    pub ddl: bool,
    pub backup: bool,
    pub keyspace: bool,
}

/// Descriptor de un motor tal como lo consume el catálogo visual.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverDescriptorDto {
    pub id: String,
    pub name: String,
    pub family: EngineFamilyDto,
    /// Protocolo compartido (`postgres-wire`, `mysql-wire`, `sqlite`, `redis`, `http`, `native`).
    pub protocol: String,
    pub status: DriverStatusDto,
    #[serde(default)]
    pub default_port: Option<u16>,
    #[serde(default)]
    pub min_version: Option<String>,
    #[serde(default)]
    pub transports: Vec<String>,
    #[serde(default)]
    pub auth: Vec<String>,
    pub capabilities: EngineCapabilitiesDto,
}

/// Lista el catálogo estático de motores (F-19.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListDrivers;

impl Message for ListDrivers {
    const TYPE: &'static str = "drivers.list";
    const KIND: MessageKind = MessageKind::Query;
    type Output = Vec<DriverDescriptorDto>;
}

impl QueryMessage for ListDrivers {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_19_1_list_drivers_is_a_query_with_a_stable_type() {
        assert_eq!(ListDrivers::TYPE, "drivers.list");
        assert_eq!(ListDrivers::KIND, MessageKind::Query);
    }

    #[test]
    fn f_19_1_driver_status_serializes_lowercase() {
        for (status, expected) in [
            (DriverStatusDto::Available, "\"available\""),
            (DriverStatusDto::Beta, "\"beta\""),
            (DriverStatusDto::Planned, "\"planned\""),
        ] {
            assert_eq!(
                serde_json::to_string(&status).expect("estado serializable"),
                expected
            );
        }
    }

    #[test]
    fn f_19_1_engine_family_serializes_lowercase() {
        for (family, expected) in [
            (EngineFamilyDto::Relational, "\"relational\""),
            (EngineFamilyDto::Document, "\"document\""),
            (EngineFamilyDto::KeyValue, "\"keyvalue\""),
            (EngineFamilyDto::Analytics, "\"analytics\""),
            (EngineFamilyDto::TimeSeries, "\"timeseries\""),
            (EngineFamilyDto::File, "\"file\""),
            (EngineFamilyDto::Search, "\"search\""),
            (EngineFamilyDto::Graph, "\"graph\""),
        ] {
            assert_eq!(
                serde_json::to_string(&family).expect("familia serializable"),
                expected
            );
        }
    }

    #[test]
    fn f_19_3_capabilities_serialize_in_camel_case() {
        let capabilities = EngineCapabilitiesDto {
            sql: true,
            multiple_databases: true,
            keyspace: true,
            ..EngineCapabilitiesDto::default()
        };
        let json = serde_json::to_value(capabilities).expect("capacidades serializables");

        assert_eq!(json["sql"], serde_json::json!(true));
        assert_eq!(json["multipleDatabases"], serde_json::json!(true));
        assert_eq!(json["materializedViews"], serde_json::json!(false));
        assert_eq!(json["userTypes"], serde_json::json!(false));
        assert_eq!(json["keyspace"], serde_json::json!(true));
    }

    #[test]
    fn f_19_1_driver_descriptor_serializes_camel_case_and_defaults_optional_fields() {
        let descriptor = DriverDescriptorDto {
            id: "postgres".to_owned(),
            name: "PostgreSQL".to_owned(),
            family: EngineFamilyDto::Relational,
            protocol: "postgres-wire".to_owned(),
            status: DriverStatusDto::Available,
            default_port: Some(5432),
            min_version: Some("12".to_owned()),
            transports: vec!["tcp".to_owned()],
            auth: vec!["password".to_owned()],
            capabilities: EngineCapabilitiesDto::default(),
        };
        let json = serde_json::to_value(&descriptor).expect("descriptor serializable");

        assert_eq!(json["defaultPort"], serde_json::json!(5432));
        assert_eq!(json["minVersion"], serde_json::json!("12"));
        assert_eq!(json["family"], serde_json::json!("relational"));
        assert_eq!(json["status"], serde_json::json!("available"));

        let minimal: DriverDescriptorDto = serde_json::from_value(serde_json::json!({
            "id": "future",
            "name": "Future",
            "family": "relational",
            "protocol": "native",
            "status": "planned",
            "capabilities": {}
        }))
        .expect("payload mínimo válido");

        assert_eq!(minimal.default_port, None);
        assert_eq!(minimal.min_version, None);
        assert!(minimal.transports.is_empty());
        assert!(minimal.auth.is_empty());
    }
}
