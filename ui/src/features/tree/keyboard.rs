// SPDX-License-Identifier: GPL-3.0-or-later

//! Navegación por teclado del árbol de la columna izquierda (F-03.2, issue #76).
//!
//! Patrón ARIA *tree* con *roving tabindex*: solo la fila activa está en la secuencia de
//! tabulación y las flechas mueven la fila activa. Lógica pura sobre las filas visibles.

/// Lo mínimo de una fila visible que necesita la navegación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NavRow {
    pub depth: u8,
    pub expandable: bool,
    pub expanded: bool,
}

/// Qué hacer tras pulsar una tecla sobre la fila `current`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nav {
    /// Mover el foco a la fila con este índice.
    Focus(usize),
    /// Expandir la fila (el foco se queda en ella).
    Expand(usize),
    /// Contraer la fila (el foco se queda en ella).
    Collapse(usize),
    /// Activar la fila: abrir base, seleccionar tabla o alternar el contenedor.
    Activate(usize),
    /// La tecla no es del árbol: no se consume.
    Ignore,
}

/// Fila que debe ser tabulable: la activa si sigue visible; si no, la primera.
pub fn tab_stop(len: usize, active: Option<usize>) -> Option<usize> {
    match active {
        Some(index) if index < len => Some(index),
        _ if len > 0 => Some(0),
        _ => None,
    }
}

/// Padre de una fila: la fila anterior más cercana con menor profundidad.
pub fn parent(rows: &[NavRow], index: usize) -> Option<usize> {
    let depth = rows.get(index)?.depth;
    rows[..index].iter().rposition(|row| row.depth < depth)
}

pub fn navigate(rows: &[NavRow], current: usize, key: &str) -> Nav {
    let Some(row) = rows.get(current).copied() else {
        return if rows.is_empty() {
            Nav::Ignore
        } else {
            Nav::Focus(0)
        };
    };
    let last = rows.len() - 1;
    match key {
        "ArrowDown" => Nav::Focus((current + 1).min(last)),
        "ArrowUp" => Nav::Focus(current.saturating_sub(1)),
        "Home" => Nav::Focus(0),
        "End" => Nav::Focus(last),
        "ArrowRight" if row.expandable && !row.expanded => Nav::Expand(current),
        // Abierta: entra en el primer hijo si lo tiene.
        "ArrowRight" if row.expanded => match rows.get(current + 1) {
            Some(next) if next.depth > row.depth => Nav::Focus(current + 1),
            _ => Nav::Focus(current),
        },
        "ArrowRight" => Nav::Focus(current),
        "ArrowLeft" if row.expanded => Nav::Collapse(current),
        "ArrowLeft" => Nav::Focus(parent(rows, current).unwrap_or(current)),
        "Enter" | " " => Nav::Activate(current),
        _ => Nav::Ignore,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(depth: u8, expandable: bool, expanded: bool) -> NavRow {
        NavRow {
            depth,
            expandable,
            expanded,
        }
    }

    /// Grupo abierto › conexión abierta › nota; segunda conexión cerrada.
    fn tree() -> Vec<NavRow> {
        vec![
            row(0, true, true),
            row(1, true, true),
            row(2, false, false),
            row(1, true, false),
        ]
    }

    #[test]
    fn issue_76_arrows_move_between_visible_rows_and_stop_at_the_edges() {
        let rows = tree();
        assert_eq!(navigate(&rows, 0, "ArrowDown"), Nav::Focus(1));
        assert_eq!(navigate(&rows, 3, "ArrowDown"), Nav::Focus(3));
        assert_eq!(navigate(&rows, 2, "ArrowUp"), Nav::Focus(1));
        assert_eq!(navigate(&rows, 0, "ArrowUp"), Nav::Focus(0));
    }

    #[test]
    fn issue_76_home_and_end_jump_to_the_first_and_last_rows() {
        let rows = tree();
        assert_eq!(navigate(&rows, 2, "Home"), Nav::Focus(0));
        assert_eq!(navigate(&rows, 0, "End"), Nav::Focus(3));
    }

    #[test]
    fn issue_76_right_expands_then_enters_the_first_child() {
        let rows = tree();
        assert_eq!(navigate(&rows, 3, "ArrowRight"), Nav::Expand(3));
        assert_eq!(navigate(&rows, 1, "ArrowRight"), Nav::Focus(2));
        // Una hoja no hace nada.
        assert_eq!(navigate(&rows, 2, "ArrowRight"), Nav::Focus(2));
    }

    #[test]
    fn issue_76_right_on_an_open_row_without_children_keeps_focus() {
        let rows = vec![row(0, true, true), row(0, true, false)];
        assert_eq!(navigate(&rows, 0, "ArrowRight"), Nav::Focus(0));
    }

    #[test]
    fn issue_76_left_collapses_then_climbs_to_the_parent() {
        let rows = tree();
        assert_eq!(navigate(&rows, 1, "ArrowLeft"), Nav::Collapse(1));
        assert_eq!(navigate(&rows, 2, "ArrowLeft"), Nav::Focus(1));
        assert_eq!(navigate(&rows, 3, "ArrowLeft"), Nav::Focus(0));
        // La raíz cerrada no tiene padre: el foco se queda.
        let closed = vec![row(0, true, false)];
        assert_eq!(navigate(&closed, 0, "ArrowLeft"), Nav::Focus(0));
    }

    #[test]
    fn issue_76_enter_and_space_activate_and_other_keys_are_ignored() {
        let rows = tree();
        assert_eq!(navigate(&rows, 2, "Enter"), Nav::Activate(2));
        assert_eq!(navigate(&rows, 2, " "), Nav::Activate(2));
        assert_eq!(navigate(&rows, 2, "a"), Nav::Ignore);
        assert_eq!(navigate(&[], 0, "ArrowDown"), Nav::Ignore);
    }

    #[test]
    fn issue_76_a_vanished_active_row_falls_back_to_the_first() {
        assert_eq!(tab_stop(4, Some(2)), Some(2));
        assert_eq!(tab_stop(4, Some(9)), Some(0));
        assert_eq!(tab_stop(4, None), Some(0));
        assert_eq!(tab_stop(0, None), None);
        assert_eq!(navigate(&tree(), 9, "ArrowDown"), Nav::Focus(0));
    }

    #[test]
    fn issue_76_parent_is_the_nearest_shallower_row_above() {
        let rows = tree();
        assert_eq!(parent(&rows, 2), Some(1));
        assert_eq!(parent(&rows, 3), Some(0));
        assert_eq!(parent(&rows, 0), None);
    }
}
