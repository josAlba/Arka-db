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
        if !is_valid_host(&host) {
            return Err(crate::shared::DomainError::new(
                "connections.invalid-host",
                "El host debe ser un nombre de máquina o una IP sin espacios, puerto ni símbolos como @, # o ?",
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

    /// Host listo para una URL o un reenvío `host:puerto`: un literal IPv6 va entre corchetes.
    pub fn url_host(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        }
    }

    pub fn display_target(&self) -> String {
        match &self.database {
            Some(database) => format!("{}:{}/{}", self.host, self.port, database),
            None => format!("{}:{}", self.host, self.port),
        }
    }
}

/// Nombre de máquina (letras, dígitos, `-`, `_` y `.` entre etiquetas no vacías), IPv4 o literal
/// IPv6 sin corchetes. El host se interpola en URLs y en `ssh -L` (#59): se rechaza todo lo que
/// pueda cambiar el destino (`@`, `#`, `?`, `/`, `:` de puerto), espacios y caracteres de control.
pub(crate) fn is_valid_host(host: &str) -> bool {
    const MAX_HOST_LEN: usize = 253;
    if host.is_empty() || host.len() > MAX_HOST_LEN {
        return false;
    }
    if host.contains(':') {
        return is_ipv6_literal(host);
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    })
}

/// Forma de un literal IPv6 (`::1`, `fe80::1`, `::ffff:10.0.0.1`); el motor valida el resto.
fn is_ipv6_literal(host: &str) -> bool {
    host.matches(':').count() >= 2
        && host
            .chars()
            .all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(host: &str) -> Result<ServerTarget, crate::shared::DomainError> {
        ServerTarget::new(host, 6379, None, None)
    }

    /// #59 · El host acaba interpolado en URLs (`redis://host:port`) y en `ssh -L`: nada que
    /// cambie el destino real (`attacker@evil`), ni separadores de URL, espacios o controles.
    #[test]
    fn f_01_1_hosts_that_could_confuse_the_destination_are_rejected() {
        for host in [
            "attacker@evil",
            "db#frag",
            "db?x=1",
            "db host",
            " db",
            "db\tx",
            "db\nx",
            "db\u{7}x",
            "db:6380",
            "db/x",
            "-oProxyCommand=x",
            ".db",
            "db..local",
            "[::1]",
            "",
        ] {
            let error = target(host).expect_err(host);
            assert_eq!(error.code(), "connections.invalid-host", "{host:?}");
        }
    }

    #[test]
    fn f_01_1_hostnames_and_ip_literals_are_accepted() {
        for host in [
            "localhost",
            "db.internal.example.com",
            "pg-primary_1",
            "127.0.0.1",
            "::1",
            "fe80::1",
            "2001:db8::10",
        ] {
            assert!(target(host).is_ok(), "{host}");
        }
    }

    /// #59 · Un literal IPv6 va entre corchetes al construir URLs o el reenvío `-L`.
    #[test]
    fn f_01_1_ipv6_hosts_are_bracketed_for_urls() {
        assert_eq!(target("::1").expect("ipv6").url_host(), "[::1]");
        assert_eq!(target("db.local").expect("host").url_host(), "db.local");
    }
}
