// SPDX-License-Identifier: GPL-3.0-or-later

//! Plan de migración derivado de un diff (F-09.3).
//!
//! El plan solo ordena y agrega los detalles que ya calculó el diff: no genera SQL nuevo ni
//! decide el riesgo. Un detalle sin `up_sql` se conserva como paso manual para que la UI lo
//! muestre y `schema.apply_migration` lo rechace antes de tocar la base de datos.

use std::collections::BTreeSet;

use crate::shared::{AppResult, DomainError};

use super::{RiskLevel, SchemaDiff};

/// Paso ordenado de una migración.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationStep {
    order: u32,
    up_sql: Option<String>,
    down_sql: Option<String>,
    risk: RiskLevel,
    impact: Vec<String>,
}

impl MigrationStep {
    pub fn new(
        order: u32,
        up_sql: Option<String>,
        down_sql: Option<String>,
        risk: RiskLevel,
        impact: Vec<String>,
    ) -> AppResult<Self> {
        if order == 0 {
            return Err(DomainError::new(
                "schema.invalid-plan",
                "El orden de un paso empieza en 1",
            ));
        }

        Ok(Self {
            order,
            up_sql: normalize_sql(up_sql),
            down_sql: normalize_sql(down_sql),
            risk,
            impact,
        })
    }

    pub fn order(&self) -> u32 {
        self.order
    }

    pub fn up_sql(&self) -> Option<&str> {
        self.up_sql.as_deref()
    }

    pub fn down_sql(&self) -> Option<&str> {
        self.down_sql.as_deref()
    }

    pub fn risk(&self) -> RiskLevel {
        self.risk
    }

    pub fn impact(&self) -> &[String] {
        &self.impact
    }

    /// El motor no permite automatizar el paso.
    pub fn is_manual(&self) -> bool {
        self.up_sql.is_none()
    }
}

/// Plan ordenado y agregado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationPlan {
    steps: Vec<MigrationStep>,
    risk: RiskLevel,
    destructive: bool,
    script: String,
}

impl MigrationPlan {
    /// Aplana el diff en pasos, en el orden en que el diff los produjo.
    pub fn from_diff(diff: &SchemaDiff) -> AppResult<Self> {
        let mut steps = Vec::new();
        let mut order = 0u32;

        for change in diff.changes() {
            for detail in change.details() {
                order = order.checked_add(1).ok_or_else(|| {
                    DomainError::new("schema.invalid-plan", "El plan tiene demasiados pasos")
                })?;
                steps.push(MigrationStep::new(
                    order,
                    detail.up_sql().map(str::to_owned),
                    detail.down_sql().map(str::to_owned),
                    detail.risk(),
                    detail.impact().to_vec(),
                )?);
            }
        }

        Self::new(steps)
    }

    /// Construye el plan y **recalcula** riesgo y destructividad.
    ///
    /// Se usa también al aplicar: el riesgo que llega del DTO nunca se confía.
    pub fn new(mut steps: Vec<MigrationStep>) -> AppResult<Self> {
        steps.sort_by_key(MigrationStep::order);

        let mut seen = BTreeSet::new();
        for step in &steps {
            if !seen.insert(step.order()) {
                return Err(DomainError::new(
                    "schema.invalid-plan",
                    "El plan tiene dos pasos con el mismo orden",
                )
                .with_detail("order", step.order().to_string()));
            }
        }

        let risk = steps
            .iter()
            .map(MigrationStep::risk)
            .max()
            .unwrap_or(RiskLevel::Safe);
        let destructive = steps.iter().any(|step| step.risk().is_breaking());
        let script = steps
            .iter()
            .filter_map(MigrationStep::up_sql)
            .map(str::trim)
            .filter(|sql| !sql.is_empty())
            .collect::<Vec<_>>()
            .join("\n");

        Ok(Self {
            steps,
            risk,
            destructive,
            script,
        })
    }

    pub fn steps(&self) -> &[MigrationStep] {
        &self.steps
    }

    pub fn risk(&self) -> RiskLevel {
        self.risk
    }

    /// `true` si algún paso es destructivo y exige confirmación.
    pub fn destructive(&self) -> bool {
        self.destructive
    }

    /// Script exacto que ejecuta el plan. Cada paso ya termina en `;`.
    pub fn script(&self) -> &str {
        &self.script
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }
}

fn normalize_sql(sql: Option<String>) -> Option<String> {
    sql.map(|sql| sql.trim().to_owned())
        .filter(|sql| !sql.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::domain::{ChangeDetail, ChangeKind, ObjectChange};

    fn detail(
        description: &str,
        up: Option<&str>,
        down: Option<&str>,
        risk: RiskLevel,
    ) -> ChangeDetail {
        ChangeDetail::new(
            description,
            up.map(str::to_owned),
            down.map(str::to_owned),
            risk,
            Vec::new(),
        )
    }

    fn diff(changes: Vec<ObjectChange>) -> SchemaDiff {
        SchemaDiff::new(changes)
    }

    #[test]
    fn f_09_3_plan_orders_steps_and_keeps_down_sql() {
        let diff = diff(vec![
            ObjectChange::new(
                "public.customers",
                ChangeKind::Added,
                vec![detail(
                    "crear customers",
                    Some("CREATE TABLE \"public\".\"customers\" (\"id\" integer NOT NULL);"),
                    Some("DROP TABLE \"public\".\"customers\";"),
                    RiskLevel::Safe,
                )],
            ),
            ObjectChange::new(
                "public.legacy",
                ChangeKind::Removed,
                vec![detail(
                    "eliminar legacy",
                    Some("DROP TABLE \"public\".\"legacy\";"),
                    Some("CREATE TABLE \"public\".\"legacy\" (\"id\" integer NOT NULL);"),
                    RiskLevel::Breaking,
                )],
            ),
        ]);

        let plan = MigrationPlan::from_diff(&diff).expect("plan");

        assert_eq!(plan.steps().len(), 2);
        assert_eq!(plan.steps()[0].order(), 1);
        assert_eq!(plan.steps()[1].order(), 2);
        assert_eq!(
            plan.steps()[0].up_sql(),
            Some("CREATE TABLE \"public\".\"customers\" (\"id\" integer NOT NULL);")
        );
        assert_eq!(
            plan.steps()[0].down_sql(),
            Some("DROP TABLE \"public\".\"customers\";")
        );
        assert_eq!(plan.risk(), RiskLevel::Breaking);
        assert!(plan.destructive());
        assert_eq!(
            plan.script(),
            "CREATE TABLE \"public\".\"customers\" (\"id\" integer NOT NULL);\n\
             DROP TABLE \"public\".\"legacy\";"
        );
    }

    #[test]
    fn f_09_3_risk_is_the_maximum_and_destructive_only_for_breaking() {
        let safe = MigrationPlan::from_diff(&diff(vec![ObjectChange::new(
            "public.customers",
            ChangeKind::Added,
            vec![detail(
                "crear",
                Some("CREATE TABLE \"public\".\"customers\" (\"id\" integer);"),
                None,
                RiskLevel::Safe,
            )],
        )]))
        .expect("plan");
        assert_eq!(safe.risk(), RiskLevel::Safe);
        assert!(!safe.destructive());

        let warning = MigrationPlan::from_diff(&diff(vec![ObjectChange::new(
            "public.orders",
            ChangeKind::Modified,
            vec![detail(
                "fk",
                Some("ALTER TABLE \"public\".\"orders\" ADD FOREIGN KEY (\"customer_id\") REFERENCES \"public\".\"customers\" (\"id\");"),
                None,
                RiskLevel::Warning,
            )],
        )]))
        .expect("plan");
        assert_eq!(warning.risk(), RiskLevel::Warning);
        assert!(!warning.destructive());
    }

    #[test]
    fn f_09_3_manual_steps_are_preserved_and_make_the_plan_destructive() {
        let diff = diff(vec![ObjectChange::new(
            "public.customers",
            ChangeKind::Modified,
            vec![detail(
                "cambio de tipo no automatizable",
                None,
                None,
                RiskLevel::Breaking,
            )],
        )]);

        let plan = MigrationPlan::from_diff(&diff).expect("plan");

        assert_eq!(plan.steps().len(), 1);
        assert!(plan.steps()[0].is_manual());
        assert_eq!(plan.steps()[0].up_sql(), None);
        assert!(plan.destructive());
        assert_eq!(plan.script(), "");
    }

    #[test]
    fn f_09_3_duplicate_orders_are_rejected() {
        let steps = vec![
            MigrationStep::new(
                1,
                Some("CREATE TABLE a (id integer);".to_owned()),
                None,
                RiskLevel::Safe,
                Vec::new(),
            )
            .expect("paso"),
            MigrationStep::new(
                1,
                Some("CREATE TABLE b (id integer);".to_owned()),
                None,
                RiskLevel::Safe,
                Vec::new(),
            )
            .expect("paso"),
        ];

        let error = MigrationPlan::new(steps).expect_err("orden duplicado");
        assert_eq!(error.code(), "schema.invalid-plan");
    }

    #[test]
    fn f_09_3_zero_order_is_rejected() {
        let error = MigrationStep::new(
            0,
            Some("CREATE TABLE a (id integer);".to_owned()),
            None,
            RiskLevel::Safe,
            Vec::new(),
        )
        .expect_err("orden cero");
        assert_eq!(error.code(), "schema.invalid-plan");
    }
}
