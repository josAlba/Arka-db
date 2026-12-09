// SPDX-License-Identifier: GPL-3.0-or-later

//! Dominio del asesor: hallazgos, evidencia e informe (F-21.2).

mod model;
mod rules;

pub use model::{
    Confidence, Evidence, FindingKind, FindingSource, OptimizationFinding, OptimizationReport,
    Severity,
};
pub use rules::OptimizationRules;
