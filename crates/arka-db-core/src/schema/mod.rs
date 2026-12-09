// SPDX-License-Identifier: GPL-3.0-or-later

//! Contexto `schema`: grafo ER, DDL, diff de esquemas y migraciones (F-04, F-09).

pub mod application;
pub mod domain;

pub use application::{
    dialect_to_dto, diff_from_dto, diff_to_dto, graph_to_dto, normalize_sql, plan_from_dto,
    plan_to_dto, risk_to_dto, ApplyMigrationHandler, CompareSchemasHandler, PlanMigrationHandler,
    ReadDdlHandler, ReadSchemaGraphHandler,
};
pub use domain::{
    Cardinality, ChangeDetail, ChangeKind, DdlGenerator, GraphEdge, GraphLayout, GraphNode,
    MigrationPlan, MigrationStep, NodeBox, ObjectChange, RiskLevel, SchemaDiff, SchemaGraph,
    SqlDialect,
};

/// Reexporta los mensajes y DTOs del contrato que consumen los adaptadores y los tests.
pub use arka_db_contract::schema::{
    ApplyMigration, ChangeDetailDto, ChangeKindDto, CompareSchemas, DdlDto, DialectDto,
    MigrationOutcomeDto, MigrationPlanDto, MigrationStepDto, ObjectChangeDto, PlanMigration,
    ReadDdl, RiskDto, SchemaDiffDto, SchemaTargetDto,
};
