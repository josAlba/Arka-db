// SPDX-License-Identifier: GPL-3.0-or-later

//! Fondo de carta compartido: retícula de coordenadas tenue con cifras en los bordes.

use web_sys::CanvasRenderingContext2d;

use crate::features::starmap::geometry::{grid_step, Camera};
use crate::features::starmap::palette::Palette;

/// Coordenada en unidades de retícula base (96 px de mundo), sin «-0».
pub fn coordinate(world: f64) -> String {
    let value = (world / 96.0).round();
    if value == 0.0 {
        "0".to_owned()
    } else {
        format!("{value:+.0}")
    }
}

/// Retícula de coordenadas de carta, tenue, con cifras en los bordes.
pub fn draw_reticle_grid(
    ctx: &CanvasRenderingContext2d,
    camera: Camera,
    width: f64,
    height: f64,
    palette: &Palette,
) {
    let step = grid_step(camera.scale);
    let view = camera.view_rect(width, height);
    ctx.set_stroke_style_str(&palette.grid);
    ctx.set_line_width(1.0);
    ctx.begin_path();
    let mut wx = (view.x0 / step).floor() * step;
    while wx <= view.x1 {
        let (sx, _) = camera.to_screen(wx, 0.0);
        let sx = sx.round() + 0.5;
        ctx.move_to(sx, 0.0);
        ctx.line_to(sx, height);
        wx += step;
    }
    let mut wy = (view.y0 / step).floor() * step;
    while wy <= view.y1 {
        let (_, sy) = camera.to_screen(0.0, wy);
        let sy = sy.round() + 0.5;
        ctx.move_to(0.0, sy);
        ctx.line_to(width, sy);
        wy += step;
    }
    ctx.stroke();

    draw_ticks(ctx, camera, width, height, palette);

    // Coordenadas en unidades de retícula base (96 px de mundo).
    ctx.set_fill_style_str(&palette.fg3);
    ctx.set_global_alpha(0.7);
    ctx.set_font(&format!("500 10px {}", palette.font_mono));
    ctx.set_text_baseline("top");
    ctx.set_text_align("left");
    let mut wx = (view.x0 / step).ceil() * step;
    while wx <= view.x1 {
        let (sx, _) = camera.to_screen(wx, 0.0);
        let _ = ctx.fill_text(&coordinate(wx), sx + 4.0, 6.0);
        wx += step;
    }
    let mut wy = (view.y0 / step).ceil() * step;
    while wy <= view.y1 {
        let (_, sy) = camera.to_screen(0.0, wy);
        if sy > 20.0 {
            let _ = ctx.fill_text(&coordinate(wy), 6.0, sy + 4.0);
        }
        wy += step;
    }
    ctx.set_global_alpha(1.0);
    ctx.set_text_baseline("alphabetic");
}

/// Marcas de carta, sin ruido: una cruz diminuta donde se cruzan las reglas, ticks en el
/// borde superior e izquierdo (mayores en cada regla, menores a mitad) y una escuadra en la
/// esquina donde se encuentran ambas reglas.
fn draw_ticks(
    ctx: &CanvasRenderingContext2d,
    camera: Camera,
    width: f64,
    height: f64,
    palette: &Palette,
) {
    let step = grid_step(camera.scale);
    let view = camera.view_rect(width, height);
    let half = step / 2.0;
    ctx.set_stroke_style_str(&palette.line_strong);
    ctx.set_line_width(1.0);

    // Cruces en las intersecciones.
    ctx.set_global_alpha(0.55);
    ctx.begin_path();
    for (sx, sy) in crossings(camera, view, step) {
        ctx.move_to(sx - CROSS, sy);
        ctx.line_to(sx + CROSS, sy);
        ctx.move_to(sx, sy - CROSS);
        ctx.line_to(sx, sy + CROSS);
    }
    ctx.stroke();

    // Ticks de borde: mayores en cada regla, menores a mitad de paso.
    ctx.set_global_alpha(0.8);
    ctx.begin_path();
    let mut wx = (view.x0 / half).floor() * half;
    while wx <= view.x1 {
        let (sx, _) = camera.to_screen(wx, 0.0);
        let sx = sx.round() + 0.5;
        let major = ((wx / step).round() * step - wx).abs() < 1e-6;
        ctx.move_to(sx, 0.0);
        ctx.line_to(sx, if major { 6.0 } else { 3.0 });
        wx += half;
    }
    let mut wy = (view.y0 / half).floor() * half;
    while wy <= view.y1 {
        let (_, sy) = camera.to_screen(0.0, wy);
        let sy = sy.round() + 0.5;
        let major = ((wy / step).round() * step - wy).abs() < 1e-6;
        ctx.move_to(0.0, sy);
        ctx.line_to(if major { 6.0 } else { 3.0 }, sy);
        wy += half;
    }
    // Escuadra de la esquina superior izquierda.
    ctx.move_to(0.5, 14.0);
    ctx.line_to(0.5, 0.5);
    ctx.line_to(14.0, 0.5);
    ctx.stroke();
    ctx.set_global_alpha(1.0);
}

/// Brazo de la cruz de cada intersección (px).
const CROSS: f64 = 2.5;

/// Intersecciones de la retícula visibles en pantalla (px, alineadas a medio píxel).
pub fn crossings(
    camera: Camera,
    view: crate::features::starmap::geometry::Rect,
    step: f64,
) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    let mut wy = (view.y0 / step).ceil() * step;
    while wy <= view.y1 {
        let mut wx = (view.x0 / step).ceil() * step;
        while wx <= view.x1 {
            let (sx, sy) = camera.to_screen(wx, wy);
            out.push((sx.round() + 0.5, sy.round() + 0.5));
            wx += step;
        }
        wy += step;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_04_coordinates_have_sign_and_no_negative_zero() {
        assert_eq!(coordinate(0.0), "0");
        assert_eq!(coordinate(-10.0), "0");
        assert_eq!(coordinate(192.0), "+2");
        assert_eq!(coordinate(-96.0), "-1");
    }

    /// Una cruz por intersección visible, nunca una maraña: con cualquier zoom el paso deja
    /// entre 80 y 160 px, así que en 1440×900 hay menos de 220.
    #[test]
    fn f_04_reticle_crossings_are_sparse() {
        for scale in [0.05, 0.3, 0.77, 1.6] {
            let camera = Camera {
                x: 13.0,
                y: -7.0,
                scale,
            };
            let view = camera.view_rect(1440.0, 900.0);
            let points = crossings(camera, view, grid_step(scale));
            assert!(
                !points.is_empty() && points.len() < 220,
                "{scale}: {}",
                points.len()
            );
            assert!(points
                .iter()
                .all(|(x, y)| (-1.0..=1441.0).contains(x) && (-1.0..=901.0).contains(y)));
        }
    }
}
