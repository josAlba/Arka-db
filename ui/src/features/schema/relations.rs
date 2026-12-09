// SPDX-License-Identifier: GPL-3.0-or-later

//! Presentación del grafo ER (F-04): foco de selección derivado de las aristas del DTO.
//!
//! El núcleo calcula nodos, aristas, cardinalidad y coordenadas; aquí solo se decide cómo se
//! ven. El foco no depende solo del color: el nodo expone `aria-selected` y el resumen lo dice.

use arka_db_contract::schema::{CardinalityDto, GraphEdgeDto};

/// Foco visual de un nodo respecto de la tabla seleccionada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Neutral,
    Selected,
    Related,
    Unrelated,
}

impl Focus {
    pub fn class(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::Selected => "selected",
            Self::Related => "related",
            Self::Unrelated => "unrelated",
        }
    }
}

/// Foco de una arista: las del vecindario se resaltan y las demás se ocultan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeFocus {
    Neutral,
    Active,
    Muted,
}

impl EdgeFocus {
    pub fn class(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::Active => "active",
            Self::Muted => "muted",
        }
    }

    /// Con una tabla seleccionada, solo se dibuja su vecindario directo.
    pub fn hidden(self) -> bool {
        self == Self::Muted
    }
}

/// Foco de un nodo: seleccionado, relacionado directo, resto o sin selección.
pub fn focus(edges: &[GraphEdgeDto], selected: Option<usize>, index: usize) -> Focus {
    match selected {
        None => Focus::Neutral,
        Some(selected) if selected == index => Focus::Selected,
        Some(selected)
            if edges
                .iter()
                .any(|edge| connects(edge.from, edge.to, selected, index)) =>
        {
            Focus::Related
        }
        Some(_) => Focus::Unrelated,
    }
}

/// Foco de una arista del padre `from` al hijo `to` respecto de la selección.
pub fn edge_focus(selected: Option<usize>, from: usize, to: usize) -> EdgeFocus {
    match selected {
        None => EdgeFocus::Neutral,
        Some(selected) if from == selected || to == selected => EdgeFocus::Active,
        Some(_) => EdgeFocus::Muted,
    }
}

fn connects(from: usize, to: usize, first: usize, second: usize) -> bool {
    (from == first && to == second) || (from == second && to == first)
}

/// Modificador CSS de la cardinalidad. `N:M` se dibuja punteada; el resto, continua.
pub fn cardinality_modifier(cardinality: CardinalityDto) -> &'static str {
    match cardinality {
        CardinalityDto::ManyToMany => " er-edge--many",
        CardinalityDto::OneToOne | CardinalityDto::OneToMany => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(from: usize, to: usize, cardinality: CardinalityDto) -> GraphEdgeDto {
        GraphEdgeDto {
            from,
            to,
            cardinality,
            label: format!("t{from}.id → t{to}.id"),
        }
    }

    fn edges() -> Vec<GraphEdgeDto> {
        vec![
            edge(0, 1, CardinalityDto::OneToMany),
            edge(1, 2, CardinalityDto::ManyToMany),
            edge(3, 4, CardinalityDto::OneToOne),
        ]
    }

    #[test]
    fn f_04_3_selection_splits_tables_into_selected_related_and_unrelated() {
        let edges = edges();
        let selected = Some(0);

        assert_eq!(focus(&edges, selected, 0), Focus::Selected);
        assert_eq!(focus(&edges, selected, 1), Focus::Related);
        assert_eq!(focus(&edges, selected, 4), Focus::Unrelated);
        assert_eq!(focus(&edges, None, 4), Focus::Neutral);
    }

    #[test]
    fn f_04_3_only_the_selected_neighbourhood_stays_drawn() {
        let edges = edges();
        let selected = Some(1);

        assert_eq!(
            edge_focus(selected, edges[0].from, edges[0].to),
            EdgeFocus::Active
        );
        assert_eq!(
            edge_focus(selected, edges[1].from, edges[1].to),
            EdgeFocus::Active
        );
        let background = edge_focus(selected, edges[2].from, edges[2].to);
        assert_eq!(background, EdgeFocus::Muted);
        assert!(background.hidden());
        assert_eq!(
            edge_focus(None, edges[2].from, edges[2].to),
            EdgeFocus::Neutral
        );
    }

    #[test]
    fn f_04_2_many_to_many_edges_use_the_dashed_modifier() {
        assert_eq!(
            cardinality_modifier(CardinalityDto::ManyToMany),
            " er-edge--many"
        );
        assert_eq!(cardinality_modifier(CardinalityDto::OneToOne), "");
        assert_eq!(cardinality_modifier(CardinalityDto::OneToMany), "");
    }
}
