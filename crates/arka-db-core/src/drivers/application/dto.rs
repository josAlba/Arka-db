// SPDX-License-Identifier: GPL-3.0-or-later

//! Mapeo del descriptor de dominio al contrato IPC.

use arka_db_contract::driver::{
    DriverDescriptorDto, DriverStatusDto, EngineCapabilitiesDto, EngineFamilyDto,
};

use crate::drivers::domain::{
    Capability, DriverDescriptor, DriverStatus, EngineCapabilities, EngineFamily,
};

pub fn descriptor_to_dto(driver: &DriverDescriptor) -> DriverDescriptorDto {
    DriverDescriptorDto {
        id: driver.id().to_owned(),
        name: driver.name().to_owned(),
        family: family_to_dto(driver.family()),
        protocol: driver.protocol().unwrap_or_default().to_owned(),
        status: status_to_dto(driver.status()),
        default_port: driver.default_port(),
        min_version: driver.min_version().map(str::to_owned),
        transports: driver.transports().to_vec(),
        auth: driver.auth().to_vec(),
        capabilities: capabilities_to_dto(driver.capabilities()),
    }
}

fn family_to_dto(family: EngineFamily) -> EngineFamilyDto {
    match family {
        EngineFamily::Relational => EngineFamilyDto::Relational,
        EngineFamily::Document => EngineFamilyDto::Document,
        EngineFamily::KeyValue => EngineFamilyDto::KeyValue,
        EngineFamily::Analytics => EngineFamilyDto::Analytics,
        EngineFamily::TimeSeries => EngineFamilyDto::TimeSeries,
        EngineFamily::File => EngineFamilyDto::File,
        EngineFamily::Search => EngineFamilyDto::Search,
        EngineFamily::Graph => EngineFamilyDto::Graph,
    }
}

fn status_to_dto(status: DriverStatus) -> DriverStatusDto {
    match status {
        DriverStatus::Available => DriverStatusDto::Available,
        DriverStatus::Beta => DriverStatusDto::Beta,
        DriverStatus::Planned => DriverStatusDto::Planned,
    }
}

fn capabilities_to_dto(capabilities: EngineCapabilities) -> EngineCapabilitiesDto {
    EngineCapabilitiesDto {
        sql: capabilities.has(Capability::Sql),
        schemas: capabilities.has(Capability::Schemas),
        multiple_databases: capabilities.has(Capability::MultipleDatabases),
        materialized_views: capabilities.has(Capability::MaterializedViews),
        routines: capabilities.has(Capability::Routines),
        triggers: capabilities.has(Capability::Triggers),
        sequences: capabilities.has(Capability::Sequences),
        user_types: capabilities.has(Capability::UserTypes),
        explain: capabilities.has(Capability::Explain),
        cancellation: capabilities.has(Capability::Cancellation),
        transactions: capabilities.has(Capability::Transactions),
        returning: capabilities.has(Capability::Returning),
        ddl: capabilities.has(Capability::Ddl),
        backup: capabilities.has(Capability::Backup),
        keyspace: capabilities.has(Capability::Keyspace),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_19_1_every_engine_family_maps_to_the_contract() {
        for (family, expected) in [
            (EngineFamily::Relational, EngineFamilyDto::Relational),
            (EngineFamily::Document, EngineFamilyDto::Document),
            (EngineFamily::KeyValue, EngineFamilyDto::KeyValue),
            (EngineFamily::Analytics, EngineFamilyDto::Analytics),
            (EngineFamily::TimeSeries, EngineFamilyDto::TimeSeries),
            (EngineFamily::File, EngineFamilyDto::File),
            (EngineFamily::Search, EngineFamilyDto::Search),
            (EngineFamily::Graph, EngineFamilyDto::Graph),
        ] {
            assert_eq!(family_to_dto(family), expected);
        }
    }

    #[test]
    fn f_19_1_every_driver_status_maps_to_the_contract() {
        for (status, expected) in [
            (DriverStatus::Available, DriverStatusDto::Available),
            (DriverStatus::Beta, DriverStatusDto::Beta),
            (DriverStatus::Planned, DriverStatusDto::Planned),
        ] {
            assert_eq!(status_to_dto(status), expected);
        }
    }
}
