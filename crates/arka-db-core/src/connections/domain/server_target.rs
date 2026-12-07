// SPDX-License-Identifier: GPL-3.0-or-later

/// Destino de un motor servido por red. No contiene contraseñas ni secretos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerTarget {
    host: String,
    port: u16,
    database: Option<String>,
    username: Option<String>,
}

impl ServerTarget {
    pub fn new(
        host: impl Into<String>,
        port: u16,
        database: Option<String>,
        username: Option<String>,
    ) -> Result<Self, crate::shared::DomainError> {
        let host = host.into();
        if host.trim().is_empty() || host.contains(['\0', '/', '\\']) {
            return Err(crate::shared::DomainError::new(
                "connections.invalid-host",
                "El host no puede estar vacío ni contener separadores de ruta",
            ));
        }
        if port == 0 {
            return Err(crate::shared::DomainError::new(
                "connections.invalid-port",
                "El puerto debe ser mayor que cero",
            ));
        }
        if database
            .as_deref()
            .is_some_and(|value| value.contains('\0'))
        {
            return Err(crate::shared::DomainError::new(
                "connections.invalid-database",
                "La base de datos contiene un carácter no válido",
            ));
        }
        Ok(Self {
            host,
            port,
            database,
            username,
        })
    }

    pub fn host(&self) -> &str {
        &self.host
    }
    pub fn port(&self) -> u16 {
        self.port
    }
    pub fn database(&self) -> Option<&str> {
        self.database.as_deref()
    }
    pub fn username(&self) -> Option<&str> {
        self.username.as_deref()
    }

    pub fn display_target(&self) -> String {
        match &self.database {
            Some(database) => format!("{}:{}/{}", self.host, self.port, database),
            None => format!("{}:{}", self.host, self.port),
        }
    }
}
