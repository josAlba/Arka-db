// SPDX-License-Identifier: GPL-3.0-or-later

//! Explorador y edición de datos por tabla (F-08).
//!
//! La vista pide `data.page` y `data.apply`; el backend construye el SQL por clave primaria,
//! aplica la política de solo lectura y devuelve el preview. Aquí no se genera SQL ni se
//! implementan drivers.

pub mod model;
mod view;

pub use view::DataSheet;
