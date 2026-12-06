// SPDX-License-Identifier: GPL-3.0-or-later

//! Contexto `catalog`: introspección y metadatos normalizados.

pub mod application;
pub mod domain;

pub use domain::{
    CatalogSnapshot, CatalogState, Column, Database, ForeignKey, Schema, Table, TableKind,
};
