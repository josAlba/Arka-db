// SPDX-License-Identifier: GPL-3.0-or-later

//! Enlace entre el cielo del mapa y su espejo accesible (el árbol de la columna).
//!
//! El árbol y el lienzo no comparten un antecesor propio (los monta `map_screen`), así que el
//! foco compartido vive en una señal de la sesión. Lo ideal es moverla a `Workspace`
//! (`state.rs`) cuando ese archivo esté libre; la API no cambiaría.

use leptos::prelude::*;

/// Lo que tiene el foco en el cielo: un servidor y, opcionalmente, una de sus bases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkyFocus {
    pub connection: String,
    pub database: Option<String>,
}

thread_local! {
    // `ArcRwSignal`: contada por referencias, no pertenece al `Owner` del primer componente
    // que la lee, así que no se libera cuando ese componente se desmonta.
    static FOCUS: ArcRwSignal<Option<SkyFocus>> = ArcRwSignal::new(None);
}

/// Señal compartida del foco del cielo (una por hilo/sesión de UI).
pub fn sky_focus() -> ArcRwSignal<Option<SkyFocus>> {
    FOCUS.with(Clone::clone)
}

/// Cambia el foco solo si es distinto: evita bucles entre árbol y lienzo.
pub fn set_sky_focus(next: Option<SkyFocus>) {
    let signal = sky_focus();
    if signal.with_untracked(|current| *current != next) {
        signal.set(next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La señal sobrevive a que se libere el dueño que la leyó primero (árbol o cielo).
    #[test]
    fn f_03_6_shared_focus_outlives_the_first_owner() {
        let owner = Owner::new();
        owner.with(|| {
            set_sky_focus(Some(SkyFocus {
                connection: "c1".to_owned(),
                database: None,
            }));
        });
        drop(owner);
        assert_eq!(
            sky_focus().get_untracked().map(|focus| focus.connection),
            Some("c1".to_owned())
        );
        set_sky_focus(None);
        assert_eq!(sky_focus().get_untracked(), None);
    }
}
