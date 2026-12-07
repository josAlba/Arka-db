// SPDX-License-Identifier: GPL-3.0-or-later

use arka_db_contract::map::{
    DatabaseNodeDto, DatabaseStatusDto, ServerMapDto, ServerNodeDto, ServerStatusDto,
};

use crate::connections::application::{engine_to_dto, environment_to_dto};
use crate::map::domain::{DatabaseNode, DatabaseStatus, ServerMap, ServerNode, ServerStatus};

pub fn map_to_dto(map: &ServerMap) -> ServerMapDto {
    ServerMapDto {
        servers: map.servers().iter().map(server_to_dto).collect(),
        generated_at_unix_ms: map.generated_at().as_unix_millis(),
    }
}

fn server_to_dto(server: &ServerNode) -> ServerNodeDto {
    ServerNodeDto {
        id: server.id().as_str().to_owned(),
        name: server.name().to_owned(),
        engine: engine_to_dto(server.engine()),
        environment: environment_to_dto(server.environment()),
        status: match server.status() {
            ServerStatus::Online => ServerStatusDto::Online,
            ServerStatus::Error => ServerStatusDto::Error,
            ServerStatus::Offline => ServerStatusDto::Offline,
        },
        read_only: server.read_only(),
        latency_ms: server.latency_ms(),
        databases: server.databases().iter().map(database_to_dto).collect(),
        last_error: server.last_error().map(str::to_owned),
    }
}

fn database_to_dto(database: &DatabaseNode) -> DatabaseNodeDto {
    DatabaseNodeDto {
        name: database.name().to_owned(),
        tables: database.tables(),
        views: database.views(),
        status: match database.status() {
            DatabaseStatus::Online => DatabaseStatusDto::Online,
            DatabaseStatus::Error => DatabaseStatusDto::Error,
        },
    }
}
