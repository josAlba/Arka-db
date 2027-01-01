// SPDX-License-Identifier: GPL-3.0-or-later

use crate::connections::domain::EngineKind;
use crate::query::domain::SqlSyntax;

/// Reglas léxicas del motor de una conexión (ADR-0019).
pub fn syntax_for(engine: EngineKind) -> SqlSyntax {
    match engine {
        EngineKind::Postgres => SqlSyntax::Postgres,
        EngineKind::MySql | EngineKind::MariaDb => SqlSyntax::MySql,
        EngineKind::Sqlite => SqlSyntax::Sqlite,
        _ => SqlSyntax::Generic,
    }
}
