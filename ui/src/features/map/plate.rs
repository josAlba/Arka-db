// SPDX-License-Identifier: GPL-3.0-or-later

//! Lógica pura de las placas del mapa de inicio (F-03): códigos estables y magnitud de los
//! astros. Sin E/S ni DOM, para poder probarla con `cargo test`.

/// Código estable de un servidor según su posición en el mapa: `S-01`, `S-02`… `S-120`.
///
/// La columna izquierda y el mapa leen el mismo `ServerMapDto`, así que el código coincide en
/// ambos sitios.
pub fn server_code(index: usize) -> String {
    format!("S-{:02}", index + 1)
}

/// Código de una base dentro de su servidor: `S-04·2`.
pub fn database_code(server: &str, index: usize) -> String {
    format!("{server}·{}", index + 1)
}

/// Magnitud del astro (0 = más brillante, 5 = más tenue) según sus objetos (tablas + vistas).
///
/// Escala absoluta y logarítmica: no depende de las demás bases, así que una base no cambia
/// de brillo cuando se añade otra conexión.
pub fn magnitude(objects: u64) -> u8 {
    match objects {
        200.. => 0,
        80..=199 => 1,
        30..=79 => 2,
        10..=29 => 3,
        3..=9 => 4,
        _ => 5,
    }
}

/// Cifra corta del astro: `7`, `1,2k` (`1.2k` en inglés), `12k`.
pub fn short_count(value: u64) -> String {
    match value {
        0..=999 => value.to_string(),
        1_000..=9_999 => {
            let text = format!("{:.1}k", value as f64 / 1_000.0);
            crate::i18n::decimal_separator(&text)
        }
        _ => format!("{}k", value / 1_000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_03_1_server_codes_are_stable_and_zero_padded() {
        assert_eq!(server_code(0), "S-01");
        assert_eq!(server_code(3), "S-04");
        assert_eq!(server_code(119), "S-120");
    }

    #[test]
    fn f_03_1_database_codes_extend_the_server_code() {
        assert_eq!(database_code("S-04", 1), "S-04·2");
    }

    #[test]
    fn f_03_1_magnitude_follows_the_volume_brightest_first() {
        assert_eq!(magnitude(0), 5);
        assert_eq!(magnitude(2), 5);
        assert_eq!(magnitude(3), 4);
        assert_eq!(magnitude(10), 3);
        assert_eq!(magnitude(30), 2);
        assert_eq!(magnitude(80), 1);
        assert_eq!(magnitude(200), 0);
        assert_eq!(magnitude(50_000), 0);
        // Monótona: más objetos nunca dan un astro más tenue.
        let mut previous = u8::MAX;
        for objects in 0..400 {
            let current = magnitude(objects);
            assert!(current <= previous);
            previous = current;
        }
    }

    #[test]
    fn f_03_1_counts_are_short_and_use_decimal_comma() {
        assert_eq!(short_count(7), "7");
        assert_eq!(short_count(999), "999");
        assert_eq!(short_count(1_234), "1,2k");
        assert_eq!(short_count(12_345), "12k");
    }
}
