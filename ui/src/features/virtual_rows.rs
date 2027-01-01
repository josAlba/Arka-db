// SPDX-License-Identifier: GPL-3.0-or-later

//! Listas largas: qué filas se montan según el desplazamiento.
//!
//! Lógica pura, con filas de altos distintos. La fila enfocada o seleccionada se monta siempre:
//! si saliera del DOM se perdería el foco del teclado y `aria-activedescendant` quedaría roto.

use std::ops::Range;

/// Filas de margen a cada lado del área visible.
pub const OVERSCAN: usize = 8;

/// Borde superior de cada fila y, al final, el alto total: siempre `n + 1` valores.
pub fn offsets(heights: impl IntoIterator<Item = f64>) -> Vec<f64> {
    let mut offsets = vec![0.0];
    let mut total = 0.0;
    for height in heights {
        total += height;
        offsets.push(total);
    }
    offsets
}

/// Filas visibles con `viewport` px de alto desde `top`, más el margen.
pub fn visible(offsets: &[f64], top: f64, viewport: f64) -> Range<usize> {
    let count = offsets.len().saturating_sub(1);
    // Primera fila cuyo borde inferior pasa de `top` y primera que empieza bajo el área.
    let first = offsets[1..].partition_point(|bottom| *bottom <= top);
    let last = offsets[..count].partition_point(|start| *start < top + viewport);
    first.min(count).saturating_sub(OVERSCAN)..(last + OVERSCAN).min(count)
}

/// Índices que se montan: los visibles y la fila que no puede desmontarse.
pub fn mounted(range: Range<usize>, keep: Option<usize>) -> Vec<usize> {
    let mut rows: Vec<usize> = range.collect();
    if let Some(keep) = keep {
        if let Err(position) = rows.binary_search(&keep) {
            rows.insert(position, keep);
        }
    }
    rows
}

/// Desplazamiento que lleva la fila `index` a la vista; `None` si ya se ve entera.
pub fn scroll_to(offsets: &[f64], index: usize, top: f64, viewport: f64) -> Option<f64> {
    let (start, end) = (*offsets.get(index)?, *offsets.get(index + 1)?);
    if start < top {
        Some(start)
    } else if end > top + viewport {
        Some((end - viewport).max(0.0))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_03_2_only_the_rows_in_view_are_mounted() {
        let offsets = offsets(std::iter::repeat_n(24.0, 10_000));
        assert_eq!(offsets.last(), Some(&240_000.0));
        let range = visible(&offsets, 24_000.0, 480.0);
        assert_eq!(range, 1_000 - OVERSCAN..1_020 + OVERSCAN);
        assert_eq!(visible(&offsets, 0.0, 480.0), 0..20 + OVERSCAN);
        assert_eq!(visible(&offsets, 1e9, 480.0).end, 10_000);
        assert_eq!(visible(&[0.0], 0.0, 480.0), 0..0);
    }

    #[test]
    fn f_03_2_rows_of_different_heights_keep_their_place() {
        let offsets = offsets([24.0, 28.0, 24.0]);
        assert_eq!(offsets, [0.0, 24.0, 52.0, 76.0]);
        assert_eq!(scroll_to(&offsets, 1, 30.0, 40.0), Some(24.0));
        assert_eq!(scroll_to(&offsets, 2, 0.0, 60.0), Some(16.0));
        assert_eq!(scroll_to(&offsets, 0, 0.0, 60.0), None);
        assert_eq!(scroll_to(&offsets, 9, 0.0, 60.0), None);
    }

    #[test]
    fn f_03_2_the_focused_row_is_never_unmounted() {
        assert_eq!(mounted(5..8, Some(2)), [2, 5, 6, 7]);
        assert_eq!(mounted(5..8, Some(6)), [5, 6, 7]);
        assert_eq!(mounted(5..8, Some(90)), [5, 6, 7, 90]);
        assert_eq!(mounted(5..8, None), [5, 6, 7]);
    }
}
