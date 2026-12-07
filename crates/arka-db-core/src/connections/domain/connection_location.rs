// SPDX-License-Identifier: GPL-3.0-or-later

use super::{ServerTarget, SqlitePath};

/// Dónde vive la base de datos de una conexión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionLocation {
    Sqlite { path: SqlitePath },
    MySql { target: ServerTarget },
    MariaDb { target: ServerTarget },
    Redis { target: ServerTarget },
    Postgres { target: ServerTarget },
    InfluxDb { target: ServerTarget },
}

impl ConnectionLocation {
    pub fn sqlite_path(&self) -> Option<&SqlitePath> {
        match self {
            Self::Sqlite { path } => Some(path),
            _ => None,
        }
    }

    /// Representación legible para la UI (nunca contiene secretos).
    pub fn display_target(&self) -> String {
        match self {
            Self::Sqlite { path } => path.as_str().to_owned(),
            Self::MySql { target }
            | Self::MariaDb { target }
            | Self::Redis { target }
            | Self::Postgres { target }
            | Self::InfluxDb { target } => target.display_target(),
        }
    }

    pub fn server_target(&self) -> Option<&ServerTarget> {
        match self {
            Self::MySql { target }
            | Self::MariaDb { target }
            | Self::Redis { target }
            | Self::Postgres { target }
            | Self::InfluxDb { target } => Some(target),
            Self::Sqlite { .. } => None,
        }
    }
}
