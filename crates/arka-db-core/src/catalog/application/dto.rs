// SPDX-License-Identifier: GPL-3.0-or-later

use arka_db_contract::catalog::{
    CatalogSnapshotDto, CatalogStateDto, ColumnDto, DatabaseDto, ForeignKeyDto, SchemaDto,
    TableDto, TableKindDto,
};

use crate::catalog::domain::{
    CatalogSnapshot, CatalogState, Column, Database, ForeignKey, Schema, Table, TableKind,
};
use crate::connections::application::engine_to_dto;

pub fn snapshot_to_dto(snapshot: &CatalogSnapshot) -> CatalogSnapshotDto {
    CatalogSnapshotDto {
        connection: snapshot.connection().as_str().to_owned(),
        engine: engine_to_dto(snapshot.engine()),
        server_version: snapshot.server_version().to_owned(),
        databases: snapshot.databases().iter().map(database_to_dto).collect(),
        refreshed_at_unix_ms: snapshot.refreshed_at().as_unix_millis(),
        state: state_to_dto(snapshot.state()),
    }
}

fn state_to_dto(state: CatalogState) -> CatalogStateDto {
    match state {
        CatalogState::Fresh => CatalogStateDto::Fresh,
        CatalogState::Stale => CatalogStateDto::Stale,
        CatalogState::Refreshing => CatalogStateDto::Refreshing,
        CatalogState::Error => CatalogStateDto::Error,
    }
}

fn database_to_dto(database: &Database) -> DatabaseDto {
    DatabaseDto {
        name: database.name().to_owned(),
        schemas: database.schemas().iter().map(schema_to_dto).collect(),
    }
}

fn schema_to_dto(schema: &Schema) -> SchemaDto {
    SchemaDto {
        name: schema.name().to_owned(),
        tables: schema.tables().iter().map(table_to_dto).collect(),
    }
}

pub fn table_to_dto(table: &Table) -> TableDto {
    TableDto {
        name: table.name().to_owned(),
        kind: match table.kind() {
            TableKind::Table => TableKindDto::Table,
            TableKind::View => TableKindDto::View,
        },
        columns: table.columns().iter().map(column_to_dto).collect(),
        primary_key: table.primary_key().to_vec(),
        foreign_keys: table
            .foreign_keys()
            .iter()
            .map(foreign_key_to_dto)
            .collect(),
        size_bytes: table.size_bytes(),
    }
}

fn column_to_dto(column: &Column) -> ColumnDto {
    ColumnDto {
        name: column.name().to_owned(),
        ordinal: column.ordinal(),
        data_type: column.data_type().to_owned(),
        nullable: column.nullable(),
        is_primary_key: column.is_primary_key(),
        default_value: column.default_value().map(str::to_owned),
    }
}

fn foreign_key_to_dto(foreign_key: &ForeignKey) -> ForeignKeyDto {
    ForeignKeyDto {
        name: foreign_key.name().map(str::to_owned),
        columns: foreign_key.columns().to_vec(),
        referenced_table: foreign_key.referenced_table().to_owned(),
        referenced_columns: foreign_key.referenced_columns().to_vec(),
        on_delete: foreign_key.on_delete().map(str::to_owned),
        on_update: foreign_key.on_update().map(str::to_owned),
    }
}
