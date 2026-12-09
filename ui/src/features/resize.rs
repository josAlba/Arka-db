// SPDX-License-Identifier: GPL-3.0-or-later

//! Separadores arrastrables de los paneles laterales e inferiores (F-06/F-14).
//!
//! El tamaño vive en el `Workspace` para recordarse durante la sesión. Aquí solo se
//! traduce el gesto (ratón, puntero o teclado) a un valor normalizado.

use leptos::prelude::*;
use wasm_bindgen::JsCast;

/// Borde del panel donde vive el separador. De él depende el signo del arrastre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    /// Borde izquierdo: arrastrar a la izquierda agranda.
    Left,
    /// Borde superior: arrastrar hacia arriba agranda.
    Top,
    /// Borde inferior: arrastrar hacia abajo agranda.
    Bottom,
}

impl Edge {
    pub fn is_horizontal(self) -> bool {
        !matches!(self, Self::Left)
    }
}

/// Límites de tamaño de un panel, en píxeles. Las fracciones acotan cuánto puede ocupar
/// de la ventana para no dejar sin sitio al área central.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelLimits {
    pub min_width: f64,
    pub max_width: f64,
    pub min_height: f64,
    pub max_height: f64,
    pub default_width: f64,
    pub default_height: f64,
    pub width_fraction: f64,
    pub height_fraction: f64,
}

impl PanelLimits {
    pub fn min(self, edge: Edge) -> f64 {
        if edge.is_horizontal() {
            self.min_height
        } else {
            self.min_width
        }
    }

    pub fn max(self, edge: Edge, viewport: f64) -> f64 {
        let (absolute, fraction) = if edge.is_horizontal() {
            (self.max_height, self.height_fraction)
        } else {
            (self.max_width, self.width_fraction)
        };
        if viewport.is_finite() {
            (viewport * fraction).clamp(self.min(edge), absolute.max(self.min(edge)))
        } else {
            self.min(edge)
        }
    }

    pub fn default_size(self, edge: Edge) -> f64 {
        if edge.is_horizontal() {
            self.default_height
        } else {
            self.default_width
        }
    }
}

/// Ancho visible de la ventana; sin API se asume uno amplio para no encoger el panel.
pub fn viewport_width() -> f64 {
    web_sys::window()
        .and_then(|window| window.inner_width().ok())
        .and_then(|value| value.as_f64())
        .filter(|width| width.is_finite() && *width > 0.0)
        .unwrap_or(1_280.0)
}

pub fn viewport_height() -> f64 {
    web_sys::window()
        .and_then(|window| window.inner_height().ok())
        .and_then(|value| value.as_f64())
        .filter(|height| height.is_finite() && *height > 0.0)
        .unwrap_or(800.0)
}

/// Normaliza un tamaño arrastrado. Un valor no finito cae al mínimo en vez de romper el DOM.
pub fn clamp_extent(extent: f64, min: f64, max: f64) -> f64 {
    if extent.is_finite() {
        extent.max(min).min(max.max(min))
    } else {
        min
    }
}

fn limit(edge: Edge) -> f64 {
    if edge.is_horizontal() {
        viewport_height()
    } else {
        viewport_width()
    }
}

#[component]
pub fn PanelResizer(
    /// Borde del panel que se arrastra; cambia con el acople.
    #[prop(into)]
    edge: Signal<Edge>,
    /// Tamaño en píxeles que se actualiza al arrastrar.
    size: RwSignal<f64>,
    limits: PanelLimits,
) -> impl IntoView {
    // (coordenada inicial, tamaño inicial, borde).
    let drag = StoredValue::new(None::<(f64, f64, Edge)>);
    let dragging = RwSignal::new(false);

    let start_resize = move |event: web_sys::PointerEvent| {
        let current = edge.get_untracked();
        let horizontal = current.is_horizontal();
        let start = if horizontal {
            f64::from(event.client_y())
        } else {
            f64::from(event.client_x())
        };
        drag.set_value(Some((start, size.get_untracked(), current)));
        dragging.set(true);
        if let Some(target) = event
            .current_target()
            .and_then(|target| target.dyn_into::<web_sys::HtmlElement>().ok())
        {
            let _ = target.set_pointer_capture(event.pointer_id());
        }
        event.prevent_default();
    };

    let resize = move |event: web_sys::PointerEvent| {
        let Some((start, extent, current)) = drag.get_value() else {
            return;
        };
        let now = if current.is_horizontal() {
            f64::from(event.client_y())
        } else {
            f64::from(event.client_x())
        };
        // `Left` y `Top` crecen al acercarse al origen; `Bottom` crece al alejarse.
        let delta = if current == Edge::Bottom {
            now - start
        } else {
            start - now
        };
        let min = limits.min(current);
        let max = limits.max(current, limit(current));
        size.set(clamp_extent(extent + delta, min, max));
    };

    let end_resize = move |event: web_sys::PointerEvent| {
        if let Some(target) = event
            .current_target()
            .and_then(|target| target.dyn_into::<web_sys::HtmlElement>().ok())
        {
            let _ = target.release_pointer_capture(event.pointer_id());
        }
        drag.set_value(None);
        dragging.set(false);
    };

    let reset_size = move |_| {
        let current = edge.get_untracked();
        size.set(limits.default_size(current));
    };

    // Teclado: flechas mueven el separador, Inicio/Fin van a los topes.
    let resize_keys = move |event: web_sys::KeyboardEvent| {
        let current = edge.get_untracked();
        let horizontal = current.is_horizontal();
        let key = event.key();
        let valid = match key.as_str() {
            "ArrowLeft" | "ArrowRight" => !horizontal,
            "ArrowUp" | "ArrowDown" => horizontal,
            "Home" | "End" => true,
            _ => false,
        };
        if !valid {
            return;
        }
        let min = limits.min(current);
        let max = limits.max(current, limit(current));
        let step = 24.0;
        let next = match key.as_str() {
            "ArrowLeft" | "ArrowUp" => size.get_untracked() - step,
            "ArrowRight" | "ArrowDown" => size.get_untracked() + step,
            "Home" => min,
            "End" => max,
            _ => return,
        };
        size.set(clamp_extent(next, min, max));
        event.prevent_default();
    };

    view! {
        <div
            class="panel-resizer"
            class:panel-resizer--horizontal=move || edge.get().is_horizontal()
            class:panel-resizer--left=move || edge.get() == Edge::Left
            class:panel-resizer--top=move || edge.get() == Edge::Top
            class:panel-resizer--bottom=move || edge.get() == Edge::Bottom
            class:is-dragging=move || dragging.get()
            role="separator"
            tabindex="0"
            aria-orientation=move || if edge.get().is_horizontal() { "horizontal" } else { "vertical" }
            aria-label="Redimensionar el panel"
            aria-valuemin=move || format!("{:.0}", limits.min(edge.get()))
            aria-valuemax=move || format!("{:.0}", limits.max(edge.get(), limit(edge.get())))
            aria-valuenow=move || format!("{:.0}", size.get())
            title="Arrastra para cambiar el tamaño · doble clic para restablecer"
            on:pointerdown=start_resize
            on:pointermove=resize
            on:pointerup=end_resize
            on:pointercancel=end_resize
            on:keydown=resize_keys
            on:dblclick=reset_size
        ></div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_06_panel_limits_clamp_to_the_window() {
        let limits = PanelLimits {
            min_width: 320.0,
            max_width: 900.0,
            min_height: 180.0,
            max_height: 560.0,
            default_width: 600.0,
            default_height: 300.0,
            width_fraction: 0.7,
            height_fraction: 0.6,
        };

        assert_eq!(limits.max(Edge::Left, 1_000.0), 700.0);
        assert_eq!(limits.max(Edge::Left, 2_000.0), 900.0);
        assert_eq!(limits.max(Edge::Left, 300.0), 320.0);
        assert_eq!(limits.max(Edge::Top, 1_000.0), 560.0);
        assert_eq!(limits.max(Edge::Bottom, 400.0), 240.0);
        assert_eq!(limits.default_size(Edge::Left), 600.0);
        assert_eq!(limits.default_size(Edge::Bottom), 300.0);
        assert_eq!(clamp_extent(f64::NAN, 10.0, 20.0), 10.0);
        assert_eq!(clamp_extent(5.0, 10.0, 20.0), 10.0);
        assert_eq!(clamp_extent(30.0, 10.0, 20.0), 20.0);
    }
}
