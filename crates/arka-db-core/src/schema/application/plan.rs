// SPDX-License-Identifier: GPL-3.0-or-later

//! `schema.plan`: convierte un diff en un plan ordenado (F-09.3).
//!
//! Es una query pura: no abre conexiones ni muta nada. El destino del plan es `diff.right`, el
//! esquema que se va a modificar.

use arka_db_contract::schema::{MigrationPlanDto, PlanMigration};

use crate::schema::application::{diff_from_dto, plan_to_dto};
use crate::schema::domain::MigrationPlan;
use crate::shared::{AppResult, Ctx, Handler};

#[derive(Debug, Default, Clone, Copy)]
pub struct PlanMigrationHandler;

impl PlanMigrationHandler {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait::async_trait]
impl Handler<PlanMigration> for PlanMigrationHandler {
    async fn handle(&self, message: PlanMigration, _ctx: &Ctx) -> AppResult<MigrationPlanDto> {
        let diff = diff_from_dto(&message.diff)?;
        let plan = MigrationPlan::from_diff(&diff)?;
        Ok(plan_to_dto(&plan, &message.diff.right))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_contract::schema::{
        ChangeDetailDto, ChangeKindDto, ObjectChangeDto, RiskDto, SchemaDiffDto, SchemaTargetDto,
    };

    fn target(connection: &str) -> SchemaTargetDto {
        SchemaTargetDto {
            connection: connection.to_owned(),
            database: "shop".to_owned(),
            schema: "public".to_owned(),
        }
    }

    fn detail(description: &str, up: &str, down: Option<&str>, risk: RiskDto) -> ChangeDetailDto {
        ChangeDetailDto {
            description: description.to_owned(),
            up_sql: up.to_owned(),
            down_sql: down.map(str::to_owned),
            risk,
            impact: Vec::new(),
            manual: false,
        }
    }

    fn diff() -> SchemaDiffDto {
        SchemaDiffDto {
            left: target("conn-a"),
            right: target("conn-b"),
            changes: vec![
                ObjectChangeDto {
                    object: "public.customers".to_owned(),
                    kind: ChangeKindDto::Added,
                    details: vec![detail(
                        "crear customers",
                        "CREATE TABLE \"public\".\"customers\" (\"id\" integer NOT NULL);",
                        Some("DROP TABLE \"public\".\"customers\";"),
                        RiskDto::Safe,
                    )],
                },
                ObjectChangeDto {
                    object: "public.legacy".to_owned(),
                    kind: ChangeKindDto::Removed,
                    details: vec![detail(
                        "eliminar legacy",
                        "DROP TABLE \"public\".\"legacy\";",
                        None,
                        RiskDto::Breaking,
                    )],
                },
            ],
            risk: RiskDto::Safe,
        }
    }

    #[test]
    fn f_09_3_plan_orders_steps_and_targets_the_right_schema() {
        let plan = pollster::block_on(
            PlanMigrationHandler::new().handle(PlanMigration { diff: diff() }, &Ctx::new()),
        )
        .expect("plan");

        assert_eq!(plan.target.connection, "conn-b");
        assert_eq!(plan.steps.len(), 2);
        assert_eq!(plan.steps[0].order, 1);
        assert_eq!(plan.steps[0].risk, RiskDto::Safe);
        assert_eq!(plan.steps[1].order, 2);
        assert_eq!(plan.steps[1].risk, RiskDto::Breaking);
        assert_eq!(plan.risk, RiskDto::Breaking);
        assert!(plan.destructive);
        assert_eq!(
            plan.script,
            "CREATE TABLE \"public\".\"customers\" (\"id\" integer NOT NULL);\n\
             DROP TABLE \"public\".\"legacy\";"
        );
    }

    #[test]
    fn f_09_3_plan_recomputes_risk_even_if_the_diff_lies() {
        let mut diff = diff();
        diff.risk = RiskDto::Safe;

        let plan = pollster::block_on(
            PlanMigrationHandler::new().handle(PlanMigration { diff }, &Ctx::new()),
        )
        .expect("plan");

        assert_eq!(plan.risk, RiskDto::Breaking);
        assert!(plan.destructive);
    }

    #[test]
    fn f_09_3_manual_details_produce_manual_steps() {
        let mut diff = diff();
        diff.changes = vec![ObjectChangeDto {
            object: "public.customers".to_owned(),
            kind: ChangeKindDto::Modified,
            details: vec![ChangeDetailDto {
                description: "tipo no automatizable".to_owned(),
                up_sql: String::new(),
                down_sql: None,
                risk: RiskDto::Breaking,
                impact: Vec::new(),
                manual: true,
            }],
        }];

        let plan = pollster::block_on(
            PlanMigrationHandler::new().handle(PlanMigration { diff }, &Ctx::new()),
        )
        .expect("plan");

        assert_eq!(plan.steps.len(), 1);
        assert!(plan.steps[0].manual);
        assert!(plan.steps[0].up_sql.is_empty());
        assert_eq!(plan.script, "");
        assert!(plan.destructive);
    }

    #[test]
    fn f_09_3_an_empty_diff_produces_a_safe_empty_plan() {
        let diff = SchemaDiffDto {
            left: target("conn-a"),
            right: target("conn-b"),
            changes: Vec::new(),
            risk: RiskDto::Safe,
        };

        let plan = pollster::block_on(
            PlanMigrationHandler::new().handle(PlanMigration { diff }, &Ctx::new()),
        )
        .expect("plan");

        assert!(plan.steps.is_empty());
        assert_eq!(plan.risk, RiskDto::Safe);
        assert!(!plan.destructive);
        assert_eq!(plan.script, "");
    }

    #[test]
    fn f_09_3_plan_maps_impact_and_down_sql() {
        let mut diff = diff();
        diff.changes[0].details[0].impact = vec!["public.orders (customer_id)".to_owned()];

        let plan = pollster::block_on(
            PlanMigrationHandler::new().handle(PlanMigration { diff }, &Ctx::new()),
        )
        .expect("plan");

        assert_eq!(
            plan.steps[0].impact,
            vec!["public.orders (customer_id)".to_owned()]
        );
        assert_eq!(
            plan.steps[0].down_sql.as_deref(),
            Some("DROP TABLE \"public\".\"customers\";")
        );
    }
}
