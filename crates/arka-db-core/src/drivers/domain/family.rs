// SPDX-License-Identifier: GPL-3.0-or-later

//! Familia funcional de un motor.

/// Familia a la que pertenece un motor de datos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EngineFamily {
    Relational,
    Document,
    KeyValue,
    Analytics,
    TimeSeries,
    File,
    Search,
    Graph,
}
