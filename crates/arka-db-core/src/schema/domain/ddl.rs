// SPDX-License-Identifier: GPL-3.0-or-later

//! Generación de DDL por dialecto (F-09.1).
//!
//! El DDL se deriva del catálogo normalizado: no abre conexiones ni ejecuta nada. Los
//! identificadores se citan siempre con el dialecto del motor y los nombres de tipos y valores
//! por defecto se copian del catálogo tal cual, porque no son parametrizables en DDL.
//!
//! Limitaciones conocidas: el catálogo no guarda la definición de vistas, los índices, los
//! triggers ni las opciones de tabla; cuando un cambio no se puede automatizar, el generador
//! lo marca como manual en lugar de inventar SQL.

use crate::catalog::domain::{Column, ForeignKey, Table, TableKind};
use crate::connections::domain::EngineKind;
use crate::shared::{AppResult, DomainError};

/// Dialecto SQL con el que se genera el DDL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SqlDialect {
    Postgres,
    MySql,
    MariaDb,
    Sqlite,
}

impl SqlDialect {
    pub fn from_engine(engine: EngineKind) -> AppResult<Self> {
        match engine {
            EngineKind::Postgres => Ok(Self::Postgres),
            EngineKind::MySql => Ok(Self::MySql),
            EngineKind::MariaDb => Ok(Self::MariaDb),
            EngineKind::Sqlite => Ok(Self::Sqlite),
            other => Err(DomainError::new(
                "schema.dialect-unsupported",
                "Este motor todavía no tiene generador de DDL",
            )
            .with_detail("engine", other.display_name())),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Postgres => "postgres",
            Self::MySql => "mysql",
            Self::MariaDb => "mariadb",
            Self::Sqlite => "sqlite",
        }
    }

    /// MySQL/MariaDB hacen commit implícito en DDL: no se puede fingir una transacción.
    pub fn supports_transactional_ddl(self) -> bool {
        matches!(self, Self::Postgres | Self::Sqlite)
    }

    pub fn supports_alter_column(self) -> bool {
        matches!(self, Self::Postgres | Self::MySql | Self::MariaDb)
    }

    /// Cita un identificador. Falla con un código estable si está vacío o contiene NUL.
    pub fn quote(self, identifier: &str) -> AppResult<String> {
        if identifier.trim().is_empty() {
            return Err(DomainError::new(
                "schema.invalid-identifier",
                "El identificador no puede estar vacío",
            ));
        }
        if identifier.contains('\0') {
            return Err(DomainError::new(
                "schema.invalid-identifier",
                "El identificador contiene un carácter no válido",
            )
            .with_detail("identifier", identifier));
        }

        Ok(match self {
            Self::Postgres | Self::Sqlite => {
                format!("\"{}\"", identifier.replace('"', "\"\""))
            }
            Self::MySql | Self::MariaDb => {
                format!("`{}`", identifier.replace('`', "``"))
            }
        })
    }

    /// Nombre cualificado. SQLite no cualifica `main`; el resto de esquemas sí se cualifica.
    pub fn qualify(self, schema: &str, object: &str) -> AppResult<String> {
        let object = self.quote(object)?;
        let schema = schema.trim();
        if schema.is_empty() || (self == Self::Sqlite && schema.eq_ignore_ascii_case("main")) {
            return Ok(object);
        }
        Ok(format!("{}.{}", self.quote(schema)?, object))
    }
}

/// Genera sentencias DDL para un dialecto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DdlGenerator {
    dialect: SqlDialect,
}

impl DdlGenerator {
    pub fn new(dialect: SqlDialect) -> Self {
        Self { dialect }
    }

    pub fn dialect(&self) -> SqlDialect {
        self.dialect
    }

    /// `CREATE TABLE` completo con columnas, PK y claves foráneas. No incluye datos.
    pub fn create_table(&self, schema: &str, table: &Table) -> AppResult<String> {
        if table.kind() != TableKind::Table {
            return Err(DomainError::new(
                "schema.ddl-unsupported",
                "El catálogo no guarda la definición de la vista; no se puede generar su DDL",
            )
            .with_detail("object", table.name()));
        }

        let qualified = self.dialect.qualify(schema, table.name())?;
        let mut columns: Vec<&Column> = table.columns().iter().collect();
        columns.sort_by_key(|column| column.ordinal());

        let mut definitions: Vec<String> = Vec::with_capacity(columns.len() + 1);
        for column in columns {
            definitions.push(self.column_definition(column)?);
        }

        if !table.primary_key().is_empty() {
            let columns = quoted_list(self.dialect, table.primary_key())?;
            definitions.push(format!("PRIMARY KEY ({columns})"));
        }

        for foreign_key in table.foreign_keys() {
            definitions.push(self.foreign_key_clause(schema, foreign_key)?);
        }

        Ok(format!(
            "CREATE TABLE {qualified} (\n  {}\n);",
            definitions.join(",\n  ")
        ))
    }

    /// `DROP TABLE` exacto, sin `IF EXISTS`: el plan no oculta un objeto que ya no existe.
    pub fn drop_table(&self, schema: &str, table: &Table) -> AppResult<String> {
        Ok(format!(
            "DROP TABLE {};",
            self.dialect.qualify(schema, table.name())?
        ))
    }

    /// `DROP VIEW` para un objeto de tipo vista.
    pub fn drop_view(&self, schema: &str, view: &Table) -> AppResult<String> {
        Ok(format!(
            "DROP VIEW {};",
            self.dialect.qualify(schema, view.name())?
        ))
    }

    /// Definición de columna para `CREATE TABLE`/`ADD COLUMN`/`MODIFY COLUMN`.
    pub fn column_definition(&self, column: &Column) -> AppResult<String> {
        let name = self.dialect.quote(column.name())?;
        let data_type = validate_type(column.data_type())?;
        let not_null = !column.nullable() || column.is_primary_key();
        let attributes = column.attributes().map(validate_default).transpose()?;

        let mut definition = format!("{name} {data_type}");
        if let Some(generated) = attributes.filter(|value| value.starts_with("GENERATED ")) {
            // Una columna generada no admite DEFAULT; MariaDB tampoco admite la nulabilidad.
            definition.push(' ');
            definition.push_str(generated);
            if not_null && self.dialect == SqlDialect::MySql {
                definition.push_str(" NOT NULL");
            }
            return Ok(definition);
        }
        match self.dialect {
            SqlDialect::Postgres | SqlDialect::Sqlite => {
                if not_null {
                    definition.push_str(" NOT NULL");
                }
            }
            SqlDialect::MySql | SqlDialect::MariaDb => {
                definition.push_str(if not_null { " NOT NULL" } else { " NULL" });
            }
        }

        if let Some(default) = column.default_value() {
            let default = validate_default(default)?;
            if !default.is_empty() {
                definition.push_str(" DEFAULT ");
                definition.push_str(default);
            }
        }
        if let Some(attributes) = attributes {
            definition.push(' ');
            definition.push_str(attributes);
        }

        Ok(definition)
    }

    pub fn add_column(&self, schema: &str, table: &str, column: &Column) -> AppResult<String> {
        Ok(format!(
            "ALTER TABLE {} ADD COLUMN {};",
            self.dialect.qualify(schema, table)?,
            self.column_definition(column)?
        ))
    }

    pub fn drop_column(&self, schema: &str, table: &str, column: &str) -> AppResult<String> {
        Ok(format!(
            "ALTER TABLE {} DROP COLUMN {};",
            self.dialect.qualify(schema, table)?,
            self.dialect.quote(column)?
        ))
    }

    /// Cambia tipo, nulabilidad y/o valor por defecto de una columna.
    ///
    /// Devuelve `None` cuando el dialecto no permite el cambio sin recrear la tabla.
    pub fn modify_column(
        &self,
        schema: &str,
        table: &str,
        from: &Column,
        to: &Column,
    ) -> AppResult<Option<String>> {
        let qualified = self.dialect.qualify(schema, table)?;

        match self.dialect {
            SqlDialect::MySql | SqlDialect::MariaDb => Ok(Some(format!(
                "ALTER TABLE {qualified} MODIFY COLUMN {};",
                self.column_definition(to)?
            ))),
            SqlDialect::Postgres => {
                let name = self.dialect.quote(to.name())?;
                let mut actions = Vec::new();

                if normalized_type(from.data_type()) != normalized_type(to.data_type()) {
                    let data_type = validate_type(to.data_type())?;
                    actions.push(format!(
                        "ALTER COLUMN {name} TYPE {data_type} USING {name}::{data_type}"
                    ));
                }

                let from_not_null = !from.nullable() || from.is_primary_key();
                let to_not_null = !to.nullable() || to.is_primary_key();
                if from_not_null != to_not_null {
                    actions.push(format!(
                        "ALTER COLUMN {name} {}",
                        if to_not_null {
                            "SET NOT NULL"
                        } else {
                            "DROP NOT NULL"
                        }
                    ));
                }

                let from_default = normalized_default(from.default_value());
                let to_default = normalized_default(to.default_value());
                if from_default != to_default {
                    match to_default {
                        Some(value) => {
                            actions.push(format!("ALTER COLUMN {name} SET DEFAULT {value}"))
                        }
                        None => actions.push(format!("ALTER COLUMN {name} DROP DEFAULT")),
                    }
                }

                if actions.is_empty() {
                    return Ok(None);
                }

                Ok(Some(format!(
                    "ALTER TABLE {qualified} {};",
                    actions.join(", ")
                )))
            }
            SqlDialect::Sqlite => Ok(None),
        }
    }

    /// Cambia la PK. MySQL/MariaDB lo permiten en un solo `ALTER`; el resto exige intervención
    /// manual porque el catálogo no expone el nombre de la constraint.
    pub fn set_primary_key(
        &self,
        schema: &str,
        table: &str,
        from: &[String],
        to: &[String],
    ) -> AppResult<Option<String>> {
        match self.dialect {
            SqlDialect::MySql | SqlDialect::MariaDb => {
                let mut actions = Vec::new();
                if !from.is_empty() {
                    actions.push("DROP PRIMARY KEY".to_owned());
                }
                if !to.is_empty() {
                    actions.push(format!(
                        "ADD PRIMARY KEY ({})",
                        quoted_list(self.dialect, to)?
                    ));
                }
                if actions.is_empty() {
                    return Ok(None);
                }
                Ok(Some(format!(
                    "ALTER TABLE {} {};",
                    self.dialect.qualify(schema, table)?,
                    actions.join(", ")
                )))
            }
            SqlDialect::Postgres | SqlDialect::Sqlite => Ok(None),
        }
    }

    /// Añade una FK. SQLite no permite `ALTER TABLE ... ADD FOREIGN KEY`.
    pub fn add_foreign_key(
        &self,
        schema: &str,
        table: &str,
        foreign_key: &ForeignKey,
    ) -> AppResult<Option<String>> {
        match self.dialect {
            SqlDialect::Postgres | SqlDialect::MySql | SqlDialect::MariaDb => Ok(Some(format!(
                "ALTER TABLE {} ADD {};",
                self.dialect.qualify(schema, table)?,
                self.foreign_key_clause(schema, foreign_key)?
            ))),
            SqlDialect::Sqlite => Ok(None),
        }
    }

    /// Elimina una FK. Sin nombre en el catálogo no se puede generar el `DROP`.
    pub fn drop_foreign_key(
        &self,
        schema: &str,
        table: &str,
        foreign_key: &ForeignKey,
    ) -> AppResult<Option<String>> {
        let Some(name) = foreign_key.name() else {
            return Ok(None);
        };
        let qualified = self.dialect.qualify(schema, table)?;
        let name = self.dialect.quote(name)?;

        match self.dialect {
            SqlDialect::Postgres => Ok(Some(format!(
                "ALTER TABLE {qualified} DROP CONSTRAINT {name};"
            ))),
            SqlDialect::MySql | SqlDialect::MariaDb => Ok(Some(format!(
                "ALTER TABLE {qualified} DROP FOREIGN KEY {name};"
            ))),
            SqlDialect::Sqlite => Ok(None),
        }
    }

    fn foreign_key_clause(&self, schema: &str, foreign_key: &ForeignKey) -> AppResult<String> {
        let mut clause = String::new();
        if let Some(name) = foreign_key.name() {
            clause.push_str("CONSTRAINT ");
            clause.push_str(&self.dialect.quote(name)?);
            clause.push(' ');
        }

        clause.push_str("FOREIGN KEY (");
        clause.push_str(&quoted_list(self.dialect, foreign_key.columns())?);
        clause.push_str(") REFERENCES ");
        clause.push_str(&self.dialect.qualify(
            foreign_key.referenced_schema().unwrap_or(schema),
            foreign_key.referenced_table(),
        )?);

        if !foreign_key.referenced_columns().is_empty() {
            clause.push_str(" (");
            clause.push_str(&quoted_list(
                self.dialect,
                foreign_key.referenced_columns(),
            )?);
            clause.push(')');
        }

        if let Some(action) = action_clause("ON DELETE", foreign_key.on_delete())? {
            clause.push(' ');
            clause.push_str(&action);
        }
        if let Some(action) = action_clause("ON UPDATE", foreign_key.on_update())? {
            clause.push(' ');
            clause.push_str(&action);
        }

        Ok(clause)
    }
}

/// Aplica `outside` a cada carácter que no está entre comillas; lo citado se conserva tal cual.
/// Devuelve `None` si una comilla queda abierta.
fn map_unquoted(value: &str, mut outside: impl FnMut(char) -> char) -> Option<String> {
    let mut quote = None;
    let mapped = value
        .chars()
        .map(|character| match quote {
            Some(open) => {
                if character == open {
                    quote = None;
                }
                character
            }
            None => {
                if matches!(character, '\'' | '"' | '`') {
                    quote = Some(character);
                }
                outside(character)
            }
        })
        .collect();
    quote.is_none().then_some(mapped)
}

const INTEGER_TYPES: [&str; 6] = [
    "tinyint",
    "smallint",
    "mediumint",
    "int",
    "integer",
    "bigint",
];

/// Compara tipos sin depender de mayúsculas ni espacios accidentales del catálogo.
///
/// Los valores de `enum`/`set` y los nombres citados sí distinguen mayúsculas. El ancho de
/// presentación de los enteros (`int(11)`) no cambia el tipo y MySQL 8 ya no lo devuelve;
/// `tinyint(1)` se conserva porque es el booleano de MySQL.
pub(crate) fn normalized_type(value: &str) -> String {
    let value = value.trim();
    let lower = map_unquoted(value, |character| character.to_ascii_lowercase())
        .unwrap_or_else(|| value.to_owned());
    let Some((base, rest)) = lower.split_once('(') else {
        return lower;
    };
    if !INTEGER_TYPES.contains(&base) || lower.contains("zerofill") {
        return lower;
    }
    match rest.split_once(')') {
        Some((width, _)) if base == "tinyint" && width == "1" => lower,
        Some((width, suffix)) if width.chars().all(|digit| digit.is_ascii_digit()) => {
            format!("{base}{suffix}")
        }
        _ => lower,
    }
}

/// `true` si todo valor de `from` cabe en `to` sin recortes. Ante la duda, `false`.
pub(crate) fn type_widens(from: &str, to: &str) -> bool {
    let (from, to) = (normalized_type(from), normalized_type(to));
    if let (Some(from), Some(to)) = (integer_rank(&from), integer_rank(&to)) {
        return from.1 == to.1 && from.0 <= to.0;
    }
    let (Some((from_base, from_args)), Some((to_base, to_args))) =
        (sized_type(&from), sized_type(&to))
    else {
        return false;
    };
    if from_base != to_base {
        return false;
    }
    match (from_base, from_args.as_slice(), to_args.as_slice()) {
        (_, _, []) => !matches!(from_base, "char" | "character"),
        ("numeric" | "decimal", from, to) => {
            let parts = |args: &[u32]| {
                let scale = args.get(1).copied().unwrap_or(0);
                Some((args.first()?.checked_sub(scale)?, scale))
            };
            match (parts(from), parts(to)) {
                (Some(from), Some(to)) => from.0 <= to.0 && from.1 <= to.1,
                _ => false,
            }
        }
        (_, [from], [to]) => from <= to,
        _ => false,
    }
}

/// `(tamaño relativo, signo)` de un entero.
fn integer_rank(value: &str) -> Option<(usize, &str)> {
    let (base, sign) = value.split_once(' ').unwrap_or((value, ""));
    let base = match base {
        "integer" => "int",
        "tinyint(1)" => "tinyint",
        other => other,
    };
    let rank = INTEGER_TYPES.iter().position(|name| *name == base)?;
    Some((rank, sign))
}

/// Tipos cuyo tamaño se puede comparar: `(nombre, argumentos)`.
fn sized_type(value: &str) -> Option<(&str, Vec<u32>)> {
    let (base, args) = match value.split_once('(') {
        Some((base, rest)) => (base, rest.strip_suffix(')')?),
        None => (value, ""),
    };
    if !matches!(
        base,
        "varchar"
            | "character varying"
            | "char"
            | "character"
            | "varbinary"
            | "bit varying"
            | "numeric"
            | "decimal"
    ) {
        return None;
    }
    let args = args
        .split(',')
        .filter(|part| !part.trim().is_empty())
        .map(|part| part.trim().parse().ok())
        .collect::<Option<Vec<_>>>()?;
    Some((base, args))
}

fn normalized_default(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

fn quoted_list(dialect: SqlDialect, identifiers: &[String]) -> AppResult<String> {
    let mut quoted = Vec::with_capacity(identifiers.len());
    for identifier in identifiers {
        quoted.push(dialect.quote(identifier)?);
    }
    Ok(quoted.join(", "))
}

fn validate_type(data_type: &str) -> AppResult<&str> {
    let trimmed = data_type.trim();
    // Un `;` solo es válido dentro de un valor citado, como en `enum('a;b')`.
    let mut separator = false;
    let balanced = map_unquoted(trimmed, |character| {
        separator |= character == ';';
        character
    })
    .is_some();
    if trimmed.is_empty() || trimmed.contains('\0') || separator || !balanced {
        return Err(DomainError::new(
            "schema.invalid-column-type",
            "El tipo de la columna no es válido para generar DDL",
        )
        .with_detail("type", data_type));
    }
    Ok(trimmed)
}

fn validate_default(default: &str) -> AppResult<&str> {
    let trimmed = default.trim();
    if trimmed.contains('\0') {
        return Err(DomainError::new(
            "schema.invalid-default",
            "El valor por defecto contiene un carácter no válido",
        ));
    }
    Ok(trimmed)
}

fn action_clause(keyword: &str, value: Option<&str>) -> AppResult<Option<String>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let action = value.trim().to_ascii_uppercase();
    if action.is_empty() {
        return Ok(None);
    }
    if !matches!(
        action.as_str(),
        "NO ACTION" | "RESTRICT" | "CASCADE" | "SET NULL" | "SET DEFAULT"
    ) {
        return Err(DomainError::new(
            "schema.invalid-foreign-key-action",
            "La acción de la clave foránea no es válida",
        )
        .with_detail("action", value));
    }
    Ok(Some(format!("{keyword} {action}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::domain::{ForeignKey, Table};

    fn column(name: &str, ordinal: u32, data_type: &str, nullable: bool, primary: bool) -> Column {
        Column::new(name, ordinal, data_type, nullable, primary, None).expect("columna")
    }

    fn customers() -> Table {
        Table::new(
            "customers",
            TableKind::Table,
            vec![
                column("id", 1, "integer", false, true),
                column("name", 2, "character varying(100)", false, false),
                column("email", 3, "character varying(255)", true, false),
            ],
            vec!["id".to_owned()],
            Vec::new(),
        )
        .expect("tabla")
    }

    fn orders() -> Table {
        let foreign_keys = vec![ForeignKey::new(
            Some("orders_customer_fk".to_owned()),
            vec!["customer_id".to_owned()],
            "customers",
            vec!["id".to_owned()],
            Some("cascade".to_owned()),
            Some("no action".to_owned()),
        )
        .expect("fk")];

        Table::new(
            "orders",
            TableKind::Table,
            vec![
                column("id", 1, "integer", false, true),
                column("customer_id", 2, "integer", false, false),
            ],
            vec!["id".to_owned()],
            foreign_keys,
        )
        .expect("tabla")
    }

    #[test]
    fn f_09_1_postgres_ddl_quotes_identifiers_and_keys() {
        let ddl = DdlGenerator::new(SqlDialect::Postgres)
            .create_table("public", &customers())
            .expect("ddl");

        assert_eq!(
            ddl,
            "CREATE TABLE \"public\".\"customers\" (\n  \
             \"id\" integer NOT NULL,\n  \
             \"name\" character varying(100) NOT NULL,\n  \
             \"email\" character varying(255),\n  \
             PRIMARY KEY (\"id\")\n);"
        );
    }

    #[test]
    fn f_09_1_postgres_ddl_includes_foreign_keys_and_actions() {
        let ddl = DdlGenerator::new(SqlDialect::Postgres)
            .create_table("public", &orders())
            .expect("ddl");

        assert!(ddl.contains(
            "CONSTRAINT \"orders_customer_fk\" FOREIGN KEY (\"customer_id\") \
             REFERENCES \"public\".\"customers\" (\"id\") ON DELETE CASCADE ON UPDATE NO ACTION"
        ));
    }

    #[test]
    fn f_09_1_mysql_and_mariadb_use_backticks_and_explicit_nullability() {
        for dialect in [SqlDialect::MySql, SqlDialect::MariaDb] {
            let ddl = DdlGenerator::new(dialect)
                .create_table("shop", &customers())
                .expect("ddl");
            assert!(ddl.starts_with("CREATE TABLE `shop`.`customers` ("));
            assert!(ddl.contains("`email` character varying(255) NULL"));
            assert!(ddl.contains("PRIMARY KEY (`id`)"));
            assert!(!ddl.contains('"'));
        }
    }

    #[test]
    fn f_09_1_sqlite_does_not_qualify_main() {
        let generator = DdlGenerator::new(SqlDialect::Sqlite);
        let main = generator.create_table("main", &customers()).expect("ddl");
        assert!(main.starts_with("CREATE TABLE \"customers\" ("));

        let attached = generator
            .create_table("reporting", &customers())
            .expect("ddl");
        assert!(attached.starts_with("CREATE TABLE \"reporting\".\"customers\" ("));
    }

    #[test]
    fn f_09_1_embedded_quotes_are_escaped() {
        let table = Table::new(
            "order\"items",
            TableKind::Table,
            vec![column("select", 1, "integer", false, true)],
            vec!["select".to_owned()],
            Vec::new(),
        )
        .expect("tabla");

        let postgres = DdlGenerator::new(SqlDialect::Postgres)
            .create_table("public", &table)
            .expect("ddl");
        assert!(postgres.contains("\"public\".\"order\"\"items\""));
        assert!(postgres.contains("\"select\" integer NOT NULL"));

        let mysql = DdlGenerator::new(SqlDialect::MySql)
            .create_table("shop", &table)
            .expect("ddl");
        assert!(mysql.contains("`shop`.`order\"items`"));
        assert!(mysql.contains("`select` integer NOT NULL"));
    }

    #[test]
    fn f_09_1_ddl_for_a_view_is_honest_about_the_missing_definition() {
        let view = Table::new(
            "active_orders",
            TableKind::View,
            vec![column("id", 1, "integer", false, true)],
            Vec::new(),
            Vec::new(),
        )
        .expect("vista");

        let error = DdlGenerator::new(SqlDialect::Postgres)
            .create_table("public", &view)
            .expect_err("sin definición de vista");
        assert_eq!(error.code(), "schema.ddl-unsupported");
    }

    #[test]
    fn f_09_1_invalid_foreign_key_actions_are_rejected() {
        let table = Table::new(
            "orders",
            TableKind::Table,
            vec![
                column("id", 1, "integer", false, true),
                column("customer_id", 2, "integer", false, false),
            ],
            vec!["id".to_owned()],
            vec![ForeignKey::new(
                None,
                vec!["customer_id".to_owned()],
                "customers",
                vec!["id".to_owned()],
                Some("DROP TABLE".to_owned()),
                None,
            )
            .expect("fk")],
        )
        .expect("tabla");

        let error = DdlGenerator::new(SqlDialect::Postgres)
            .create_table("public", &table)
            .expect_err("acción inválida");
        assert_eq!(error.code(), "schema.invalid-foreign-key-action");
    }

    #[test]
    fn f_09_1_foreign_keys_and_attributes_keep_what_the_catalog_knows() {
        let table = Table::new(
            "lines",
            TableKind::Table,
            vec![
                column("id", 1, "int unsigned", false, true)
                    .with_attributes(Some("AUTO_INCREMENT".to_owned())),
                column("kind", 2, "enum('a;b','c')", true, false),
                column("total", 3, "int", false, false)
                    .with_attributes(Some("GENERATED ALWAYS AS (`id` * 2) STORED".to_owned())),
            ],
            vec!["id".to_owned()],
            vec![ForeignKey::new(
                None,
                vec!["id".to_owned()],
                "orders",
                vec!["id".to_owned()],
                None,
                None,
            )
            .expect("fk")
            .with_referenced_schema(Some("sales".to_owned()))],
        )
        .expect("tabla");

        let ddl = DdlGenerator::new(SqlDialect::MySql)
            .create_table("shop", &table)
            .expect("ddl");
        assert!(
            ddl.contains("`id` int unsigned NOT NULL AUTO_INCREMENT"),
            "{ddl}"
        );
        assert!(ddl.contains("`kind` enum('a;b','c') NULL"), "{ddl}");
        assert!(
            ddl.contains("`total` int GENERATED ALWAYS AS (`id` * 2) STORED NOT NULL"),
            "{ddl}"
        );
        assert!(ddl.contains("REFERENCES `sales`.`orders` (`id`)"), "{ddl}");

        let injected = column("x", 1, "int; DROP TABLE t", true, false);
        assert_eq!(
            DdlGenerator::new(SqlDialect::MySql)
                .column_definition(&injected)
                .expect_err("separador fuera de comillas")
                .code(),
            "schema.invalid-column-type"
        );
    }

    #[test]
    fn f_09_1_engine_to_dialect_mapping_is_stable() {
        assert_eq!(
            SqlDialect::from_engine(EngineKind::Postgres).expect("pg"),
            SqlDialect::Postgres
        );
        assert_eq!(
            SqlDialect::from_engine(EngineKind::MariaDb).expect("maria"),
            SqlDialect::MariaDb
        );
        assert_eq!(
            SqlDialect::from_engine(EngineKind::Redis)
                .expect_err("sin ddl")
                .code(),
            "schema.dialect-unsupported"
        );
        assert!(SqlDialect::Postgres.supports_transactional_ddl());
        assert!(SqlDialect::Sqlite.supports_transactional_ddl());
        assert!(!SqlDialect::MySql.supports_transactional_ddl());
        assert!(!SqlDialect::MariaDb.supports_transactional_ddl());
    }
}
