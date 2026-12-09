// SPDX-License-Identifier: GPL-3.0-or-later

//! Consulta del catálogo de motores (F-19.1).

use std::sync::Arc;

use arka_db_contract::driver::{DriverDescriptorDto, ListDrivers};

use crate::drivers::application::{descriptor_to_dto, DriverRegistry};
use crate::shared::{AppResult, Ctx, Handler};

/// Handler de `drivers.list`: una query pura que mapea el registro estático a DTOs.
pub struct ListDriversHandler {
    registry: Arc<dyn DriverRegistry>,
}

impl ListDriversHandler {
    pub fn new(registry: Arc<dyn DriverRegistry>) -> Self {
        Self { registry }
    }
}

#[async_trait::async_trait]
impl Handler<ListDrivers> for ListDriversHandler {
    async fn handle(
        &self,
        _message: ListDrivers,
        _ctx: &Ctx,
    ) -> AppResult<Vec<DriverDescriptorDto>> {
        Ok(self.registry.list().iter().map(descriptor_to_dto).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::drivers::domain::{
        Capability, DriverDescriptor, DriverSpec, DriverStatus, EngineCapabilities, EngineFamily,
    };
    use arka_db_contract::driver::{DriverStatusDto, EngineFamilyDto};

    struct FakeRegistry {
        drivers: Vec<DriverDescriptor>,
    }

    impl DriverRegistry for FakeRegistry {
        fn list(&self) -> Vec<DriverDescriptor> {
            self.drivers.clone()
        }
    }

    fn descriptor() -> DriverDescriptor {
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
            .transports(&["tcp", "tls"])
            .auth(&["password"])
            .capabilities(EngineCapabilities::of(&[
                Capability::Sql,
                Capability::Transactions,
                Capability::Returning,
            ])),
        )
        .expect("descriptor válido")
    }

    #[test]
    fn f_19_1_list_drivers_maps_every_descriptor_to_the_contract() {
        let handler = ListDriversHandler::new(Arc::new(FakeRegistry {
            drivers: vec![descriptor()],
        }));

        let drivers = pollster::block_on(handler.handle(ListDrivers, &Ctx::new()))
            .expect("la consulta no falla");

        assert_eq!(drivers.len(), 1);
        let driver = &drivers[0];
        assert_eq!(driver.id, "postgres");
        assert_eq!(driver.name, "PostgreSQL");
        assert_eq!(driver.family, EngineFamilyDto::Relational);
        assert_eq!(driver.protocol, "postgres-wire");
        assert_eq!(driver.status, DriverStatusDto::Available);
        assert_eq!(driver.default_port, Some(5432));
        assert_eq!(driver.min_version.as_deref(), Some("12"));
        assert_eq!(driver.transports, ["tcp", "tls"]);
        assert_eq!(driver.auth, ["password"]);
        assert!(driver.capabilities.sql);
        assert!(driver.capabilities.transactions);
        assert!(driver.capabilities.returning);
        assert!(!driver.capabilities.keyspace);
    }

    #[test]
    fn f_19_1_list_drivers_can_return_an_empty_catalog() {
        let handler = ListDriversHandler::new(Arc::new(FakeRegistry {
            drivers: Vec::new(),
        }));

        let drivers = pollster::block_on(handler.handle(ListDrivers, &Ctx::new()))
            .expect("la consulta no falla");

        assert!(drivers.is_empty());
    }
}
