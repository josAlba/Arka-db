// SPDX-License-Identifier: GPL-3.0-or-later

//! Tipos del catálogo: el texto trae longitud, precisión y signo (`varchar(50)`,
//! `numeric(10,2)`, `int unsigned`, `text[]`). Para decidir por tipo solo cuenta la base.

/// Tipo en minúsculas sin argumentos: `timestamp(3) with time zone` → `timestamp with time zone`.
/// Los valores de un `enum('int','date')` no cuentan como tipo.
pub fn base_type(data_type: &str) -> String {
    let mut base = String::with_capacity(data_type.len());
    let mut depth = 0_u32;
    for character in data_type.chars() {
        match character {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => base.extend(character.to_lowercase()),
            _ => {}
        }
    }
    base.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Un array de PostgreSQL viaja y se edita como texto, sea cual sea su elemento.
pub fn is_array(data_type: &str) -> bool {
    let base = base_type(data_type);
    base.ends_with("[]") || base.ends_with(" array") || base.starts_with('_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_08_3_only_the_base_type_counts() {
        assert_eq!(base_type("VARCHAR(50)"), "varchar");
        assert_eq!(base_type("int(10) unsigned"), "int unsigned");
        assert_eq!(
            base_type("timestamp(3) with time zone"),
            "timestamp with time zone"
        );
        assert_eq!(base_type("enum('int','date')"), "enum");
        assert!(is_array("text[]"));
        assert!(is_array("numeric(10,2)[]"));
        assert!(!is_array("text"));
    }
}
