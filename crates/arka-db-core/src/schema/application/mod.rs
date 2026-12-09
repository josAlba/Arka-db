// SPDX-License-Identifier: GPL-3.0-or-later

mod apply;
mod compare;
mod ddl;
mod dto;
mod plan;
mod read;

pub use apply::ApplyMigrationHandler;
pub use compare::CompareSchemasHandler;
pub use ddl::ReadDdlHandler;
pub use dto::{
    dialect_to_dto, diff_from_dto, diff_to_dto, graph_to_dto, normalize_sql, plan_from_dto,
    plan_to_dto, risk_to_dto,
};
pub use plan::PlanMigrationHandler;
pub use read::ReadSchemaGraphHandler;
