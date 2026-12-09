// SPDX-License-Identifier: GPL-3.0-or-later

//! Contexto `advisor`: reglas locales de optimización, evidencia e informes (F-21).
//!
//! El contexto compone datos de `connections`, `catalog` y `health`. No ejecuta DDL ni llama a
//! la red: la IA es opt-in y, en este paso, se declara como no implementada.

pub mod application;
pub mod domain;

pub use domain::{
    Confidence, Evidence, FindingKind, FindingSource, OptimizationFinding, OptimizationReport,
    OptimizationRules, Severity,
};
