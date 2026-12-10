// SPDX-License-Identifier: GPL-3.0-or-later

//! Qué hace `Esc` en la vista de esquema (#65).
//!
//! Varios diálogos escuchan `keydown` en `window`. Si el ERD decidiera sin mirarlos, con Salud,
//! Historial o el asesor abiertos `Esc` abandonaría la base (y cancelaría la consulta) además de
//! cerrar el diálogo. La decisión es pura para poder probarla sin DOM.

/// Estado relevante para decidir la acción de `Esc` en el ERD.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EscapeContext {
    /// Otro manejador ya atendió la tecla (`preventDefault`).
    pub handled: bool,
    /// Diálogo propio del esquema (F-09) abierto.
    pub schema_dialog: bool,
    /// ERD ampliado a toda la ventana.
    pub expanded: bool,
    /// Cualquier diálogo u overlay ajeno abierto: conexión, ajustes, Salud, Historial, asesor,
    /// paleta, onboarding o el panel de datos.
    pub overlay_open: bool,
    /// Hay una tabla seleccionada en el grafo.
    pub has_selection: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscapeAction {
    /// La tecla pertenece a otro diálogo: el ERD no hace nada.
    Ignore,
    CloseSchemaDialog,
    Collapse,
    ClearSelection,
    /// Volver al mapa. Solo cuando no hay nada más que cerrar.
    Leave,
}

pub fn escape_action(context: EscapeContext) -> EscapeAction {
    if context.handled {
        EscapeAction::Ignore
    } else if context.schema_dialog {
        EscapeAction::CloseSchemaDialog
    } else if context.overlay_open {
        EscapeAction::Ignore
    } else if context.expanded {
        EscapeAction::Collapse
    } else if context.has_selection {
        EscapeAction::ClearSelection
    } else {
        EscapeAction::Leave
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_65_an_open_overlay_owns_escape_and_the_database_stays_open() {
        let context = EscapeContext {
            overlay_open: true,
            ..EscapeContext::default()
        };
        assert_eq!(escape_action(context), EscapeAction::Ignore);

        let expanded = EscapeContext {
            overlay_open: true,
            expanded: true,
            has_selection: true,
            ..EscapeContext::default()
        };
        assert_eq!(escape_action(expanded), EscapeAction::Ignore);
    }

    #[test]
    fn issue_65_escape_already_handled_by_a_dialog_is_ignored() {
        let context = EscapeContext {
            handled: true,
            ..EscapeContext::default()
        };
        assert_eq!(escape_action(context), EscapeAction::Ignore);
    }

    #[test]
    fn issue_65_without_overlays_escape_closes_collapses_clears_then_leaves() {
        let dialog = EscapeContext {
            schema_dialog: true,
            expanded: true,
            ..EscapeContext::default()
        };
        assert_eq!(escape_action(dialog), EscapeAction::CloseSchemaDialog);

        let expanded = EscapeContext {
            expanded: true,
            has_selection: true,
            ..EscapeContext::default()
        };
        assert_eq!(escape_action(expanded), EscapeAction::Collapse);

        let selected = EscapeContext {
            has_selection: true,
            ..EscapeContext::default()
        };
        assert_eq!(escape_action(selected), EscapeAction::ClearSelection);

        assert_eq!(escape_action(EscapeContext::default()), EscapeAction::Leave);
    }
}
