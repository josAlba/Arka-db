// SPDX-License-Identifier: GPL-3.0-or-later

//! Editor SQL: dialectos, resaltado, autocompletado y componente Leptos.

pub mod complete;
pub mod dialect;
// El componente vive en `editor.rs` por la API pública del módulo; el nombre coincide a propósito.
#[allow(clippy::module_inception)]
mod editor;
pub mod gutter;
pub mod highlight;

pub use complete::{Suggestion, SuggestionKind};
pub use dialect::SqlDialect;
pub use editor::{utf16_len, utf16_slice, EditorState, SqlEditor};
