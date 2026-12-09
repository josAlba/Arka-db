// SPDX-License-Identifier: GPL-3.0-or-later

//! DTOs y mensajes del contexto `schema`.
//!
//! Cubre dos responsabilidades:
//! - el grafo ER (F-04): layout determinista calculado en el núcleo y pintado por la UI;
//! - DDL, comparación de esquemas y migraciones (F-09).
//!
//! El riesgo (`RiskDto`) y el plan (`MigrationPlanDto`) los calcula el dominio. La UI solo los
//! muestra y pide confirmación; nunca decide el riesgo ni inventa SQL.

use serde::{Deserialize, Serialize};

use crate::catalog::TableDto;
use crate::query::QueryConfirmationDto;
use crate::{CommandMessage, ErrorDto, Message, MessageKind, QueryMessage};

/// Cardinalidad de una arista del grafo ER.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CardinalityDto {
    OneToOne,
    OneToMany,
    ManyToMany,
}

impl CardinalityDto {
    /// Etiqueta estable para la UI (`1:1`, `1:N`, `N:M`).
    pub fn label(self) -> &'static str {
        match self {
            Self::OneToOne => "1:1",
            Self::OneToMany => "1:N",
            Self::ManyToMany => "N:M",
        }
    }
}

/// Nodo del grafo: una tabla o vista con su posición ya calculada.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphNodeDto {
    pub schema: String,
    pub table: TableDto,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Arista del padre (`from`, referenciado) al hijo (`to`, con la clave foránea).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphEdgeDto {
    pub from: usize,
    pub to: usize,
    pub cardinality: CardinalityDto,
    pub label: String,
}

/// Grafo ER de una base de datos, con posiciones deterministas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaGraphDto {
    pub connection: String,
    pub database: String,
    pub nodes: Vec<GraphNodeDto>,
    pub edges: Vec<GraphEdgeDto>,
    pub width: f64,
    pub height: f64,
}

/// Construye el grafo ER de una base de datos de una conexión.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadSchemaGraph {
    pub connection: String,
    pub database: String,
}

impl Message for ReadSchemaGraph {
    const TYPE: &'static str = "schema.graph";
    const KIND: MessageKind = MessageKind::Query;
    type Output = SchemaGraphDto;
}

impl QueryMessage for ReadSchemaGraph {}

// ---------------------------------------------------------------------------
// F-09 · DDL, diff y migraciones
// ---------------------------------------------------------------------------

/// Nivel de riesgo de un cambio de esquema (F-05.2, F-09.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RiskDto {
    /// Aditivo o reversible sin pérdida de datos.
    Safe,
    /// Puede fallar con datos existentes o requiere una ventana.
    Warning,
    /// Destructivo o con pérdida de datos: exige confirmación explícita.
    Breaking,
}

/// Clase de un cambio de objeto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKindDto {
    Added,
    Removed,
    Modified,
}

/// Dialecto SQL con el que el núcleo generó el DDL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DialectDto {
    Postgres,
    Mysql,
    Mariadb,
    Sqlite,
}

/// Origen y destino de una comparación de esquemas.
///
/// `connection` es el id del perfil guardado; `database` y `schema` son nombres del catálogo.
/// En MySQL/MariaDB el nombre de la base y el del esquema coinciden.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaTargetDto {
    pub connection: String,
    pub database: String,
    pub schema: String,
}

/// DDL de un objeto, generado por el dialecto del motor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DdlDto {
    pub sql: String,
    pub dialect: DialectDto,
}

/// Lee el DDL de una tabla.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadDdl {
    pub connection: String,
    pub database: String,
    pub schema: String,
    pub table: String,
}

impl Message for ReadDdl {
    const TYPE: &'static str = "schema.ddl";
    const KIND: MessageKind = MessageKind::Query;
    type Output = DdlDto;
}

impl QueryMessage for ReadDdl {}

/// Detalle exacto de un cambio: SQL de ida, vuelta y riesgo.
///
/// `up_sql` es la sentencia que aplica el cambio al destino. `down_sql` solo existe cuando el
/// cambio es reversible de forma segura. `manual` indica que el motor no permite automatizar el
/// cambio (por ejemplo, un `ALTER COLUMN TYPE` en SQLite) y que `up_sql` está vacío.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeDetailDto {
    pub description: String,
    #[serde(default)]
    pub up_sql: String,
    #[serde(default)]
    pub down_sql: Option<String>,
    pub risk: RiskDto,
    /// Objetos del catálogo afectados (claves foráneas entrantes, por ejemplo).
    #[serde(default)]
    pub impact: Vec<String>,
    #[serde(default)]
    pub manual: bool,
}

/// Cambio de un objeto del esquema.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectChangeDto {
    /// Nombre cualificado mostrado al usuario (`esquema.tabla`).
    pub object: String,
    pub kind: ChangeKindDto,
    #[serde(default)]
    pub details: Vec<ChangeDetailDto>,
}

/// Diff entre dos esquemas.
///
/// `left` es la referencia y `right` el destino: los pasos de una migración llevan `right` al
/// estado de `left`. El riesgo global lo calcula el dominio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaDiffDto {
    pub left: SchemaTargetDto,
    pub right: SchemaTargetDto,
    #[serde(default)]
    pub changes: Vec<ObjectChangeDto>,
    pub risk: RiskDto,
}

/// Compara dos esquemas y devuelve sus diferencias.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompareSchemas {
    pub left: SchemaTargetDto,
    pub right: SchemaTargetDto,
}

impl Message for CompareSchemas {
    const TYPE: &'static str = "schema.diff";
    const KIND: MessageKind = MessageKind::Query;
    type Output = SchemaDiffDto;
}

impl QueryMessage for CompareSchemas {}

/// Paso ordenado de una migración.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationStepDto {
    /// Orden de aplicación, empezando en 1.
    pub order: u32,
    pub up_sql: String,
    #[serde(default)]
    pub down_sql: Option<String>,
    pub risk: RiskDto,
    #[serde(default)]
    pub impact: Vec<String>,
    /// El motor no permite automatizar el paso: `up_sql` está vacío.
    #[serde(default)]
    pub manual: bool,
}

/// Plan de migración ordenado desde un diff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationPlanDto {
    /// Esquema destino sobre el que se aplican los pasos (`diff.right`).
    pub target: SchemaTargetDto,
    pub steps: Vec<MigrationStepDto>,
    pub risk: RiskDto,
    /// `true` si algún paso es destructivo y exige confirmación.
    pub destructive: bool,
    /// Script exacto que ejecuta el plan, con los pasos unidos por saltos de línea. El token de
    /// confirmación se liga a este texto.
    #[serde(default)]
    pub script: String,
}

/// Genera el plan de migración de un diff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanMigration {
    pub diff: SchemaDiffDto,
}

impl Message for PlanMigration {
    const TYPE: &'static str = "schema.plan";
    const KIND: MessageKind = MessageKind::Query;
    type Output = MigrationPlanDto;
}

impl QueryMessage for PlanMigration {}

/// Resultado de aplicar una migración.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationOutcomeDto {
    /// `false` si algún paso falló o el motor no confirmó la transacción.
    pub applied: bool,
    /// Orden del paso que falló, si aplica.
    #[serde(default)]
    pub failed_step: Option<u32>,
    #[serde(default)]
    pub error: Option<ErrorDto>,
}

/// Aplica un plan de migración con las guardias de F-09.4.
///
/// Exige previsualización y confirmación. Un plan destructivo necesita un token firmado; en
/// producción, además, la sesión desbloqueada y el nombre exacto del esquema destino.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyMigration {
    pub plan: MigrationPlanDto,
    #[serde(default)]
    pub confirmation: Option<QueryConfirmationDto>,
    #[serde(default)]
    pub confirm_typed: Option<String>,
}

impl Message for ApplyMigration {
    const TYPE: &'static str = "schema.apply_migration";
    const KIND: MessageKind = MessageKind::Command;
    type Output = MigrationOutcomeDto;
}

impl CommandMessage for ApplyMigration {}

// La UI necesita recibir el resultado (no solo un id) porque incluye el paso fallido.
impl crate::CommandOutput for MigrationOutcomeDto {}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(connection: &str, database: &str, schema: &str) -> SchemaTargetDto {
        SchemaTargetDto {
            connection: connection.to_owned(),
            database: database.to_owned(),
            schema: schema.to_owned(),
        }
    }

    #[test]
    fn f_09_1_ddl_message_is_a_query_with_a_stable_type() {
        assert_eq!(ReadDdl::TYPE, "schema.ddl");
        assert_eq!(ReadDdl::KIND, MessageKind::Query);
    }

    #[test]
    fn f_09_2_compare_and_plan_are_queries_and_apply_is_a_command() {
        assert_eq!(CompareSchemas::TYPE, "schema.diff");
        assert_eq!(CompareSchemas::KIND, MessageKind::Query);
        assert_eq!(PlanMigration::TYPE, "schema.plan");
        assert_eq!(PlanMigration::KIND, MessageKind::Query);
        assert_eq!(ApplyMigration::TYPE, "schema.apply_migration");
        assert_eq!(ApplyMigration::KIND, MessageKind::Command);
    }

    #[test]
    fn f_09_2_diff_serializes_camel_case_and_lowercase_enums() {
        let diff = SchemaDiffDto {
            left: target("conn-a", "shop", "public"),
            right: target("conn-b", "shop", "public"),
            changes: vec![ObjectChangeDto {
                object: "public.orders".to_owned(),
                kind: ChangeKindDto::Modified,
                details: vec![ChangeDetailDto {
                    description: "Columna `note` añadida".to_owned(),
                    up_sql: "ALTER TABLE \"public\".\"orders\" ADD COLUMN \"note\" text;"
                        .to_owned(),
                    down_sql: Some(
                        "ALTER TABLE \"public\".\"orders\" DROP COLUMN \"note\";".to_owned(),
                    ),
                    risk: RiskDto::Safe,
                    impact: Vec::new(),
                    manual: false,
                }],
            }],
            risk: RiskDto::Safe,
        };

        let value = serde_json::to_value(&diff).expect("serializa");
        assert_eq!(value["left"]["connection"], serde_json::json!("conn-a"));
        assert_eq!(value["right"]["schema"], serde_json::json!("public"));
        assert_eq!(value["changes"][0]["kind"], serde_json::json!("modified"));
        assert_eq!(
            value["changes"][0]["details"][0]["risk"],
            serde_json::json!("safe")
        );
        assert_eq!(
            value["changes"][0]["details"][0]["manual"],
            serde_json::json!(false)
        );
        assert_eq!(value["risk"], serde_json::json!("safe"));
    }

    #[test]
    fn f_09_3_plan_round_trips_and_outcome_carries_the_failed_step() {
        let plan = MigrationPlanDto {
            target: target("conn-b", "shop", "public"),
            steps: vec![MigrationStepDto {
                order: 1,
                up_sql: "DROP TABLE \"public\".\"audit_log\";".to_owned(),
                down_sql: None,
                risk: RiskDto::Breaking,
                impact: vec!["public.orders".to_owned()],
                manual: false,
            }],
            risk: RiskDto::Breaking,
            destructive: true,
            script: "DROP TABLE \"public\".\"audit_log\";".to_owned(),
        };

        let value = serde_json::to_value(&plan).expect("serializa");
        assert_eq!(value["destructive"], serde_json::json!(true));
        assert_eq!(value["steps"][0]["order"], serde_json::json!(1));
        assert_eq!(value["steps"][0]["risk"], serde_json::json!("breaking"));

        let outcome = MigrationOutcomeDto {
            applied: false,
            failed_step: Some(1),
            error: Some(ErrorDto::new("pg.unknown_table", "No existe la tabla")),
        };
        let value = serde_json::to_value(&outcome).expect("serializa");
        assert_eq!(value["applied"], serde_json::json!(false));
        assert_eq!(value["failedStep"], serde_json::json!(1));
        assert_eq!(
            value["error"]["code"],
            serde_json::json!("pg.unknown_table")
        );
    }

    #[test]
    fn f_09_4_apply_accepts_legacy_payloads_without_confirmation() {
        let payload = serde_json::json!({
            "plan": {
                "target": {
                    "connection": "conn-b",
                    "database": "shop",
                    "schema": "public"
                },
                "steps": [],
                "risk": "safe",
                "destructive": false
            }
        });

        let message: ApplyMigration = serde_json::from_value(payload).expect("payload antiguo");
        assert!(message.confirmation.is_none());
        assert!(message.confirm_typed.is_none());
        assert_eq!(message.plan.target.schema, "public");
        assert!(message.plan.script.is_empty());
    }
}
