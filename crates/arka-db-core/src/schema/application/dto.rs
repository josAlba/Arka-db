// SPDX-License-Identifier: GPL-3.0-or-later

//! Conversiones entre el dominio de `schema` y los DTOs del contrato.

use arka_db_contract::schema::{
    CardinalityDto, ChangeDetailDto, ChangeKindDto, DialectDto, GraphEdgeDto, GraphNodeDto,
    MigrationPlanDto, MigrationStepDto, ObjectChangeDto, RiskDto, SchemaDiffDto, SchemaGraphDto,
    SchemaTargetDto,
};

use crate::catalog::application::table_to_dto;
use crate::schema::domain::{
    Cardinality, ChangeDetail, ChangeKind, GraphLayout, MigrationPlan, MigrationStep, ObjectChange,
    RiskLevel, SchemaDiff, SchemaGraph, SqlDialect,
};
use crate::shared::AppResult;

/// Mapea el grafo y su layout al contrato. No hay lógica de negocio en este módulo.
pub fn graph_to_dto(graph: &SchemaGraph, layout: &GraphLayout, connection: &str) -> SchemaGraphDto {
    let nodes = graph
        .nodes()
        .iter()
        .zip(layout.nodes())
        .map(|(node, position)| GraphNodeDto {
            schema: node.schema().to_owned(),
            table: table_to_dto(node.table()),
            x: position.x(),
            y: position.y(),
            width: position.width(),
            height: position.height(),
        })
        .collect();

    SchemaGraphDto {
        connection: connection.to_owned(),
        database: graph.database().to_owned(),
        nodes,
        edges: graph.edges().iter().map(edge_to_dto).collect(),
        width: layout.width(),
        height: layout.height(),
    }
}

fn edge_to_dto(edge: &crate::schema::domain::GraphEdge) -> GraphEdgeDto {
    GraphEdgeDto {
        from: edge.from(),
        to: edge.to(),
        cardinality: match edge.cardinality() {
            Cardinality::OneToOne => CardinalityDto::OneToOne,
            Cardinality::OneToMany => CardinalityDto::OneToMany,
            Cardinality::ManyToMany => CardinalityDto::ManyToMany,
        },
        label: edge.label().to_owned(),
    }
}

pub fn dialect_to_dto(dialect: SqlDialect) -> DialectDto {
    match dialect {
        SqlDialect::Postgres => DialectDto::Postgres,
        SqlDialect::MySql => DialectDto::Mysql,
        SqlDialect::MariaDb => DialectDto::Mariadb,
        SqlDialect::Sqlite => DialectDto::Sqlite,
    }
}

pub fn risk_to_dto(risk: RiskLevel) -> RiskDto {
    match risk {
        RiskLevel::Safe => RiskDto::Safe,
        RiskLevel::Warning => RiskDto::Warning,
        RiskLevel::Breaking => RiskDto::Breaking,
    }
}

fn risk_from_dto(risk: RiskDto) -> RiskLevel {
    match risk {
        RiskDto::Safe => RiskLevel::Safe,
        RiskDto::Warning => RiskLevel::Warning,
        RiskDto::Breaking => RiskLevel::Breaking,
    }
}

fn change_kind_to_dto(kind: ChangeKind) -> ChangeKindDto {
    match kind {
        ChangeKind::Added => ChangeKindDto::Added,
        ChangeKind::Removed => ChangeKindDto::Removed,
        ChangeKind::Modified => ChangeKindDto::Modified,
    }
}

fn change_kind_from_dto(kind: ChangeKindDto) -> ChangeKind {
    match kind {
        ChangeKindDto::Added => ChangeKind::Added,
        ChangeKindDto::Removed => ChangeKind::Removed,
        ChangeKindDto::Modified => ChangeKind::Modified,
    }
}

/// Diff de dominio a contrato. El riesgo proviene del dominio.
pub fn diff_to_dto(
    diff: &SchemaDiff,
    left: &SchemaTargetDto,
    right: &SchemaTargetDto,
) -> SchemaDiffDto {
    SchemaDiffDto {
        left: left.clone(),
        right: right.clone(),
        changes: diff
            .changes()
            .iter()
            .map(|change| ObjectChangeDto {
                object: change.object().to_owned(),
                kind: change_kind_to_dto(change.kind()),
                details: change
                    .details()
                    .iter()
                    .map(|detail| ChangeDetailDto {
                        description: detail.description().to_owned(),
                        up_sql: detail.up_sql().unwrap_or_default().to_owned(),
                        down_sql: detail.down_sql().map(str::to_owned),
                        risk: risk_to_dto(detail.risk()),
                        impact: detail.impact().to_vec(),
                        manual: detail.is_manual(),
                    })
                    .collect(),
            })
            .collect(),
        risk: risk_to_dto(diff.risk()),
    }
}

/// Diff de contrato a dominio. Recalcula el riesgo y no confía en el valor del DTO.
pub fn diff_from_dto(dto: &SchemaDiffDto) -> AppResult<SchemaDiff> {
    let changes = dto
        .changes
        .iter()
        .map(|change| {
            let details = change
                .details
                .iter()
                .map(|detail| {
                    let up_sql = if detail.manual {
                        None
                    } else {
                        normalize_sql(&detail.up_sql)
                    };
                    ChangeDetail::new(
                        detail.description.clone(),
                        up_sql,
                        normalize_sql(detail.down_sql.as_deref().unwrap_or_default()),
                        risk_from_dto(detail.risk),
                        detail.impact.clone(),
                    )
                })
                .collect();
            ObjectChange::new(
                change.object.clone(),
                change_kind_from_dto(change.kind),
                details,
            )
        })
        .collect();

    Ok(SchemaDiff::new(changes))
}

/// Plan de dominio a contrato. El destino lo aporta el diff que lo originó.
pub fn plan_to_dto(plan: &MigrationPlan, target: &SchemaTargetDto) -> MigrationPlanDto {
    MigrationPlanDto {
        target: target.clone(),
        steps: plan.steps().iter().map(step_to_dto).collect(),
        risk: risk_to_dto(plan.risk()),
        destructive: plan.destructive(),
        script: plan.script().to_owned(),
    }
}

fn step_to_dto(step: &MigrationStep) -> MigrationStepDto {
    MigrationStepDto {
        order: step.order(),
        up_sql: step.up_sql().unwrap_or_default().to_owned(),
        down_sql: step.down_sql().map(str::to_owned),
        risk: risk_to_dto(step.risk()),
        impact: step.impact().to_vec(),
        manual: step.is_manual(),
    }
}

/// Plan de contrato a dominio. Recalcula riesgo, destructividad y script.
pub fn plan_from_dto(dto: &MigrationPlanDto) -> AppResult<MigrationPlan> {
    let steps = dto
        .steps
        .iter()
        .map(|step| {
            let up_sql = if step.manual {
                None
            } else {
                normalize_sql(&step.up_sql)
            };
            MigrationStep::new(
                step.order,
                up_sql,
                normalize_sql(step.down_sql.as_deref().unwrap_or_default()),
                risk_from_dto(step.risk),
                step.impact.clone(),
            )
        })
        .collect::<AppResult<Vec<_>>>()?;

    MigrationPlan::new(steps)
}

/// SQL opcional normalizado: recorta y convierte el vacío en `None`.
pub fn normalize_sql(sql: &str) -> Option<String> {
    let trimmed = sql.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(connection: &str) -> SchemaTargetDto {
        SchemaTargetDto {
            connection: connection.to_owned(),
            database: "shop".to_owned(),
            schema: "public".to_owned(),
        }
    }

    #[test]
    fn f_09_2_risk_round_trips_between_domain_and_dto() {
        for (domain, dto) in [
            (RiskLevel::Safe, RiskDto::Safe),
            (RiskLevel::Warning, RiskDto::Warning),
            (RiskLevel::Breaking, RiskDto::Breaking),
        ] {
            assert_eq!(risk_to_dto(domain), dto);
            assert_eq!(risk_from_dto(dto), domain);
        }
    }

    #[test]
    fn f_09_2_diff_from_dto_recomputes_the_risk() {
        let dto = SchemaDiffDto {
            left: target("conn-a"),
            right: target("conn-b"),
            changes: vec![ObjectChangeDto {
                object: "public.customers".to_owned(),
                kind: ChangeKindDto::Removed,
                details: vec![ChangeDetailDto {
                    description: "eliminar".to_owned(),
                    up_sql: "DROP TABLE \"public\".\"customers\";".to_owned(),
                    down_sql: None,
                    risk: RiskDto::Breaking,
                    impact: Vec::new(),
                    manual: false,
                }],
            }],
            // Un DTO manipulado con riesgo bajo no rebaja el riesgo real.
            risk: RiskDto::Safe,
        };

        let diff = diff_from_dto(&dto).expect("diff");
        assert_eq!(diff.risk(), RiskLevel::Breaking);
        assert_eq!(diff.changes()[0].kind(), ChangeKind::Removed);
        assert_eq!(
            diff.changes()[0].details()[0].up_sql(),
            Some("DROP TABLE \"public\".\"customers\";")
        );
    }

    #[test]
    fn f_09_3_plan_from_dto_ignores_forged_risk_and_destructive_flag() {
        let dto = MigrationPlanDto {
            target: target("conn-b"),
            steps: vec![MigrationStepDto {
                order: 1,
                up_sql: "DROP TABLE \"public\".\"customers\";".to_owned(),
                down_sql: None,
                risk: RiskDto::Breaking,
                impact: Vec::new(),
                manual: false,
            }],
            risk: RiskDto::Safe,
            destructive: false,
            script: "SELECT 1;".to_owned(),
        };

        let plan = plan_from_dto(&dto).expect("plan");
        assert_eq!(plan.risk(), RiskLevel::Breaking);
        assert!(plan.destructive());
        assert_eq!(plan.script(), "DROP TABLE \"public\".\"customers\";");
    }

    #[test]
    fn f_09_3_empty_up_sql_becomes_a_manual_step() {
        let dto = MigrationPlanDto {
            target: target("conn-b"),
            steps: vec![MigrationStepDto {
                order: 1,
                up_sql: String::new(),
                down_sql: None,
                risk: RiskDto::Warning,
                impact: Vec::new(),
                manual: false,
            }],
            risk: RiskDto::Warning,
            destructive: false,
            script: String::new(),
        };

        let plan = plan_from_dto(&dto).expect("plan");
        assert!(plan.steps()[0].is_manual());
    }
}
