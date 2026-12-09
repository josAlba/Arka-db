// SPDX-License-Identifier: GPL-3.0-or-later

//! Diff puro entre dos esquemas (F-09.2).
//!
//! `reference` es el estado deseado y `target` el destino que se va a modificar. Por eso:
//! - `Added` significa que existe en `reference` y falta en `target` (hay que crearlo);
//! - `Removed` significa que existe en `target` y no en `reference` (hay que eliminarlo);
//! - el `up_sql` de cada detalle lleva `target` al estado de `reference`.
//!
//! El riesgo lo calcula este módulo; la UI nunca lo decide. El impacto solo enumera objetos que
//! el catálogo conoce (claves foráneas), nunca vistas, rutinas o triggers inventados.

use std::collections::{BTreeMap, BTreeSet};

use crate::catalog::domain::{Column, Database, ForeignKey, Schema, Table, TableKind};
use crate::shared::AppResult;

use super::ddl::{normalized_type, DdlGenerator, SqlDialect};

/// Nivel de riesgo de un cambio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RiskLevel {
    /// Aditivo o reversible sin pérdida de datos.
    Safe,
    /// Puede fallar con datos existentes o requiere una ventana.
    Warning,
    /// Destructivo o con pérdida de datos.
    Breaking,
}

impl RiskLevel {
    pub fn is_breaking(self) -> bool {
        self == Self::Breaking
    }
}

/// Clase de un cambio de objeto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChangeKind {
    Added,
    Removed,
    Modified,
}

/// Detalle de un cambio con el SQL que lo aplica y su reverso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeDetail {
    description: String,
    up_sql: Option<String>,
    down_sql: Option<String>,
    risk: RiskLevel,
    impact: Vec<String>,
}

impl ChangeDetail {
    pub fn new(
        description: impl Into<String>,
        up_sql: Option<String>,
        down_sql: Option<String>,
        risk: RiskLevel,
        impact: Vec<String>,
    ) -> Self {
        Self {
            description: description.into(),
            up_sql,
            down_sql,
            risk,
            impact,
        }
    }

    pub fn description(&self) -> &str {
        &self.description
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

    /// El motor no permite automatizar el cambio; el SQL visible está vacío.
    pub fn is_manual(&self) -> bool {
        self.up_sql.is_none()
    }
}

/// Cambio de un objeto del esquema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectChange {
    object: String,
    kind: ChangeKind,
    details: Vec<ChangeDetail>,
}

impl ObjectChange {
    pub fn new(object: impl Into<String>, kind: ChangeKind, details: Vec<ChangeDetail>) -> Self {
        Self {
            object: object.into(),
            kind,
            details,
        }
    }

    pub fn object(&self) -> &str {
        &self.object
    }

    pub fn kind(&self) -> ChangeKind {
        self.kind
    }

    pub fn details(&self) -> &[ChangeDetail] {
        &self.details
    }
}

/// Diff calculado entre dos esquemas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaDiff {
    changes: Vec<ObjectChange>,
    risk: RiskLevel,
}

impl SchemaDiff {
    /// Construye el diff y calcula el riesgo global. La UI no puede rebajarlo.
    pub fn new(changes: Vec<ObjectChange>) -> Self {
        let risk = changes
            .iter()
            .flat_map(ObjectChange::details)
            .map(ChangeDetail::risk)
            .max()
            .unwrap_or(RiskLevel::Safe);

        Self { changes, risk }
    }

    /// Compara dos esquemas usando el dialecto del destino.
    ///
    /// `target_database` se usa para resolver el impacto de claves foráneas entrantes; solo se
    /// consultan objetos presentes en el catálogo.
    pub fn between(
        reference: &Schema,
        target: &Schema,
        target_database: &Database,
        dialect: SqlDialect,
    ) -> AppResult<Self> {
        let reference_tables = table_map(reference);
        let target_tables = table_map(target);
        let mut changes = Vec::new();

        let added: Vec<&Table> = reference_tables
            .values()
            .filter(|table| !target_tables.contains_key(table.name()))
            .copied()
            .collect();
        for table in order_added_tables(&added) {
            changes.push(added_table_change(target.name(), dialect, table)?);
        }

        for (name, reference_table) in &reference_tables {
            let Some(target_table) = target_tables.get(name) else {
                continue;
            };
            let details = compare_tables(
                target.name(),
                dialect,
                reference_table,
                target_table,
                target_database,
            )?;
            if !details.is_empty() {
                changes.push(ObjectChange::new(
                    display_name(target.name(), reference_table.name()),
                    ChangeKind::Modified,
                    details,
                ));
            }
        }

        let removed: Vec<&Table> = target_tables
            .values()
            .filter(|table| !reference_tables.contains_key(table.name()))
            .copied()
            .collect();
        for table in order_removed_tables(&removed) {
            changes.push(removed_table_change(
                target.name(),
                dialect,
                table,
                target_database,
            )?);
        }

        Ok(Self::new(changes))
    }

    pub fn changes(&self) -> &[ObjectChange] {
        &self.changes
    }

    pub fn risk(&self) -> RiskLevel {
        self.risk
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}

fn added_table_change(schema: &str, dialect: SqlDialect, table: &Table) -> AppResult<ObjectChange> {
    let ddl = DdlGenerator::new(dialect);
    let detail = if table.kind() == TableKind::View {
        ChangeDetail::new(
            format!(
                "Crear la vista {}; el catálogo no guarda su definición",
                display_name(schema, table.name())
            ),
            None,
            None,
            RiskLevel::Warning,
            Vec::new(),
        )
    } else {
        ChangeDetail::new(
            format!("Crear la tabla {}", display_name(schema, table.name())),
            Some(ddl.create_table(schema, table)?),
            Some(ddl.drop_table(schema, table)?),
            RiskLevel::Safe,
            Vec::new(),
        )
    };

    Ok(ObjectChange::new(
        display_name(schema, table.name()),
        ChangeKind::Added,
        vec![detail],
    ))
}

fn removed_table_change(
    schema: &str,
    dialect: SqlDialect,
    table: &Table,
    target_database: &Database,
) -> AppResult<ObjectChange> {
    let ddl = DdlGenerator::new(dialect);
    let impact = referencing_objects(target_database, table, None, table);
    let detail = if table.kind() == TableKind::View {
        ChangeDetail::new(
            format!(
                "Eliminar la vista {}; las consultas que la usan dejan de funcionar",
                display_name(schema, table.name())
            ),
            Some(ddl.drop_view(schema, table)?),
            None,
            RiskLevel::Breaking,
            impact,
        )
    } else {
        ChangeDetail::new(
            format!(
                "Eliminar la tabla {}; los datos se pierden",
                display_name(schema, table.name())
            ),
            Some(ddl.drop_table(schema, table)?),
            Some(ddl.create_table(schema, table)?),
            RiskLevel::Breaking,
            impact,
        )
    };

    Ok(ObjectChange::new(
        display_name(schema, table.name()),
        ChangeKind::Removed,
        vec![detail],
    ))
}

fn compare_tables(
    schema: &str,
    dialect: SqlDialect,
    reference: &Table,
    target: &Table,
    target_database: &Database,
) -> AppResult<Vec<ChangeDetail>> {
    let ddl = DdlGenerator::new(dialect);
    let mut details = Vec::new();

    if reference.kind() != target.kind() {
        details.push(ChangeDetail::new(
            format!(
                "El objeto cambia de tipo ({} → {}); requiere intervención manual",
                kind_label(target.kind()),
                kind_label(reference.kind())
            ),
            None,
            None,
            RiskLevel::Breaking,
            referencing_objects(target_database, target, None, target),
        ));
    }

    // El catálogo no guarda el SQL de una vista: cualquier diferencia se resuelve a mano.
    if reference.kind() == TableKind::View || target.kind() == TableKind::View {
        if view_changed(reference, target) {
            details.push(ChangeDetail::new(
                format!(
                    "La vista {} cambió; el catálogo no guarda su definición",
                    target.name()
                ),
                None,
                None,
                RiskLevel::Warning,
                Vec::new(),
            ));
        }
        return Ok(details);
    }

    let reference_keys = foreign_key_map(reference);
    let target_keys = foreign_key_map(target);

    // Primero se quitan las FK que estorban; al final se añaden las nuevas.
    for (key, foreign_key) in &target_keys {
        match reference_keys.get(key) {
            None => details.push(foreign_key_change(
                &ddl,
                schema,
                reference,
                target,
                foreign_key,
                ChangeKind::Removed,
            )?),
            Some(reference_key) if foreign_key_differs(foreign_key, reference_key) => {
                details.push(foreign_key_change(
                    &ddl,
                    schema,
                    reference,
                    target,
                    foreign_key,
                    ChangeKind::Removed,
                )?);
            }
            Some(_) => {}
        }
    }

    let reference_columns = column_map(reference);
    let target_columns = column_map(target);

    let mut ordered_reference: Vec<&Column> = reference.columns().iter().collect();
    ordered_reference.sort_by_key(|column| column.ordinal());
    for column in &ordered_reference {
        if !target_columns.contains_key(column.name()) {
            details.push(added_column_change(&ddl, schema, target, column)?);
        }
    }

    for column in &ordered_reference {
        let Some(target_column) = target_columns.get(column.name()) else {
            continue;
        };
        if let Some(detail) =
            modified_column_change(&ddl, schema, target, target_column, column, target_database)?
        {
            details.push(detail);
        }
    }

    if reference.primary_key() != target.primary_key() {
        details.push(primary_key_change(
            &ddl,
            schema,
            target.name(),
            reference.primary_key(),
            target.primary_key(),
            target,
            target_database,
        )?);
    }

    for (key, foreign_key) in &reference_keys {
        match target_keys.get(key) {
            None => details.push(foreign_key_change(
                &ddl,
                schema,
                reference,
                target,
                foreign_key,
                ChangeKind::Added,
            )?),
            Some(target_key) if foreign_key_differs(foreign_key, target_key) => {
                details.push(foreign_key_change(
                    &ddl,
                    schema,
                    reference,
                    target,
                    foreign_key,
                    ChangeKind::Added,
                )?);
            }
            Some(_) => {}
        }
    }

    // Las columnas se eliminan al final, después de soltar las FK que pudieran depender de ellas.
    let mut ordered_target: Vec<&Column> = target.columns().iter().collect();
    ordered_target.sort_by_key(|column| column.ordinal());
    for column in &ordered_target {
        if !reference_columns.contains_key(column.name()) {
            details.push(removed_column_change(
                &ddl,
                schema,
                target,
                column,
                target_database,
            )?);
        }
    }

    Ok(details)
}

fn added_column_change(
    ddl: &DdlGenerator,
    schema: &str,
    table: &Table,
    column: &Column,
) -> AppResult<ChangeDetail> {
    let risk = if !column.nullable() && column.default_value().is_none() {
        RiskLevel::Breaking
    } else {
        RiskLevel::Safe
    };
    let description = if risk.is_breaking() {
        format!(
            "Añadir la columna {} NOT NULL sin valor por defecto; falla si la tabla tiene filas",
            column.name()
        )
    } else {
        format!(
            "Añadir la columna {} ({})",
            column.name(),
            column.data_type()
        )
    };

    Ok(ChangeDetail::new(
        description,
        Some(ddl.add_column(schema, table.name(), column)?),
        Some(ddl.drop_column(schema, table.name(), column.name())?),
        risk,
        Vec::new(),
    ))
}

fn removed_column_change(
    ddl: &DdlGenerator,
    schema: &str,
    table: &Table,
    column: &Column,
    target_database: &Database,
) -> AppResult<ChangeDetail> {
    let impact = referencing_objects(target_database, table, Some(column.name()), table);
    Ok(ChangeDetail::new(
        format!(
            "Eliminar la columna {} ({}); los datos se pierden",
            column.name(),
            column.data_type()
        ),
        Some(ddl.drop_column(schema, table.name(), column.name())?),
        Some(ddl.add_column(schema, table.name(), column)?),
        RiskLevel::Breaking,
        impact,
    ))
}

fn modified_column_change(
    ddl: &DdlGenerator,
    schema: &str,
    table: &Table,
    target_column: &Column,
    reference_column: &Column,
    target_database: &Database,
) -> AppResult<Option<ChangeDetail>> {
    let type_changed =
        normalized_type(target_column.data_type()) != normalized_type(reference_column.data_type());
    let target_not_null = !target_column.nullable() || target_column.is_primary_key();
    let reference_not_null = !reference_column.nullable() || reference_column.is_primary_key();
    let null_changed = target_not_null != reference_not_null;
    let target_default = normalized_default(target_column.default_value());
    let reference_default = normalized_default(reference_column.default_value());
    let default_changed = target_default != reference_default;

    if !type_changed && !null_changed && !default_changed {
        return Ok(None);
    }

    let mut risk = RiskLevel::Safe;
    let mut changes = Vec::new();
    if type_changed {
        risk = RiskLevel::Breaking;
        changes.push(format!(
            "tipo {} → {}",
            target_column.data_type(),
            reference_column.data_type()
        ));
    }
    if null_changed {
        if reference_not_null {
            risk = risk.max(RiskLevel::Warning);
            changes.push("pasa a NOT NULL".to_owned());
        } else {
            changes.push("pasa a NULL".to_owned());
        }
    }
    if default_changed {
        risk = risk.max(RiskLevel::Warning);
        changes.push("cambia el valor por defecto".to_owned());
    }

    let impact = if type_changed || null_changed {
        referencing_objects(target_database, table, Some(target_column.name()), table)
    } else {
        Vec::new()
    };

    Ok(Some(ChangeDetail::new(
        format!(
            "Modificar la columna {}: {}",
            target_column.name(),
            changes.join("; ")
        ),
        ddl.modify_column(schema, table.name(), target_column, reference_column)?,
        ddl.modify_column(schema, table.name(), reference_column, target_column)?,
        risk,
        impact,
    )))
}

fn primary_key_change(
    ddl: &DdlGenerator,
    schema: &str,
    table: &str,
    reference_primary: &[String],
    target_primary: &[String],
    target: &Table,
    target_database: &Database,
) -> AppResult<ChangeDetail> {
    Ok(ChangeDetail::new(
        format!(
            "Cambiar la clave primaria de {} ({} → {})",
            table,
            join_names(target_primary),
            join_names(reference_primary)
        ),
        ddl.set_primary_key(schema, table, target_primary, reference_primary)?,
        ddl.set_primary_key(schema, table, reference_primary, target_primary)?,
        RiskLevel::Breaking,
        referencing_objects(target_database, target, None, target),
    ))
}

fn foreign_key_change(
    ddl: &DdlGenerator,
    schema: &str,
    reference: &Table,
    target: &Table,
    foreign_key: &ForeignKey,
    kind: ChangeKind,
) -> AppResult<ChangeDetail> {
    let (up_sql, down_sql, description) = match kind {
        ChangeKind::Added => (
            ddl.add_foreign_key(schema, reference.name(), foreign_key)?,
            ddl.drop_foreign_key(schema, reference.name(), foreign_key)?,
            format!("Añadir la clave foránea {}", foreign_key_label(foreign_key)),
        ),
        ChangeKind::Removed => (
            ddl.drop_foreign_key(schema, target.name(), foreign_key)?,
            ddl.add_foreign_key(schema, target.name(), foreign_key)?,
            format!(
                "Eliminar la clave foránea {}",
                foreign_key_label(foreign_key)
            ),
        ),
        ChangeKind::Modified => (
            ddl.drop_foreign_key(schema, target.name(), foreign_key)?,
            None,
            format!(
                "Modificar la clave foránea {}",
                foreign_key_label(foreign_key)
            ),
        ),
    };

    Ok(ChangeDetail::new(
        description,
        up_sql,
        down_sql,
        RiskLevel::Warning,
        Vec::new(),
    ))
}

fn table_map(schema: &Schema) -> BTreeMap<&str, &Table> {
    schema
        .tables()
        .iter()
        .map(|table| (table.name(), table))
        .collect()
}

fn column_map(table: &Table) -> BTreeMap<&str, &Column> {
    table
        .columns()
        .iter()
        .map(|column| (column.name(), column))
        .collect()
}

fn foreign_key_map(table: &Table) -> BTreeMap<(Vec<String>, String), &ForeignKey> {
    table
        .foreign_keys()
        .iter()
        .map(|foreign_key| {
            (
                (
                    foreign_key.columns().to_vec(),
                    foreign_key.referenced_table().to_owned(),
                ),
                foreign_key,
            )
        })
        .collect()
}

fn foreign_key_differs(left: &ForeignKey, right: &ForeignKey) -> bool {
    left.referenced_columns() != right.referenced_columns()
        || normalized_action(left.on_delete()) != normalized_action(right.on_delete())
        || normalized_action(left.on_update()) != normalized_action(right.on_update())
}

fn view_changed(reference: &Table, target: &Table) -> bool {
    if reference.primary_key() != target.primary_key() {
        return true;
    }

    let reference_columns = column_map(reference);
    let target_columns = column_map(target);
    if reference_columns.len() != target_columns.len() {
        return true;
    }
    for (name, reference_column) in &reference_columns {
        let Some(target_column) = target_columns.get(name) else {
            return true;
        };
        if normalized_type(reference_column.data_type())
            != normalized_type(target_column.data_type())
            || reference_column.nullable() != target_column.nullable()
            || reference_column.is_primary_key() != target_column.is_primary_key()
            || normalized_default(reference_column.default_value())
                != normalized_default(target_column.default_value())
        {
            return true;
        }
    }

    let reference_keys = foreign_key_map(reference);
    let target_keys = foreign_key_map(target);
    if reference_keys.len() != target_keys.len() {
        return true;
    }
    reference_keys.iter().any(|(key, foreign_key)| {
        target_keys
            .get(key)
            .is_none_or(|target_key| foreign_key_differs(foreign_key, target_key))
    })
}

fn normalized_default(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

fn normalized_action(action: Option<&str>) -> Option<String> {
    action
        .map(|action| action.trim().to_ascii_uppercase())
        .filter(|action| !action.is_empty())
}

fn foreign_key_label(foreign_key: &ForeignKey) -> String {
    format!(
        "({}) → {}({})",
        join_names(foreign_key.columns()),
        foreign_key.referenced_table(),
        join_names(foreign_key.referenced_columns())
    )
}

fn join_names(names: &[String]) -> String {
    if names.is_empty() {
        "sin columnas".to_owned()
    } else {
        names.join(", ")
    }
}

fn display_name(schema: &str, object: &str) -> String {
    if schema.trim().is_empty() {
        object.to_owned()
    } else {
        format!("{schema}.{object}")
    }
}

fn kind_label(kind: TableKind) -> &'static str {
    match kind {
        TableKind::Table => "tabla",
        TableKind::View => "vista",
    }
}

/// Objetos del catálogo que referencian a `table` (y opcionalmente a `column`).
fn referencing_objects(
    database: &Database,
    table: &Table,
    column: Option<&str>,
    referenced_table: &Table,
) -> Vec<String> {
    let mut impact = BTreeSet::new();

    for child_schema in database.schemas() {
        for child in child_schema.tables() {
            for foreign_key in child.foreign_keys() {
                if foreign_key.referenced_table() != table.name() {
                    continue;
                }
                if let Some(column) = column {
                    let implicit = foreign_key.referenced_columns().is_empty();
                    let matches_implicit = implicit
                        && referenced_table
                            .primary_key()
                            .iter()
                            .any(|primary| primary == column);
                    let matches_explicit = foreign_key
                        .referenced_columns()
                        .iter()
                        .any(|referenced| referenced == column);
                    if !matches_implicit && !matches_explicit {
                        continue;
                    }
                }
                impact.insert(format!(
                    "{}.{} ({})",
                    child_schema.name(),
                    child.name(),
                    join_names(foreign_key.columns())
                ));
            }
        }
    }

    impact.into_iter().collect()
}

/// Ordena las tablas para crearlas después de sus padres.
fn order_added_tables<'a>(tables: &[&'a Table]) -> Vec<&'a Table> {
    let names: BTreeSet<&str> = tables.iter().map(|table| table.name()).collect();
    let mut dependencies: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();

    for table in tables {
        let mut parents = BTreeSet::new();
        for foreign_key in table.foreign_keys() {
            if foreign_key.referenced_table() != table.name()
                && names.contains(foreign_key.referenced_table())
            {
                parents.insert(foreign_key.referenced_table());
            }
        }
        dependencies.insert(table.name(), parents);
    }

    let mut ready: BTreeSet<&str> = dependencies
        .iter()
        .filter(|(_, parents)| parents.is_empty())
        .map(|(name, _)| *name)
        .collect();
    let mut remaining = dependencies;
    let mut ordered = Vec::with_capacity(tables.len());

    while let Some(name) = ready.pop_first() {
        ordered.push(name);
        remaining.remove(name);
        let mut newly_ready = Vec::new();
        for (candidate, parents) in remaining.iter_mut() {
            parents.remove(name);
            if parents.is_empty() {
                newly_ready.push(*candidate);
            }
        }
        for candidate in newly_ready {
            ready.insert(candidate);
        }
    }

    // Un ciclo de FK no puede ordenarse: se conserva el orden determinista de los nombres.
    for name in remaining.keys() {
        ordered.push(*name);
    }

    let by_name: BTreeMap<&str, &Table> =
        tables.iter().map(|table| (table.name(), *table)).collect();
    ordered
        .into_iter()
        .filter_map(|name| by_name.get(name).copied())
        .collect()
}

/// Para eliminar, los hijos van antes que sus padres.
fn order_removed_tables<'a>(tables: &[&'a Table]) -> Vec<&'a Table> {
    let mut ordered = order_added_tables(tables);
    ordered.reverse();
    ordered
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::domain::{Column, ForeignKey, Schema};

    fn column(name: &str, ordinal: u32, data_type: &str, nullable: bool) -> Column {
        Column::new(name, ordinal, data_type, nullable, ordinal == 1, None).expect("columna")
    }

    fn table(name: &str, columns: Vec<Column>, primary: &[&str], fks: Vec<ForeignKey>) -> Table {
        Table::new(
            name,
            TableKind::Table,
            columns,
            primary.iter().map(|name| (*name).to_owned()).collect(),
            fks,
        )
        .expect("tabla")
    }

    fn fk(
        name: Option<&str>,
        columns: &[&str],
        referenced: &str,
        ref_columns: &[&str],
    ) -> ForeignKey {
        ForeignKey::new(
            name.map(str::to_owned),
            columns.iter().map(|column| (*column).to_owned()).collect(),
            referenced,
            ref_columns
                .iter()
                .map(|column| (*column).to_owned())
                .collect(),
            Some("CASCADE".to_owned()),
            None,
        )
        .expect("fk")
    }

    fn customers() -> Table {
        table(
            "customers",
            vec![
                column("id", 1, "integer", false),
                column("email", 2, "character varying(100)", true),
            ],
            &["id"],
            Vec::new(),
        )
    }

    fn orders() -> Table {
        table(
            "orders",
            vec![
                column("id", 1, "integer", false),
                column("customer_id", 2, "integer", false),
                column("total", 3, "numeric(12,2)", false),
            ],
            &["id"],
            vec![fk(
                Some("orders_customer_fk"),
                &["customer_id"],
                "customers",
                &["id"],
            )],
        )
    }

    fn database(name: &str, schema: Schema) -> Database {
        Database::new(name, vec![schema]).expect("base")
    }

    fn schema(tables: Vec<Table>) -> Schema {
        Schema::new("public", tables).expect("esquema")
    }

    #[test]
    fn f_09_2_added_and_removed_tables_are_classified() {
        let reference = schema(vec![customers(), orders()]);
        let target = schema(vec![customers()]);
        let database = database("shop", target.clone());

        let diff = SchemaDiff::between(&reference, &target, &database, SqlDialect::Postgres)
            .expect("diff");

        assert_eq!(diff.changes().len(), 1);
        let change = &diff.changes()[0];
        assert_eq!(change.object(), "public.orders");
        assert_eq!(change.kind(), ChangeKind::Added);
        assert_eq!(change.details()[0].risk(), RiskLevel::Safe);
        assert!(change.details()[0]
            .up_sql()
            .expect("up")
            .starts_with("CREATE TABLE \"public\".\"orders\""));
        assert!(change.details()[0]
            .down_sql()
            .expect("down")
            .starts_with("DROP TABLE \"public\".\"orders\""));

        let removed = SchemaDiff::between(&target, &reference, &database, SqlDialect::Postgres)
            .expect("diff inverso");
        assert_eq!(removed.changes()[0].kind(), ChangeKind::Removed);
        assert_eq!(
            removed.changes()[0].details()[0].risk(),
            RiskLevel::Breaking
        );
        assert!(removed.changes()[0].details()[0]
            .down_sql()
            .expect("down")
            .starts_with("CREATE TABLE"));
    }

    #[test]
    fn f_09_2_columns_are_compared_by_name_and_type() {
        let reference = schema(vec![table(
            "customers",
            vec![
                column("id", 1, "integer", false),
                column("email", 2, "character varying(255)", false),
                column("phone", 3, "character varying(20)", true),
            ],
            &["id"],
            Vec::new(),
        )]);
        let target = schema(vec![table(
            "customers",
            vec![
                column("id", 1, "integer", false),
                column("email", 2, "character varying(100)", true),
                column("legacy", 3, "text", true),
            ],
            &["id"],
            Vec::new(),
        )]);
        let database = database("shop", target.clone());

        let diff = SchemaDiff::between(&reference, &target, &database, SqlDialect::Postgres)
            .expect("diff");
        let details = diff.changes()[0].details();

        assert!(details
            .iter()
            .any(|detail| detail.description().contains("Añadir la columna phone")));
        assert!(details.iter().any(|detail| detail
            .description()
            .contains("Modificar la columna email: tipo")));
        assert!(details
            .iter()
            .any(|detail| detail.description().contains("Eliminar la columna legacy")));
    }

    #[test]
    fn f_09_2_destructive_changes_get_breaking_risk() {
        let reference = schema(vec![table(
            "customers",
            vec![
                column("id", 1, "integer", false),
                column("email", 2, "character varying(255)", false),
                column("phone", 3, "character varying(20)", true),
            ],
            &["id"],
            Vec::new(),
        )]);
        let target = schema(vec![table(
            "customers",
            vec![
                column("id", 1, "integer", false),
                column("email", 2, "character varying(100)", true),
                column("legacy", 3, "text", true),
            ],
            &["id"],
            Vec::new(),
        )]);
        let database = database("shop", target.clone());

        let diff = SchemaDiff::between(&reference, &target, &database, SqlDialect::Postgres)
            .expect("diff");

        assert_eq!(diff.risk(), RiskLevel::Breaking);
        assert!(diff
            .changes()
            .iter()
            .flat_map(ObjectChange::details)
            .any(|detail| detail.risk().is_breaking()));
    }

    #[test]
    fn f_09_2_add_not_null_without_default_is_breaking_and_without_default_is_safe() {
        let reference = schema(vec![table(
            "customers",
            vec![
                column("id", 1, "integer", false),
                Column::new(
                    "tenant_id",
                    2,
                    "integer",
                    false,
                    false,
                    Some("1".to_owned()),
                )
                .expect("con default"),
            ],
            &["id"],
            Vec::new(),
        )]);
        let target = schema(vec![table(
            "customers",
            vec![column("id", 1, "integer", false)],
            &["id"],
            Vec::new(),
        )]);
        let target_database = database("shop", target.clone());

        let diff = SchemaDiff::between(&reference, &target, &target_database, SqlDialect::Postgres)
            .expect("diff");
        let details = diff.changes()[0].details();

        assert_eq!(details.len(), 1);
        assert_eq!(details[0].risk(), RiskLevel::Safe);
        assert!(details[0].description().contains("tenant_id"));

        let breaking_reference = schema(vec![table(
            "customers",
            vec![
                column("id", 1, "integer", false),
                column("name", 2, "text", false),
            ],
            &["id"],
            Vec::new(),
        )]);
        let breaking_target = schema(vec![table(
            "customers",
            vec![column("id", 1, "integer", false)],
            &["id"],
            Vec::new(),
        )]);
        let breaking_database = database("shop", breaking_target.clone());
        let diff = SchemaDiff::between(
            &breaking_reference,
            &breaking_target,
            &breaking_database,
            SqlDialect::Postgres,
        )
        .expect("diff");
        assert_eq!(diff.changes()[0].details()[0].risk(), RiskLevel::Breaking);
    }

    #[test]
    fn f_09_2_primary_key_and_foreign_key_changes_are_detected() {
        let reference = schema(vec![
            customers(),
            table(
                "orders",
                vec![
                    column("id", 1, "integer", false),
                    column("customer_id", 2, "integer", false),
                ],
                &["id", "customer_id"],
                vec![fk(
                    Some("orders_customer_fk"),
                    &["customer_id"],
                    "customers",
                    &["id"],
                )],
            ),
        ]);
        let target = schema(vec![
            customers(),
            table(
                "orders",
                vec![
                    column("id", 1, "integer", false),
                    column("customer_id", 2, "integer", false),
                ],
                &["id"],
                Vec::new(),
            ),
        ]);
        let database = database("shop", target.clone());

        let diff = SchemaDiff::between(&reference, &target, &database, SqlDialect::Postgres)
            .expect("diff");
        let details = diff
            .changes()
            .iter()
            .find(|change| change.object() == "public.orders")
            .expect("cambio de orders")
            .details();

        assert!(details
            .iter()
            .any(|detail| detail.description().contains("Añadir la clave foránea")));
        assert!(details
            .iter()
            .any(|detail| detail.description().contains("Cambiar la clave primaria")));
    }

    #[test]
    fn f_09_2_impact_lists_incoming_foreign_keys() {
        let reference = schema(vec![]);
        let target = schema(vec![customers(), orders()]);
        let database = database("shop", target.clone());

        let diff = SchemaDiff::between(&reference, &target, &database, SqlDialect::Postgres)
            .expect("diff");
        let customers = diff
            .changes()
            .iter()
            .find(|change| change.object() == "public.customers")
            .expect("customers");
        let impact = customers.details()[0].impact();

        assert!(
            impact
                .iter()
                .any(|object| object.contains("orders (customer_id)")),
            "impacto inesperado: {impact:?}"
        );
    }

    #[test]
    fn f_09_2_sqlite_marks_unsupported_alter_as_manual() {
        let reference = schema(vec![table(
            "customers",
            vec![
                column("id", 1, "integer", false),
                column("email", 2, "text", false),
            ],
            &["id"],
            Vec::new(),
        )]);
        let target = schema(vec![table(
            "customers",
            vec![
                column("id", 1, "integer", false),
                column("email", 2, "character varying(100)", true),
            ],
            &["id"],
            Vec::new(),
        )]);
        let database = database("shop", target.clone());

        let diff =
            SchemaDiff::between(&reference, &target, &database, SqlDialect::Sqlite).expect("diff");
        let detail = &diff.changes()[0].details()[0];

        assert!(detail.is_manual());
        assert!(detail.up_sql().is_none());
        assert_eq!(detail.risk(), RiskLevel::Breaking);
    }

    #[test]
    fn f_09_2_added_tables_are_ordered_before_their_children() {
        let reference = schema(vec![orders(), customers()]);
        let target = schema(vec![]);
        let database = database("shop", target.clone());

        let diff = SchemaDiff::between(&reference, &target, &database, SqlDialect::Postgres)
            .expect("diff");
        let order: Vec<&str> = diff.changes().iter().map(ObjectChange::object).collect();

        assert_eq!(order, vec!["public.customers", "public.orders"]);
    }

    #[test]
    fn f_09_2_removed_tables_are_ordered_children_first() {
        let reference = schema(vec![]);
        let target = schema(vec![customers(), orders()]);
        let database = database("shop", target.clone());

        let diff = SchemaDiff::between(&reference, &target, &database, SqlDialect::Postgres)
            .expect("diff");
        let order: Vec<&str> = diff.changes().iter().map(ObjectChange::object).collect();

        assert_eq!(order, vec!["public.orders", "public.customers"]);
    }
}
