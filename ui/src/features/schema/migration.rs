// SPDX-License-Identifier: GPL-3.0-or-later

//! Lógica pura de diff y migraciones (F-09.2/F-09.3/F-09.4).
//!
//! Agrupa y filtra cambios, ordena pasos, traduce riesgos y construye la confirmación firmada
//! que exige el backend. El token y el riesgo los calcula el dominio; aquí solo se validan y se
//! presentan sin inventar SQL ni decisiones de seguridad.

use arka_db_contract::query::{QueryConfirmationDto, QueryPreviewDto};
use arka_db_contract::schema::{
    ChangeDetailDto, ChangeKindDto, MigrationPlanDto, MigrationStepDto, ObjectChangeDto, RiskDto,
    SchemaDiffDto, SchemaTargetDto,
};

use crate::i18n::{t, tf};

/// Filtro por tipo de objeto del diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindFilter {
    All,
    Added,
    Removed,
    Modified,
}

impl KindFilter {
    pub const ALL: [Self; 4] = [Self::All, Self::Added, Self::Removed, Self::Modified];

    pub fn key(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Added => "added",
            Self::Removed => "removed",
            Self::Modified => "modified",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => t("migration.kind.all"),
            Self::Added => t("migration.kind.added"),
            Self::Removed => t("migration.kind.removed"),
            Self::Modified => t("migration.kind.modified"),
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "added" => Self::Added,
            "removed" => Self::Removed,
            "modified" => Self::Modified,
            _ => Self::All,
        }
    }

    pub fn accepts(self, kind: ChangeKindDto) -> bool {
        matches!(
            (self, kind),
            (Self::All, _)
                | (Self::Added, ChangeKindDto::Added)
                | (Self::Removed, ChangeKindDto::Removed)
                | (Self::Modified, ChangeKindDto::Modified)
        )
    }
}

/// Filtro por riesgo del diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiskFilter {
    All,
    Safe,
    Warning,
    Breaking,
}

impl RiskFilter {
    pub const ALL: [Self; 4] = [Self::All, Self::Safe, Self::Warning, Self::Breaking];

    pub fn key(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Safe => "safe",
            Self::Warning => "warning",
            Self::Breaking => "breaking",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => t("migration.risk.all"),
            Self::Safe => t("migration.risk.safe_plural"),
            Self::Warning => t("migration.risk.warning_plural"),
            Self::Breaking => t("migration.risk.breaking_plural"),
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "safe" => Self::Safe,
            "warning" => Self::Warning,
            "breaking" => Self::Breaking,
            _ => Self::All,
        }
    }

    pub fn accepts(self, risk: RiskDto) -> bool {
        matches!(
            (self, risk),
            (Self::All, _)
                | (Self::Safe, RiskDto::Safe)
                | (Self::Warning, RiskDto::Warning)
                | (Self::Breaking, RiskDto::Breaking)
        )
    }
}

/// Objeto del diff ya agrupado, con el riesgo máximo de los detalles visibles.
#[derive(Debug, Clone, PartialEq)]
pub struct DiffObjectView {
    pub object: String,
    pub kind: ChangeKindDto,
    pub risk: RiskDto,
    pub details: Vec<ChangeDetailDto>,
}

/// Objetos visibles tras aplicar los filtros de tipo y riesgo.
///
/// El filtro de riesgo también recorta los detalles: si un objeto tiene un cambio seguro y otro
/// destructivo, al filtrar por destructivo solo se muestra este último y el objeto pasa a
/// `breaking`. Un objeto sin detalles solo aparece con el filtro «todos».
pub fn diff_objects(
    diff: &SchemaDiffDto,
    kind: KindFilter,
    risk: RiskFilter,
) -> Vec<DiffObjectView> {
    diff.changes
        .iter()
        .filter_map(|change| diff_object(change, kind, risk))
        .collect()
}

fn diff_object(
    change: &ObjectChangeDto,
    kind: KindFilter,
    risk: RiskFilter,
) -> Option<DiffObjectView> {
    if !kind.accepts(change.kind) {
        return None;
    }

    let details: Vec<ChangeDetailDto> = change
        .details
        .iter()
        .filter(|detail| risk.accepts(detail.risk))
        .cloned()
        .collect();

    if details.is_empty() && (risk != RiskFilter::All || !change.details.is_empty()) {
        return None;
    }

    let risk = details
        .iter()
        .map(|detail| detail.risk)
        .max()
        .unwrap_or(RiskDto::Safe);

    Some(DiffObjectView {
        object: change.object.clone(),
        kind: change.kind,
        risk,
        details,
    })
}

/// Recuento del diff por tipo y por riesgo (sobre los detalles).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiffCounts {
    pub objects: usize,
    pub added: usize,
    pub removed: usize,
    pub modified: usize,
    pub safe: usize,
    pub warning: usize,
    pub breaking: usize,
}

pub fn diff_counts(diff: &SchemaDiffDto) -> DiffCounts {
    let mut counts = DiffCounts {
        objects: diff.changes.len(),
        ..DiffCounts::default()
    };
    for change in &diff.changes {
        match change.kind {
            ChangeKindDto::Added => counts.added += 1,
            ChangeKindDto::Removed => counts.removed += 1,
            ChangeKindDto::Modified => counts.modified += 1,
        }
        for detail in &change.details {
            match detail.risk {
                RiskDto::Safe => counts.safe += 1,
                RiskDto::Warning => counts.warning += 1,
                RiskDto::Breaking => counts.breaking += 1,
            }
        }
    }
    counts
}

/// Símbolo de un tipo de cambio: nunca se depende solo del color.
pub fn kind_symbol(kind: ChangeKindDto) -> &'static str {
    match kind {
        ChangeKindDto::Added => "+",
        ChangeKindDto::Removed => "−",
        ChangeKindDto::Modified => "~",
    }
}

pub fn kind_label(kind: ChangeKindDto) -> &'static str {
    match kind {
        ChangeKindDto::Added => t("migration.change.added"),
        ChangeKindDto::Removed => t("migration.change.removed"),
        ChangeKindDto::Modified => t("migration.change.modified"),
    }
}

pub fn kind_class(kind: ChangeKindDto) -> &'static str {
    match kind {
        ChangeKindDto::Added => "added",
        ChangeKindDto::Removed => "removed",
        ChangeKindDto::Modified => "modified",
    }
}

/// Valida el formulario del diff: las dos partes necesitan conexión y base.
pub fn validate_targets(
    left: &SchemaTargetDto,
    right: &SchemaTargetDto,
) -> Result<(), &'static str> {
    if left.connection.trim().is_empty() || right.connection.trim().is_empty() {
        return Err(t("migration.error.connection"));
    }
    if left.database.trim().is_empty() || right.database.trim().is_empty() {
        return Err(t("migration.error.database"));
    }
    Ok(())
}

/// Símbolo, etiqueta y clase CSS del riesgo.
pub fn risk_symbol(risk: RiskDto) -> &'static str {
    match risk {
        RiskDto::Safe => "✓",
        RiskDto::Warning => "!",
        RiskDto::Breaking => "✕",
    }
}

pub fn risk_label(risk: RiskDto) -> &'static str {
    match risk {
        RiskDto::Safe => t("migration.risk.safe"),
        RiskDto::Warning => t("migration.risk.warning"),
        RiskDto::Breaking => t("migration.risk.breaking"),
    }
}

pub fn risk_class(risk: RiskDto) -> &'static str {
    match risk {
        RiskDto::Safe => "safe",
        RiskDto::Warning => "warning",
        RiskDto::Breaking => "breaking",
    }
}

/// Pasos ordenados por `order`, sin confiar en el orden de llegada del backend.
pub fn ordered_steps(plan: &MigrationPlanDto) -> Vec<&MigrationStepDto> {
    let mut steps: Vec<&MigrationStepDto> = plan.steps.iter().collect();
    steps.sort_by_key(|step| step.order);
    steps
}

/// Órdenes de los pasos que el motor no puede automatizar.
pub fn manual_step_orders(plan: &MigrationPlanDto) -> Vec<u32> {
    ordered_steps(plan)
        .into_iter()
        .filter(|step| step.manual)
        .map(|step| step.order)
        .collect()
}

/// Motivo por el que el plan no se puede aplicar desde la UI, si lo hay.
///
/// Los pasos manuales bloquean el plan completo: aplicar solo una parte dejaría el esquema a
/// medio migrar y el `down` ya no representaría el estado real.
pub fn apply_blocker(plan: &MigrationPlanDto) -> Option<&'static str> {
    if plan.steps.is_empty() {
        return Some(t("migration.blocker.no_steps"));
    }
    if plan.script.trim().is_empty() {
        return Some(t("migration.blocker.no_script"));
    }
    if plan.steps.iter().any(|step| step.manual) {
        return Some(t("migration.blocker.manual"));
    }
    None
}

/// Nombre que se debe escribir para confirmar en producción: el esquema destino o, si está
/// vacío (MySQL/MariaDB), la base de datos.
pub fn expected_confirmation_name(target: &SchemaTargetDto) -> &str {
    let schema = target.schema.trim();
    if schema.is_empty() {
        target.database.trim()
    } else {
        schema
    }
}

/// `true` si algún paso o el plan completo es destructivo.
///
/// No confía solo en `plan.destructive`: el backend recalcula el riesgo y un paso `breaking`
/// obliga a confirmar aunque el DTO lo marque como no destructivo.
pub fn plan_is_destructive(plan: &MigrationPlanDto) -> bool {
    plan.destructive
        || plan.risk == RiskDto::Breaking
        || plan.steps.iter().any(|step| step.risk == RiskDto::Breaking)
}

/// La confirmación tipada se exige cuando el dominio la pide o, en producción, si el plan es
/// destructivo.
pub fn typed_confirmation_required(
    preview: &QueryPreviewDto,
    plan: &MigrationPlanDto,
    production: bool,
) -> bool {
    preview.requires_typed_confirmation || (production && plan_is_destructive(plan))
}

/// La confirmación tipada debe coincidir con el nombre esperado, ignorando extremos.
pub fn typed_confirmation_matches(expected: &str, typed: &str) -> bool {
    let expected = expected.trim();
    !expected.is_empty() && typed.trim() == expected
}

/// Confirmación lista para `schema.apply_migration`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyPacket {
    pub confirmation: Option<QueryConfirmationDto>,
    pub confirm_typed: Option<String>,
}

/// Construye y valida la confirmación del plan (F-09.4).
///
/// Nunca aplica nada: solo devuelve el paquete o el motivo exacto por el que falta. Un plan
/// destructivo exige token aunque la vista previa no lo marque, para no ejecutar «por si acaso».
pub fn prepare_apply(
    preview: &QueryPreviewDto,
    plan: &MigrationPlanDto,
    production: bool,
    typed: &str,
) -> Result<ApplyPacket, &'static str> {
    if let Some(reason) = apply_blocker(plan) {
        return Err(reason);
    }

    let typed_required = typed_confirmation_required(preview, plan, production);
    let typed_value = if typed_required {
        let expected = expected_confirmation_name(&plan.target);
        if !typed_confirmation_matches(expected, typed) {
            return Err(t("migration.error.typed"));
        }
        Some(typed.trim().to_owned())
    } else {
        None
    };

    let token_required =
        preview.requires_confirmation || preview.destructive || plan_is_destructive(plan);
    let confirmation = if token_required {
        let token = preview
            .token
            .clone()
            .filter(|token| !token.trim().is_empty())
            .ok_or(t("migration.error.token"))?;
        Some(QueryConfirmationDto {
            token,
            typed: typed_value.clone(),
        })
    } else {
        None
    };

    Ok(ApplyPacket {
        confirmation,
        confirm_typed: typed_value,
    })
}

/// SQL de un paso o del script, sin espacios sobrantes en los extremos. El texto que se envía
/// al backend sigue siendo el original de `plan.script`; esto es solo para mostrar.
pub fn display_sql(sql: &str) -> &str {
    sql.trim()
}

/// Script que se muestra. La copia y el envío usan `plan.script` exacto: el token está ligado a
/// ese texto y cualquier normalización rompería la confirmación.
pub fn script_for_display(plan: &MigrationPlanDto) -> &str {
    plan.script.trim_end()
}

/// Busca el paso que falló por su orden.
pub fn failed_step(plan: &MigrationPlanDto, order: u32) -> Option<&MigrationStepDto> {
    plan.steps.iter().find(|step| step.order == order)
}

/// Describe el riesgo del plan completo y sus pasos.
pub fn plan_summary(plan: &MigrationPlanDto) -> String {
    let steps = plan.steps.len();
    let manual = manual_step_orders(plan).len();
    let mut summary = tf(
        if steps == 1 {
            "migration.summary.one"
        } else {
            "migration.summary.many"
        },
        &[
            ("steps", &steps.to_string()),
            ("risk", risk_label(plan.risk)),
        ],
    );
    if plan_is_destructive(plan) {
        summary.push_str(t("migration.summary.destructive"));
    }
    if manual > 0 {
        summary.push_str(&tf(
            if manual == 1 {
                "migration.summary.manual_one"
            } else {
                "migration.summary.manual_many"
            },
            &[("manual", &manual.to_string())],
        ));
    }
    summary
}

#[cfg(test)]
mod tests {
    use arka_db_contract::query::{StatementKindDto, StatementPreviewDto};

    use super::*;

    fn target(connection: &str, database: &str, schema: &str) -> SchemaTargetDto {
        SchemaTargetDto {
            connection: connection.to_owned(),
            database: database.to_owned(),
            schema: schema.to_owned(),
        }
    }

    fn detail(description: &str, risk: RiskDto, manual: bool) -> ChangeDetailDto {
        ChangeDetailDto {
            description: description.to_owned(),
            up_sql: if manual {
                String::new()
            } else {
                format!("ALTER TABLE t ADD COLUMN {description};")
            },
            down_sql: Some(format!("ALTER TABLE t DROP COLUMN {description};")),
            risk,
            impact: Vec::new(),
            manual,
        }
    }

    fn change(object: &str, kind: ChangeKindDto, details: Vec<ChangeDetailDto>) -> ObjectChangeDto {
        ObjectChangeDto {
            object: object.to_owned(),
            kind,
            details,
        }
    }

    fn diff() -> SchemaDiffDto {
        SchemaDiffDto {
            left: target("left", "shop", "public"),
            right: target("right", "shop", "public"),
            changes: vec![
                change(
                    "public.orders",
                    ChangeKindDto::Modified,
                    vec![
                        detail("note", RiskDto::Safe, false),
                        detail("legacy", RiskDto::Breaking, false),
                    ],
                ),
                change(
                    "public.audit",
                    ChangeKindDto::Removed,
                    vec![detail("audit", RiskDto::Warning, false)],
                ),
                change("public.new", ChangeKindDto::Added, Vec::new()),
            ],
            risk: RiskDto::Breaking,
        }
    }

    fn step(order: u32, risk: RiskDto, manual: bool) -> MigrationStepDto {
        MigrationStepDto {
            order,
            up_sql: if manual {
                String::new()
            } else {
                format!("ALTER TABLE t ADD COLUMN c{order} int;")
            },
            down_sql: Some(format!("ALTER TABLE t DROP COLUMN c{order};")),
            risk,
            impact: Vec::new(),
            manual,
        }
    }

    fn make_plan(steps: Vec<MigrationStepDto>, destructive: bool) -> MigrationPlanDto {
        let script = steps
            .iter()
            .filter(|step| !step.manual)
            .map(|step| step.up_sql.clone())
            .collect::<Vec<_>>()
            .join("\n");
        MigrationPlanDto {
            target: target("right", "shop", "public"),
            steps,
            risk: if destructive {
                RiskDto::Breaking
            } else {
                RiskDto::Safe
            },
            destructive,
            script,
        }
    }

    fn preview(
        destructive: bool,
        requires_confirmation: bool,
        requires_typed_confirmation: bool,
        token: Option<&str>,
    ) -> QueryPreviewDto {
        QueryPreviewDto {
            statements: vec![StatementPreviewDto {
                index: 0,
                start: 0,
                end: 1,
                kind: StatementKindDto::Ddl,
                write: true,
                destructive,
            }],
            destructive,
            requires_confirmation,
            requires_typed_confirmation,
            token: token.map(str::to_owned),
            expires_in_ms: 300_000,
        }
    }

    #[test]
    fn f_09_2_diff_filters_by_kind_and_risk_and_groups_by_object() {
        let diff = diff();

        let all = diff_objects(&diff, KindFilter::All, RiskFilter::All);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].risk, RiskDto::Breaking);
        assert_eq!(all[0].details.len(), 2);

        let breaking = diff_objects(&diff, KindFilter::All, RiskFilter::Breaking);
        assert_eq!(breaking.len(), 1);
        assert_eq!(breaking[0].object, "public.orders");
        assert_eq!(breaking[0].risk, RiskDto::Breaking);
        assert_eq!(breaking[0].details.len(), 1);
        assert_eq!(breaking[0].details[0].description, "legacy");

        let removed = diff_objects(&diff, KindFilter::Removed, RiskFilter::All);
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].kind, ChangeKindDto::Removed);
        assert_eq!(removed[0].risk, RiskDto::Warning);

        // Un objeto añadido sin detalles solo aparece con el filtro de riesgo «todos».
        assert!(diff_objects(&diff, KindFilter::Added, RiskFilter::Safe).is_empty());
        assert_eq!(
            diff_objects(&diff, KindFilter::Added, RiskFilter::All)[0].risk,
            RiskDto::Safe
        );
    }

    #[test]
    fn f_09_2_diff_counts_and_labels_do_not_depend_on_colour() {
        let counts = diff_counts(&diff());
        assert_eq!(counts.objects, 3);
        assert_eq!(counts.added, 1);
        assert_eq!(counts.removed, 1);
        assert_eq!(counts.modified, 1);
        assert_eq!(counts.safe, 1);
        assert_eq!(counts.warning, 1);
        assert_eq!(counts.breaking, 1);

        assert_eq!(kind_symbol(ChangeKindDto::Added), "+");
        assert_eq!(kind_label(ChangeKindDto::Removed), "Eliminado");
        // Rediseño: texto, no emoji (⛔ se pintaba como emoji).
        assert_eq!(risk_symbol(RiskDto::Breaking), "✕");
        assert_eq!(risk_label(RiskDto::Warning), "Atención");
        assert_eq!(risk_class(RiskDto::Safe), "safe");
    }

    #[test]
    fn f_09_2_diff_form_needs_a_connection_and_database_on_both_sides() {
        assert!(validate_targets(
            &target("left", "shop", "public"),
            &target("right", "shop", "public")
        )
        .is_ok());
        assert!(validate_targets(&target("", "shop", "public"), &target("r", "shop", "")).is_err());
        assert!(validate_targets(&target("l", "shop", ""), &target("r", "", "public")).is_err());
        // MySQL/MariaDB usan la base como esquema: un esquema vacío es válido.
        assert!(validate_targets(&target("l", "shop", ""), &target("r", "shop", "")).is_ok());
    }

    #[test]
    fn f_09_2_kind_and_risk_filter_keys_round_trip() {
        for filter in KindFilter::ALL {
            assert_eq!(KindFilter::from_key(filter.key()), filter);
        }
        for filter in RiskFilter::ALL {
            assert_eq!(RiskFilter::from_key(filter.key()), filter);
        }
        assert_eq!(KindFilter::from_key("desconocido"), KindFilter::All);
        assert_eq!(RiskFilter::from_key("desconocido"), RiskFilter::All);
    }

    #[test]
    fn f_09_3_steps_are_applied_in_order_and_manual_ones_block_the_plan() {
        let plan = make_plan(
            vec![
                step(3, RiskDto::Safe, false),
                step(1, RiskDto::Warning, false),
                step(2, RiskDto::Safe, true),
            ],
            false,
        );
        let orders: Vec<u32> = ordered_steps(&plan)
            .into_iter()
            .map(|step| step.order)
            .collect();
        assert_eq!(orders, [1, 2, 3]);
        assert_eq!(manual_step_orders(&plan), [2]);
        assert!(apply_blocker(&plan).is_some_and(|reason| reason.contains("pasos manuales")));

        let empty = make_plan(Vec::new(), false);
        assert_eq!(
            apply_blocker(&empty),
            Some("El plan no tiene pasos que aplicar.")
        );

        let clean = make_plan(vec![step(1, RiskDto::Safe, false)], false);
        assert_eq!(apply_blocker(&clean), None);
    }

    #[test]
    fn f_09_3_script_and_step_sql_are_only_trimmed_for_display() {
        let plan = make_plan(vec![step(1, RiskDto::Safe, false)], false);
        assert_eq!(display_sql("  ALTER TABLE t;\n"), "ALTER TABLE t;");
        assert_eq!(script_for_display(&plan), plan.script);
        assert_eq!(
            script_for_display(&MigrationPlanDto {
                script: "SELECT 1;\n".to_owned(),
                ..plan
            }),
            "SELECT 1;"
        );
    }

    #[test]
    fn f_09_4_expected_name_is_the_schema_or_the_database_when_empty() {
        assert_eq!(
            expected_confirmation_name(&target("c", "shop", "public")),
            "public"
        );
        assert_eq!(expected_confirmation_name(&target("c", "shop", "")), "shop");
        assert!(typed_confirmation_matches("public", " public "));
        assert!(!typed_confirmation_matches("public", "Public"));
        assert!(!typed_confirmation_matches("", ""));
    }

    #[test]
    fn f_09_4_production_destructive_requires_the_typed_name() {
        let plan = make_plan(vec![step(1, RiskDto::Breaking, false)], true);
        let preview = preview(true, true, false, Some("token-1"));

        assert!(typed_confirmation_required(&preview, &plan, true));
        assert!(!typed_confirmation_required(&preview, &plan, false));
        assert_eq!(
            prepare_apply(&preview, &plan, true, "otro"),
            Err("Escribe el nombre exacto del esquema de destino para confirmar.")
        );

        let packet = prepare_apply(&preview, &plan, true, " public ").expect("confirmación");
        assert_eq!(packet.confirm_typed.as_deref(), Some("public"));
        let confirmation = packet.confirmation.expect("token");
        assert_eq!(confirmation.token, "token-1");
        assert_eq!(confirmation.typed.as_deref(), Some("public"));
    }

    #[test]
    fn f_09_4_a_breaking_step_is_destructive_even_if_the_dto_says_otherwise() {
        let mut plan = make_plan(vec![step(1, RiskDto::Breaking, false)], false);
        plan.destructive = false;
        plan.risk = RiskDto::Safe;
        assert!(plan_is_destructive(&plan));
        assert!(typed_confirmation_required(
            &preview(false, false, false, None),
            &plan,
            true
        ));
        assert_eq!(
            prepare_apply(&preview(false, false, false, None), &plan, false, ""),
            Err("El token de confirmación caducó; vuelve a revisar el plan.")
        );
    }

    #[test]
    fn f_09_4_a_destructive_plan_without_token_never_applies() {
        let plan = make_plan(vec![step(1, RiskDto::Breaking, false)], true);
        let stale = preview(false, false, false, None);
        assert_eq!(
            prepare_apply(&stale, &plan, false, ""),
            Err("El token de confirmación caducó; vuelve a revisar el plan.")
        );

        // Un preview sin confirmación para un plan destructivo tampoco pasa.
        let clean = preview(false, false, false, Some("token-2"));
        assert!(prepare_apply(&clean, &plan, false, "").is_ok());

        // Un plan seguro sin token sí se puede aplicar sin confirmación.
        let safe_plan = make_plan(vec![step(1, RiskDto::Safe, false)], false);
        let safe_preview = preview(false, false, false, None);
        let packet = prepare_apply(&safe_preview, &safe_plan, false, "").expect("seguro");
        assert!(packet.confirmation.is_none());
    }

    #[test]
    fn f_09_4_failed_step_is_found_by_order() {
        let plan = make_plan(
            vec![
                step(1, RiskDto::Safe, false),
                step(2, RiskDto::Warning, false),
            ],
            false,
        );
        let failed = failed_step(&plan, 2).expect("paso");
        assert_eq!(failed.order, 2);
        assert!(failed.down_sql.is_some());
        assert!(failed_step(&plan, 9).is_none());
    }

    #[test]
    fn f_09_3_plan_summary_mentions_manual_steps_and_destructive_risk() {
        let plan = make_plan(
            vec![
                step(1, RiskDto::Breaking, false),
                step(2, RiskDto::Safe, true),
            ],
            true,
        );
        let summary = plan_summary(&plan);
        assert!(summary.contains("2 pasos"), "{summary}");
        assert!(summary.contains("destructivo"), "{summary}");
        assert!(summary.contains("1 manual"), "{summary}");
    }
}
