// SPDX-License-Identifier: GPL-3.0-or-later

//! Opciones de una conexión: TLS, túnel SSH, aspecto y secretos (F-01.1, F-01.6).

use crate::shared::{AppResult, DomainError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TlsMode {
    #[default]
    Disable,
    Prefer,
    Require,
    VerifyFull,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshAuth {
    /// Agente SSH y claves por defecto del usuario.
    Agent,
    KeyFile(String),
    Password,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshTunnel {
    host: String,
    port: u16,
    user: String,
    auth: SshAuth,
}

impl SshTunnel {
    pub fn new(
        host: impl Into<String>,
        port: u16,
        user: impl Into<String>,
        auth: SshAuth,
    ) -> AppResult<Self> {
        let (host, user) = (host.into(), user.into());
        // Acaban como argumentos de `ssh`: nada que parezca una opción.
        let safe = |value: &str| {
            !value.is_empty()
                && !value.starts_with('-')
                && !value.chars().any(|c| c.is_whitespace() || c.is_control())
        };
        let key_ok = match &auth {
            SshAuth::KeyFile(path) => !path.trim().is_empty() && !path.contains('\0'),
            _ => true,
        };
        let host_ok = safe(&host) && super::server_target::is_valid_host(&host);
        if !host_ok || !safe(&user) || port == 0 || !key_ok {
            return Err(DomainError::new(
                "connections.invalid-ssh",
                "El túnel SSH necesita servidor, puerto, usuario y clave válidos",
            ));
        }
        Ok(Self {
            host,
            port,
            user,
            auth,
        })
    }

    pub fn host(&self) -> &str {
        &self.host
    }
    pub fn port(&self) -> u16 {
        self.port
    }
    pub fn user(&self) -> &str {
        &self.user
    }
    pub fn auth(&self) -> &SshAuth {
        &self.auth
    }
}

/// Color e icono elegidos por la persona. Sin ellos manda el motor.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Appearance {
    color: Option<String>,
    icon: Option<String>,
}

impl Appearance {
    pub fn new(color: Option<String>, icon: Option<String>) -> AppResult<Self> {
        let color_ok = color.as_deref().is_none_or(|value| {
            value.len() == 7
                && value.starts_with('#')
                && value[1..].chars().all(|c| c.is_ascii_hexdigit())
        });
        let icon_ok = icon.as_deref().is_none_or(|value| {
            !value.is_empty() && value.len() <= 24 && value.chars().all(|c| c.is_ascii_lowercase())
        });
        if !color_ok || !icon_ok {
            return Err(DomainError::new(
                "connections.invalid-appearance",
                "El color debe ser #RRGGBB y el icono uno de la lista",
            ));
        }
        Ok(Self { color, icon })
    }

    pub fn color(&self) -> Option<&str> {
        self.color.as_deref()
    }
    pub fn icon(&self) -> Option<&str> {
        self.icon.as_deref()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SecretKind {
    Password,
    SshPassword,
    SshPassphrase,
}

impl SecretKind {
    pub const ALL: [Self; 3] = [Self::Password, Self::SshPassword, Self::SshPassphrase];

    pub fn key(self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::SshPassword => "ssh.password",
            Self::SshPassphrase => "ssh.passphrase",
        }
    }
}

/// Secretos resueltos en memoria para abrir una conexión. Nunca se serializan ni se imprimen.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ConnectionSecrets {
    pub password: Option<String>,
    pub ssh_password: Option<String>,
    pub ssh_passphrase: Option<String>,
}

impl ConnectionSecrets {
    pub fn get(&self, kind: SecretKind) -> Option<&str> {
        match kind {
            SecretKind::Password => self.password.as_deref(),
            SecretKind::SshPassword => self.ssh_password.as_deref(),
            SecretKind::SshPassphrase => self.ssh_passphrase.as_deref(),
        }
    }

    pub fn set(&mut self, kind: SecretKind, value: Option<String>) {
        match kind {
            SecretKind::Password => self.password = value,
            SecretKind::SshPassword => self.ssh_password = value,
            SecretKind::SshPassphrase => self.ssh_passphrase = value,
        }
    }
}

impl std::fmt::Debug for ConnectionSecrets {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ConnectionSecrets(<redactado>)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_01_6_ssh_rejects_values_that_look_like_options() {
        for (host, user) in [
            ("-oProxyCommand=x", "ana"),
            ("host", "-l"),
            ("a b", "ana"),
            // #59 · El servidor SSH sigue las mismas reglas de host que el destino.
            ("ana@bastion", "ana"),
            ("bastion#x", "ana"),
        ] {
            let error = SshTunnel::new(host, 22, user, SshAuth::Agent).unwrap_err();
            assert_eq!(error.code(), "connections.invalid-ssh");
        }
        assert!(SshTunnel::new("bastion", 22, "ana", SshAuth::Agent).is_ok());
    }

    #[test]
    fn f_01_3_appearance_only_accepts_hex_colors_and_simple_icons() {
        assert!(Appearance::new(Some("#FF7A18".into()), Some("shop".into())).is_ok());
        assert!(Appearance::new(Some("red;}".into()), None).is_err());
        assert!(Appearance::new(None, Some("<svg>".into())).is_err());
    }

    #[test]
    fn f_01_6_secrets_are_never_printed() {
        let secrets = ConnectionSecrets {
            password: Some("hunter2".into()),
            ..Default::default()
        };
        assert!(!format!("{secrets:?}").contains("hunter2"));
    }
}
