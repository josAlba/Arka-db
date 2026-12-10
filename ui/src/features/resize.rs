// SPDX-License-Identifier: GPL-3.0-or-later

//! Separadores arrastrables de los paneles laterales e inferiores (F-06/F-14).
//!
//! Una sola implementación para todas las columnas y paneles: la columna izquierda, la
//! consulta acoplada, el asistente, la salud y el reparto editor/resultados. El tamaño vive
//! en el `Workspace` y, si el separador tiene clave, se recuerda en `localStorage`. Aquí solo
//! se traduce el gesto (puntero o teclado) a un valor normalizado.

use leptos::prelude::*;
use wasm_bindgen::JsCast;

/// Borde del panel donde vive el separador. De él depende el signo del arrastre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    /// Borde izquierdo: arrastrar a la izquierda agranda.
    Left,
    /// Borde derecho (columna izquierda): arrastrar a la derecha agranda.
    Right,
    /// Borde superior: arrastrar hacia arriba agranda.
    Top,
    /// Borde inferior: arrastrar hacia abajo agranda.
    Bottom,
}

impl Edge {
    pub fn is_horizontal(self) -> bool {
        !matches!(self, Self::Left | Self::Right)
    }

    /// Signo del crecimiento respecto al eje: `Right` y `Bottom` crecen al alejarse del
    /// origen; `Left` y `Top`, al acercarse.
    pub fn growth(self) -> f64 {
        match self {
            Self::Right | Self::Bottom => 1.0,
            Self::Left | Self::Top => -1.0,
        }
    }
}

/// Paso de teclado del separador, en píxeles.
pub const KEY_STEP: f64 = 24.0;

/// Cambio de tamaño de una flecha según el borde: la flecha mueve el separador en su
/// dirección, así que agranda o encoge según de qué lado esté el panel. Las flechas del otro
/// eje no hacen nada.
pub fn key_delta(edge: Edge, key: &str) -> Option<f64> {
    let toward_origin = match (edge.is_horizontal(), key) {
        (false, "ArrowLeft") | (true, "ArrowUp") => true,
        (false, "ArrowRight") | (true, "ArrowDown") => false,
        _ => return None,
    };
    let movement = if toward_origin { -KEY_STEP } else { KEY_STEP };
    Some(movement * edge.growth())
}

/// Lee un tamaño guardado. Lo corrupto o no finito se ignora; lo válido se recorta a los
/// límites actuales (la ventana pudo encoger desde la última sesión).
pub fn parse_stored(raw: Option<&str>, min: f64, max: f64) -> Option<f64> {
    let value: f64 = raw?.trim().parse().ok()?;
    value.is_finite().then(|| clamp_extent(value, min, max))
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

/// Valor guardado por el usuario para una preferencia de diseño.
pub fn load_pref(key: &str) -> Option<String> {
    storage()?.get_item(key).ok().flatten()
}

/// Guarda una preferencia de diseño; sin `localStorage` (modo privado) no pasa nada.
pub fn save_pref(key: &str, value: &str) {
    if let Some(storage) = storage() {
        let _ = storage.set_item(key, value);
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

/// Marca el documento mientras se arrastra: el CSS quita transiciones y selección de texto
/// para que la columna siga al puntero sin retraso.
fn mark_resizing(active: bool) {
    let Some(root) = document().document_element() else {
        return;
    };
    let _ = if active {
        root.set_attribute("data-resizing", "")
    } else {
        root.remove_attribute("data-resizing")
    };
}

#[component]
pub fn PanelResizer(
    /// Borde del panel que se arrastra; cambia con el acople.
    #[prop(into)]
    edge: Signal<Edge>,
    /// Tamaño en píxeles que se actualiza al arrastrar.
    size: RwSignal<f64>,
    limits: PanelLimits,
    /// Clave de `localStorage` para recordar el tamaño entre sesiones.
    #[prop(optional)]
    storage_key: Option<&'static str>,
    /// Nombre accesible del separador.
    #[prop(optional)]
    label: Option<&'static str>,
) -> impl IntoView {
    // (coordenada inicial, tamaño inicial, borde).
    let drag = StoredValue::new(None::<(f64, f64, Edge)>);
    let dragging = RwSignal::new(false);

    // Tamaño recordado: se aplica al montar, recortado a la ventana actual.
    if let Some(key) = storage_key {
        let current = edge.get_untracked();
        let stored = parse_stored(
            load_pref(key).as_deref(),
            limits.min(current),
            limits.max(current, limit(current)),
        );
        if let Some(stored) = stored {
            size.set(stored);
        }
    }
    let persist = move || {
        if let Some(key) = storage_key {
            save_pref(key, &format!("{:.0}", size.get_untracked()));
        }
    };

    let start_resize = move |event: web_sys::PointerEvent| {
        if event.button() != 0 {
            return;
        }
        let current = edge.get_untracked();
        let start = if current.is_horizontal() {
            f64::from(event.client_y())
        } else {
            f64::from(event.client_x())
        };
        drag.set_value(Some((start, size.get_untracked(), current)));
        dragging.set(true);
        mark_resizing(true);
        if let Some(target) = event
            .current_target()
            .and_then(|target| target.dyn_into::<web_sys::HtmlElement>().ok())
        {
            let _ = target.set_pointer_capture(event.pointer_id());
            let _ = target.focus();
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
        let delta = (now - start) * current.growth();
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
        if drag.get_value().is_some() {
            persist();
        }
        drag.set_value(None);
        dragging.set(false);
        mark_resizing(false);
    };
    on_cleanup(move || mark_resizing(false));

    let reset_size = move |_| {
        let current = edge.get_untracked();
        size.set(limits.default_size(current));
        persist();
    };

    // Teclado: las flechas mueven el separador en su dirección; Inicio/Fin, a los topes.
    let resize_keys = move |event: web_sys::KeyboardEvent| {
        let current = edge.get_untracked();
        let key = event.key();
        let min = limits.min(current);
        let max = limits.max(current, limit(current));
        let next = match key.as_str() {
            "Home" => min,
            "End" => max,
            _ => match key_delta(current, &key) {
                Some(delta) => size.get_untracked() + delta,
                None => return,
            },
        };
        size.set(clamp_extent(next, min, max));
        persist();
        event.prevent_default();
    };

    view! {
        <div
            class="panel-resizer"
            class:panel-resizer--horizontal=move || edge.get().is_horizontal()
            class:panel-resizer--left=move || edge.get() == Edge::Left
            class:panel-resizer--right=move || edge.get() == Edge::Right
            class:panel-resizer--top=move || edge.get() == Edge::Top
            class:panel-resizer--bottom=move || edge.get() == Edge::Bottom
            class:is-dragging=move || dragging.get()
            role="separator"
            tabindex="0"
            aria-orientation=move || if edge.get().is_horizontal() { "horizontal" } else { "vertical" }
            aria-label=label.unwrap_or("Redimensionar el panel")
            aria-valuemin=move || format!("{:.0}", limits.min(edge.get()))
            aria-valuemax=move || format!("{:.0}", limits.max(edge.get(), limit(edge.get())))
            aria-valuenow=move || format!("{:.0}", size.get())
            title="Arrastra o usa las flechas para cambiar el tamaño · doble clic para restablecer"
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

    #[test]
    fn f_06_arrow_keys_move_the_separator_in_their_direction() {
        // Panel a la derecha (separador en su borde izquierdo): ← agranda.
        assert_eq!(key_delta(Edge::Left, "ArrowLeft"), Some(KEY_STEP));
        assert_eq!(key_delta(Edge::Left, "ArrowRight"), Some(-KEY_STEP));
        // Columna izquierda (separador en su borde derecho): → agranda.
        assert_eq!(key_delta(Edge::Right, "ArrowRight"), Some(KEY_STEP));
        assert_eq!(key_delta(Edge::Right, "ArrowLeft"), Some(-KEY_STEP));
        // Editor sobre resultados (borde inferior): ↓ agranda.
        assert_eq!(key_delta(Edge::Bottom, "ArrowDown"), Some(KEY_STEP));
        assert_eq!(key_delta(Edge::Top, "ArrowUp"), Some(KEY_STEP));
        // Las flechas del otro eje no hacen nada.
        assert_eq!(key_delta(Edge::Right, "ArrowUp"), None);
        assert_eq!(key_delta(Edge::Bottom, "ArrowLeft"), None);
        assert_eq!(key_delta(Edge::Left, "Enter"), None);
    }

    #[test]
    fn f_06_stored_sizes_are_validated_and_clamped() {
        assert_eq!(parse_stored(None, 200.0, 600.0), None);
        assert_eq!(parse_stored(Some("abc"), 200.0, 600.0), None);
        assert_eq!(parse_stored(Some("NaN"), 200.0, 600.0), None);
        assert_eq!(parse_stored(Some("inf"), 200.0, 600.0), None);
        assert_eq!(parse_stored(Some(" 420 "), 200.0, 600.0), Some(420.0));
        // La ventana encogió desde la última sesión: se recorta al máximo actual.
        assert_eq!(parse_stored(Some("900"), 200.0, 600.0), Some(600.0));
        assert_eq!(parse_stored(Some("10"), 200.0, 600.0), Some(200.0));
    }

    #[test]
    fn f_03_3_left_column_grows_to_the_right_and_is_vertical() {
        assert!(!Edge::Right.is_horizontal());
        assert_eq!(Edge::Right.growth(), 1.0);
        assert_eq!(Edge::Left.growth(), -1.0);
        assert!(Edge::Bottom.is_horizontal());
    }
}
