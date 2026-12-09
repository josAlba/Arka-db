// SPDX-License-Identifier: GPL-3.0-or-later

use arka_db_contract::connection::{
    ConnectionSummaryDto, ConnectionTargetDto, EngineKindDto, EnvironmentDto, TlsModeDto,
};

use crate::connections::domain::{
    ConnectionLocation, ConnectionProfile, EngineKind, Environment, TlsMode,
};

pub fn engine_to_dto(engine: EngineKind) -> EngineKindDto {
    match engine {
        EngineKind::Postgres => EngineKindDto::Postgres,
        EngineKind::MySql => EngineKindDto::Mysql,
        EngineKind::MariaDb => EngineKindDto::Mariadb,
        EngineKind::Sqlite => EngineKindDto::Sqlite,
        EngineKind::Redis => EngineKindDto::Redis,
        EngineKind::SqlServer => EngineKindDto::Sqlserver,
        EngineKind::MongoDb => EngineKindDto::Mongodb,
        EngineKind::InfluxDb => EngineKindDto::Influxdb,
    }
}

pub fn environment_to_dto(environment: Environment) -> EnvironmentDto {
    match environment {
        Environment::Dev => EnvironmentDto::Dev,
        Environment::Test => EnvironmentDto::Test,
        Environment::Staging => EnvironmentDto::Staging,
        Environment::Prod => EnvironmentDto::Prod,
    }
}

pub fn environment_from_dto(environment: EnvironmentDto) -> Environment {
    match environment {
        EnvironmentDto::Dev => Environment::Dev,
        EnvironmentDto::Test => Environment::Test,
        EnvironmentDto::Staging => Environment::Staging,
        EnvironmentDto::Prod => Environment::Prod,
    }
}

pub fn tls_to_dto(tls: TlsMode) -> TlsModeDto {
    match tls {
        TlsMode::Disable => TlsModeDto::Disable,
        TlsMode::Prefer => TlsModeDto::Prefer,
        TlsMode::Require => TlsModeDto::Require,
        TlsMode::VerifyFull => TlsModeDto::VerifyFull,
    }
}

fn target_to_dto(location: &ConnectionLocation) -> ConnectionTargetDto {
    match location {
        ConnectionLocation::Sqlite { path } => ConnectionTargetDto::Sqlite {
            path: path.as_str().to_owned(),
        },
        ConnectionLocation::MySql { target }
        | ConnectionLocation::MariaDb { target }
        | ConnectionLocation::Redis { target }
        | ConnectionLocation::Postgres { target }
        | ConnectionLocation::InfluxDb { target } => ConnectionTargetDto::Server {
            host: target.host().to_owned(),
            port: target.port(),
            database: target.database().map(str::to_owned),
        },
    }
}

pub fn summary_to_dto(profile: &ConnectionProfile) -> ConnectionSummaryDto {
    ConnectionSummaryDto {
        id: profile.id().as_str().to_owned(),
        name: profile.name().as_str().to_owned(),
        engine: engine_to_dto(profile.engine()),
        environment: environment_to_dto(profile.environment()),
        environment_label: profile
            .environment_label()
            .map(|label| label.as_str().to_owned()),
        read_only: profile.read_only().is_locked(),
        target: target_to_dto(profile.location()),
        color: profile.appearance().color().map(str::to_owned),
        icon: profile.appearance().icon().map(str::to_owned),
        group: profile.group().map(|group| group.as_str().to_owned()),
        favorite: profile.favorite(),
    }
}
