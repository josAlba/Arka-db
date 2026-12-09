// SPDX-License-Identifier: GPL-3.0-or-later

//! Ventana de paginación compartida por historial y auditoría.

/// Límite máximo de una página. Protege la UI y el almacén local de consultas enormes.
pub const MAX_PAGE_LIMIT: u32 = 500;
/// Límite por defecto cuando el cliente no lo indica (`0`).
pub const DEFAULT_PAGE_LIMIT: u32 = 100;

/// Normaliza el filtro de conexión: recorta y convierte vacío en `None`.
pub fn normalize_connection(connection: Option<String>) -> Option<String> {
    connection.and_then(|value| {
        let value = value.trim();
        (!value.is_empty()).then(|| value.to_owned())
    })
}

/// Filtro normalizado: conexión opcional y ventana `limit`/`offset`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PageWindow {
    connection: Option<String>,
    limit: u32,
    offset: u32,
}

impl PageWindow {
    pub(crate) fn new(connection: Option<String>, limit: u32, offset: u32) -> Self {
        let connection = normalize_connection(connection);
        let limit = if limit == 0 {
            DEFAULT_PAGE_LIMIT
        } else {
            limit.min(MAX_PAGE_LIMIT)
        };
        Self {
            connection,
            limit,
            offset,
        }
    }

    pub(crate) fn connection(&self) -> Option<&str> {
        self.connection.as_deref()
    }

    pub(crate) fn limit(&self) -> u32 {
        self.limit
    }

    pub(crate) fn offset(&self) -> u32 {
        self.offset
    }
}
