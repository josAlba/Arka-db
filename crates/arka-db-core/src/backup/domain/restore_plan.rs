// SPDX-License-Identifier: GPL-3.0-or-later

use crate::backup::domain::{DumpFormat, RestoreRequest};
use crate::connections::domain::{ConnectionId, ConnectionProfile, EngineKind};
use crate::shared::{AppResult, DomainError};

/// Plan de restauración calculado antes de tocar el motor.
///
/// En producción exige confirmación tipada del nombre exacto de la base (o de la conexión en
/// SQLite) y una copia previa por defecto. El plan no abre archivos ni ejecuta nada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestorePlan {
    connection: ConnectionId,
    source: String,
    format: DumpFormat,
    destination: Option<String>,
    target_name: String,
    requires_confirmation: bool,
    requires_previous_copy: bool,
}

impl RestorePlan {
    pub fn for_request(profile: &ConnectionProfile, request: &RestoreRequest) -> AppResult<Self> {
        let target_name = expected_target(profile, request.destination());
        let production = profile.environment().is_production();

        if production {
            let typed = request.confirm_typed().unwrap_or_default();
            if typed != target_name {
                return Err(DomainError::new(
                    "backup.confirmation-required",
                    "La restauración en producción exige escribir el nombre exacto de la base",
                )
                .with_detail("connection", profile.id().as_str())
                .with_detail("expected", target_name.as_str())
                .with_detail("typed", typed.to_owned()));
            }
        }

        Ok(Self {
            connection: request.connection().clone(),
            source: request.source().to_owned(),
            format: request.format(),
            destination: request.destination().map(str::to_owned),
            target_name,
            requires_confirmation: production,
            requires_previous_copy: production,
        })
    }

    pub fn connection(&self) -> &ConnectionId {
        &self.connection
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn format(&self) -> DumpFormat {
        self.format
    }

    pub fn destination(&self) -> Option<&str> {
        self.destination.as_deref()
    }

    pub fn target_name(&self) -> &str {
        &self.target_name
    }

    pub fn requires_confirmation(&self) -> bool {
        self.requires_confirmation
    }

    pub fn requires_previous_copy(&self) -> bool {
        self.requires_previous_copy
    }
}

fn expected_target(profile: &ConnectionProfile, destination: Option<&str>) -> String {
    if profile.engine() == EngineKind::Sqlite {
        return profile.name().as_str().to_owned();
    }

    destination
        .map(str::to_owned)
        .or_else(|| {
            profile
                .location()
                .server_target()
                .and_then(|target| target.database())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| profile.name().as_str().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connections::domain::{ConnectionName, Environment, ServerTarget, SqlitePath};

    fn sqlite(environment: Environment) -> ConnectionProfile {
        ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            SqlitePath::new("/tmp/shop.sqlite").expect("ruta"),
            environment,
        )
        .expect("perfil")
    }

    fn postgres(environment: Environment) -> ConnectionProfile {
        ConnectionProfile::postgres(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            ServerTarget::new(
                "db.local",
                5432,
                Some("shop".to_owned()),
                Some("ana".to_owned()),
            )
            .expect("destino"),
            environment,
        )
        .expect("perfil")
    }

    fn restore(destination: Option<&str>, typed: Option<&str>) -> RestoreRequest {
        RestoreRequest::new(
            ConnectionId::new("conn-1").expect("id"),
            "/tmp/shop.sql",
            DumpFormat::Sql,
            destination.map(str::to_owned),
            typed.map(str::to_owned),
        )
        .expect("petición")
    }

    #[test]
    fn f_18_2_dev_restore_does_not_require_confirmation_or_previous_copy() {
        let plan = RestorePlan::for_request(&sqlite(Environment::Dev), &restore(None, None))
            .expect("plan");

        assert!(!plan.requires_confirmation());
        assert!(!plan.requires_previous_copy());
        assert_eq!(plan.target_name(), "Tienda");
    }

    #[test]
    fn f_18_2_production_restore_requires_the_exact_database_name() {
        let error = RestorePlan::for_request(&postgres(Environment::Prod), &restore(None, None))
            .unwrap_err();
        assert_eq!(error.code(), "backup.confirmation-required");
        assert_eq!(
            error.details().get("expected").map(String::as_str),
            Some("shop")
        );

        let error = RestorePlan::for_request(
            &postgres(Environment::Prod),
            &restore(Some("shop_restore"), Some("shop")),
        )
        .unwrap_err();
        assert_eq!(error.code(), "backup.confirmation-required");

        let plan = RestorePlan::for_request(
            &postgres(Environment::Prod),
            &restore(Some("shop_restore"), Some("shop_restore")),
        )
        .expect("confirmación correcta");
        assert!(plan.requires_confirmation());
        assert!(plan.requires_previous_copy());
        assert_eq!(plan.target_name(), "shop_restore");
    }

    #[test]
    fn f_18_2_sqlite_production_uses_the_connection_name() {
        let plan =
            RestorePlan::for_request(&sqlite(Environment::Prod), &restore(None, Some("Tienda")))
                .expect("plan");
        assert_eq!(plan.target_name(), "Tienda");
        assert!(plan.requires_previous_copy());
    }
}
