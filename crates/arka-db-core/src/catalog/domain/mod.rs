// SPDX-License-Identifier: GPL-3.0-or-later

//! Dominio del catálogo: metadatos normalizados e inmutables.

mod model;

pub use model::{
    CatalogSnapshot, CatalogState, Column, Database, ForeignKey, Schema, Table, TableKind,
};
