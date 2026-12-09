// SPDX-License-Identifier: GPL-3.0-or-later

//! Validación de rutas y nombres sin tocar el sistema de archivos.
//!
//! El dominio comprueba la **forma** del valor (extensión coherente, sin controles), pero no si
//! el archivo existe: abrir o crear el destino es responsabilidad del adaptador.

use std::path::Path;

use crate::backup::domain::DumpFormat;
use crate::shared::{AppResult, DomainError};

pub(crate) fn validate_artifact_path(
    value: &str,
    format: DumpFormat,
    field: &str,
) -> AppResult<String> {
    let path = value.trim();

    if path.is_empty() {
        return Err(DomainError::new(
            "backup.invalid-path",
            format!("La ruta de {field} no puede estar vacía"),
        ));
    }
    if path.contains('\0') {
        return Err(DomainError::new(
            "backup.invalid-path",
            format!("La ruta de {field} contiene un carácter no válido"),
        ));
    }
    if path.chars().count() > 4096 {
        return Err(DomainError::new(
            "backup.invalid-path",
            format!("La ruta de {field} es demasiado larga"),
        ));
    }

    let extension = Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase);

    match extension {
        Some(extension) if format.extensions().contains(&extension.as_str()) => Ok(path.to_owned()),
        _ => Err(DomainError::new(
            "backup.extension-mismatch",
            format!(
                "La extensión de {field} no corresponde al formato {}",
                format.label()
            ),
        )
        .with_detail("path", path)
        .with_detail("format", format.label())
        .with_detail("expected", format.extensions().join("|"))),
    }
}

/// Nombres de esquema, tabla o base que acaban como argumentos de un cliente externo.
///
/// No se aceptan controles ni un guion inicial: un valor así podría confundirse con una opción
/// del binario. No se comprueba nada más; citar identificadores es del dialecto.
pub(crate) fn validate_object_name(value: &str, field: &str) -> AppResult<String> {
    let name = value.trim();

    if name.is_empty() {
        return Err(DomainError::new(
            "backup.invalid-name",
            format!("El nombre de {field} no puede estar vacío"),
        ));
    }
    if name.chars().count() > 256 {
        return Err(DomainError::new(
            "backup.invalid-name",
            format!("El nombre de {field} es demasiado largo"),
        ));
    }
    if name.starts_with('-') || name.chars().any(char::is_control) || name.contains('\0') {
        return Err(DomainError::new(
            "backup.invalid-name",
            format!("El nombre de {field} contiene caracteres no válidos"),
        )
        .with_detail("field", field));
    }

    Ok(name.to_owned())
}

/// Destino de una restauración: nombre de base o ruta. No se exige extensión.
pub(crate) fn validate_destination(value: &str, field: &str) -> AppResult<String> {
    let destination = value.trim();

    if destination.is_empty() {
        return Err(DomainError::new(
            "backup.invalid-destination",
            format!("El destino de {field} no puede estar vacío"),
        ));
    }
    if destination.chars().count() > 4096
        || destination.starts_with('-')
        || destination.contains('\0')
        || destination.chars().any(char::is_control)
    {
        return Err(DomainError::new(
            "backup.invalid-destination",
            format!("El destino de {field} contiene caracteres no válidos"),
        )
        .with_detail("field", field));
    }

    Ok(destination.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_18_1_paths_require_a_coherent_extension() {
        assert_eq!(
            validate_artifact_path("/tmp/shop.sql", DumpFormat::Sql, "destino").expect("válida"),
            "/tmp/shop.sql"
        );
        assert_eq!(
            validate_artifact_path("/tmp/shop.dump", DumpFormat::PostgresCustom, "destino")
                .expect("válida"),
            "/tmp/shop.dump"
        );
        assert_eq!(
            validate_artifact_path("/tmp/shop.sqlite", DumpFormat::SqliteFile, "destino")
                .expect("válida"),
            "/tmp/shop.sqlite"
        );

        let error =
            validate_artifact_path("/tmp/shop.sqlite", DumpFormat::Sql, "destino").unwrap_err();
        assert_eq!(error.code(), "backup.extension-mismatch");
        assert_eq!(
            error.details().get("format").map(String::as_str),
            Some("sql")
        );
    }

    #[test]
    fn f_18_1_paths_reject_empty_controls_and_oversize_values() {
        assert_eq!(
            validate_artifact_path("  ", DumpFormat::Sql, "destino")
                .unwrap_err()
                .code(),
            "backup.invalid-path"
        );
        assert_eq!(
            validate_artifact_path("x\0.sql", DumpFormat::Sql, "destino")
                .unwrap_err()
                .code(),
            "backup.invalid-path"
        );
        assert_eq!(
            validate_artifact_path(
                &format!("{}.sql", "a".repeat(5000)),
                DumpFormat::Sql,
                "destino"
            )
            .unwrap_err()
            .code(),
            "backup.invalid-path"
        );
    }

    #[test]
    fn f_18_1_object_names_reject_option_like_values() {
        assert_eq!(
            validate_object_name("--table=secret", "tabla")
                .unwrap_err()
                .code(),
            "backup.invalid-name"
        );
        assert_eq!(
            validate_object_name("tabla\nrara", "tabla")
                .unwrap_err()
                .code(),
            "backup.invalid-name"
        );
        assert_eq!(
            validate_object_name("  tablas  ", "tabla").unwrap(),
            "tablas"
        );
    }
}
