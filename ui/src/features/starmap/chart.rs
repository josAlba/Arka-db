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
}
