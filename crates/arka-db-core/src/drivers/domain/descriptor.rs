// SPDX-License-Identifier: GPL-3.0-or-later

//! Descriptor inmutable de un motor del catálogo.

use crate::shared::{AppResult, DomainError};

use super::{DriverStatus, EngineCapabilities, EngineFamily};

/// Entrada de construcción de un [`DriverDescriptor`]. Se valida al convertirlo.
#[derive(Debug, Clone)]
pub struct DriverSpec {
    id: String,
    name: String,
    family: EngineFamily,
    protocol: Option<String>,
    status: DriverStatus,
    default_port: Option<u16>,
    min_version: Option<String>,
    transports: Vec<String>,
    auth: Vec<String>,
    capabilities: EngineCapabilities,
}

impl DriverSpec {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        family: EngineFamily,
        status: DriverStatus,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            family,
            protocol: None,
            status,
            default_port: None,
            min_version: None,
            transports: Vec::new(),
            auth: Vec::new(),
            capabilities: EngineCapabilities::none(),
        }
    }

    pub fn protocol(mut self, protocol: impl Into<String>) -> Self {
        self.protocol = Some(protocol.into());
        self
    }

    pub fn default_port(mut self, port: u16) -> Self {
        self.default_port = Some(port);
        self
    }

    pub fn min_version(mut self, version: impl Into<String>) -> Self {
        self.min_version = Some(version.into());
        self
    }

    pub fn transports(mut self, transports: &[&str]) -> Self {
        self.transports = transports.iter().map(|value| (*value).to_owned()).collect();
        self
    }

    pub fn auth(mut self, methods: &[&str]) -> Self {
        self.auth = methods.iter().map(|value| (*value).to_owned()).collect();
        self
    }

    pub fn capabilities(mut self, capabilities: EngineCapabilities) -> Self {
        self.capabilities = capabilities;
        self
    }
}

/// Descriptor validado de un motor. Inmutable una vez construido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverDescriptor {
    id: String,
    name: String,
    family: EngineFamily,
    protocol: Option<String>,
    status: DriverStatus,
    default_port: Option<u16>,
    min_version: Option<String>,
    transports: Vec<String>,
    auth: Vec<String>,
    capabilities: EngineCapabilities,
}

impl DriverDescriptor {
    /// Valida los invariantes del descriptor:
    /// - `id` y `name` no vacíos;
    /// - un motor `available`/`beta` debe declarar protocolo y al menos un transporte.
    pub fn new(spec: DriverSpec) -> AppResult<Self> {
        let id = spec.id.trim().to_owned();
        if id.is_empty() {
            return Err(DomainError::new(
                "drivers.invalid-id",
                "El identificador del motor no puede estar vacío",
            ));
        }

        let name = spec.name.trim().to_owned();
        if name.is_empty() {
            return Err(DomainError::new(
                "drivers.invalid-name",
                "El nombre del motor no puede estar vacío",
            ));
        }

        let protocol = spec
            .protocol
            .map(|protocol| protocol.trim().to_owned())
            .filter(|protocol| !protocol.is_empty());
        if spec.status.is_selectable() && protocol.is_none() {
            return Err(DomainError::new(
                "drivers.missing-protocol",
                "Un motor seleccionable debe declarar su protocolo",
            )
            .with_detail("driver", &id));
        }

        let transports: Vec<String> = spec
            .transports
            .into_iter()
            .map(|transport| transport.trim().to_owned())
            .filter(|transport| !transport.is_empty())
            .collect();
        if spec.status.is_selectable() && transports.is_empty() {
            return Err(DomainError::new(
                "drivers.missing-transport",
                "Un motor seleccionable debe declarar al menos un transporte",
            )
            .with_detail("driver", &id));
        }

        let auth: Vec<String> = spec
            .auth
            .into_iter()
            .map(|method| method.trim().to_owned())
            .filter(|method| !method.is_empty())
            .collect();
        let min_version = spec
            .min_version
            .map(|version| version.trim().to_owned())
            .filter(|version| !version.is_empty());

        Ok(Self {
            id,
            name,
            family: spec.family,
            protocol,
            status: spec.status,
            default_port: spec.default_port,
            min_version,
            transports,
            auth,
            capabilities: spec.capabilities,
        })
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn family(&self) -> EngineFamily {
        self.family
    }

    pub fn protocol(&self) -> Option<&str> {
        self.protocol.as_deref()
    }

    pub fn status(&self) -> DriverStatus {
        self.status
    }

    pub fn default_port(&self) -> Option<u16> {
        self.default_port
    }

    pub fn min_version(&self) -> Option<&str> {
        self.min_version.as_deref()
    }

    pub fn transports(&self) -> &[String] {
        &self.transports
    }

    pub fn auth(&self) -> &[String] {
        &self.auth
    }

    pub fn capabilities(&self) -> EngineCapabilities {
        self.capabilities
    }

    /// Solo `available`/`beta` se pueden seleccionar para abrir una conexión.
    pub fn is_selectable(&self) -> bool {
        self.status.is_selectable()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::domain::Capability;

    fn selectable(status: DriverStatus) -> DriverSpec {
        DriverSpec::new("postgres", "PostgreSQL", EngineFamily::Relational, status)
            .protocol("postgres-wire")
            .default_port(5432)
            .min_version("12")
            .transports(&["tcp", "tls"])
            .auth(&["password"])
            .capabilities(EngineCapabilities::of(&[Capability::Sql]))
    }

    #[test]
    fn f_19_4_driver_descriptor_rejects_an_empty_id() {
        let spec = DriverSpec::new(
            "   ",
            "Sin id",
            EngineFamily::Relational,
            DriverStatus::Planned,
        );

        let error = DriverDescriptor::new(spec).expect_err("el id no puede estar vacío");

        assert_eq!(error.code(), "drivers.invalid-id");
    }

    #[test]
    fn f_19_4_driver_descriptor_rejects_an_empty_name() {
        let spec = DriverSpec::new(
            "future",
            "   ",
            EngineFamily::Relational,
            DriverStatus::Planned,
        );

        let error = DriverDescriptor::new(spec).expect_err("el nombre no puede estar vacío");

        assert_eq!(error.code(), "drivers.invalid-name");
    }

    #[test]
    fn f_19_4_selectable_driver_requires_a_protocol() {
        let spec = DriverSpec::new(
            "future",
            "Future",
            EngineFamily::Relational,
            DriverStatus::Available,
        )
        .transports(&["tcp"]);

        let error = DriverDescriptor::new(spec).expect_err("falta el protocolo");

        assert_eq!(error.code(), "drivers.missing-protocol");
        assert_eq!(
            error.details().get("driver").map(String::as_str),
            Some("future")
        );
    }

    #[test]
    fn f_19_4_selectable_driver_requires_a_transport() {
        let spec = DriverSpec::new(
            "future",
            "Future",
            EngineFamily::Relational,
            DriverStatus::Beta,
        )
        .protocol("native");

        let error = DriverDescriptor::new(spec).expect_err("falta el transporte");

        assert_eq!(error.code(), "drivers.missing-transport");
    }

    #[test]
    fn f_19_4_planned_driver_may_omit_protocol_and_transport() {
        let spec = DriverSpec::new(
            "future",
            "Future",
            EngineFamily::Relational,
            DriverStatus::Planned,
        );

        let descriptor = DriverDescriptor::new(spec).expect("un previsto no promete conexión");

        assert_eq!(descriptor.protocol(), None);
        assert!(descriptor.transports().is_empty());
        assert!(!descriptor.is_selectable());
    }

    #[test]
    fn f_19_1_driver_descriptor_keeps_its_metadata() {
        let descriptor =
            DriverDescriptor::new(selectable(DriverStatus::Available)).expect("descriptor válido");

        assert_eq!(descriptor.id(), "postgres");
        assert_eq!(descriptor.name(), "PostgreSQL");
        assert_eq!(descriptor.family(), EngineFamily::Relational);
        assert_eq!(descriptor.protocol(), Some("postgres-wire"));
        assert_eq!(descriptor.status(), DriverStatus::Available);
        assert_eq!(descriptor.default_port(), Some(5432));
        assert_eq!(descriptor.min_version(), Some("12"));
        assert_eq!(descriptor.transports(), ["tcp", "tls"]);
        assert_eq!(descriptor.auth(), ["password"]);
        assert!(descriptor.capabilities().has(Capability::Sql));
        assert!(descriptor.is_selectable());
    }

    #[test]
    fn f_19_4_driver_descriptor_trims_identity_and_ignores_blank_transports() {
        let spec = DriverSpec::new(
            "  postgres  ",
            "  PostgreSQL  ",
            EngineFamily::Relational,
            DriverStatus::Available,
        )
        .protocol("  postgres-wire  ")
        .transports(&["tcp", "  "]);

        let descriptor = DriverDescriptor::new(spec).expect("descriptor válido");

        assert_eq!(descriptor.id(), "postgres");
        assert_eq!(descriptor.name(), "PostgreSQL");
        assert_eq!(descriptor.protocol(), Some("postgres-wire"));
        assert_eq!(descriptor.transports(), ["tcp"]);
    }
}
