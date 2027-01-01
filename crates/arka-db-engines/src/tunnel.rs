// SPDX-License-Identifier: GPL-3.0-or-later

//! Túnel SSH con el cliente OpenSSH del sistema (ADR-0011).
//!
//! Sin shell: cada argumento va por separado. Los secretos llegan a `ssh` mediante `SSH_ASKPASS`,
//! nunca como argumento. La huella se acepta la primera vez (TOFU) y si cambia, `ssh` se niega.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use arka_db_core::connections::{ConnectionSecrets, SshAuth, SshTunnel};
use arka_db_core::shared::{AppResult, DomainError};
use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};

/// Variable con la que el programa askpass recibe el secreto.
pub const ASKPASS_ENV: &str = "ARKA_DB_ASKPASS";

#[derive(Debug, Clone, Default)]
pub struct TunnelSettings {
    /// Programa que imprime `ARKA_DB_ASKPASS`; por defecto, el propio ejecutable.
    pub askpass: Option<PathBuf>,
    /// Fichero de huellas; por defecto, el del usuario.
    pub known_hosts: Option<PathBuf>,
}

/// Argumento de `ssh -L`. El host llega validado del dominio; un literal IPv6 va entre corchetes
/// para no confundir sus `:` con los separadores del reenvío (#59).
fn forward_spec(local_port: u16, host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("127.0.0.1:{local_port}:[{host}]:{port}")
    } else {
        format!("127.0.0.1:{local_port}:{host}:{port}")
    }
}

/// Túnel abierto; al soltarlo se cierra `ssh`.
pub struct Tunnel {
    pub local_port: u16,
    process: std::sync::Mutex<Child>,
}

fn failed(cause: impl Into<String>) -> DomainError {
    DomainError::new("ssh.tunnel-failed", "No se pudo abrir el túnel SSH")
        .with_detail("cause", cause.into())
}

impl Tunnel {
    /// `false` si `ssh` terminó: el puerto local ya no lleva a ninguna parte.
    pub(crate) fn is_alive(&self) -> bool {
        let mut process = self
            .process
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        matches!(process.try_wait(), Ok(None))
    }

    pub async fn open(
        ssh: &SshTunnel,
        host: &str,
        port: u16,
        secrets: &ConnectionSecrets,
        settings: &TunnelSettings,
    ) -> AppResult<Self> {
        let local_port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .map_err(|error| failed(error.to_string()))?
            .port();

        let mut command = Command::new("ssh");
        command
            .args(["-N", "-o", "ExitOnForwardFailure=yes"])
            .args(["-o", "StrictHostKeyChecking=accept-new"])
            .args(["-o", "ConnectTimeout=10"])
            .args(["-o", "ServerAliveInterval=15"])
            .arg("-L")
            .arg(forward_spec(local_port, host, port))
            .arg("-p")
            .arg(ssh.port().to_string())
            .arg("-l")
            .arg(ssh.user());
        if let Some(path) = &settings.known_hosts {
            command
                .arg("-o")
                .arg(format!("UserKnownHostsFile={}", path.display()));
        }

        let secret = match ssh.auth() {
            SshAuth::Agent => None,
            SshAuth::KeyFile(path) => {
                command
                    .arg("-i")
                    .arg(path)
                    .args(["-o", "IdentitiesOnly=yes"]);
                secrets.ssh_passphrase.as_deref()
            }
            SshAuth::Password => {
                command.args([
                    "-o",
                    "PreferredAuthentications=password,keyboard-interactive",
                ]);
                secrets.ssh_password.as_deref()
            }
        };
        match secret {
            Some(secret) => {
                let askpass = match &settings.askpass {
                    Some(path) => path.clone(),
                    None => std::env::current_exe().map_err(|error| failed(error.to_string()))?,
                };
                command
                    .args(["-o", "NumberOfPasswordPrompts=1"])
                    .env("SSH_ASKPASS", askpass)
                    .env("SSH_ASKPASS_REQUIRE", "force")
                    .env(ASKPASS_ENV, secret);
            }
            // Sin secreto no hay a quién preguntar: que falle en vez de quedarse esperando.
            None => {
                command.args(["-o", "BatchMode=yes"]);
            }
        }

        let mut process = command
            .arg("--")
            .arg(ssh.host())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| failed(format!("no se pudo ejecutar ssh: {error}")))?;

        for _ in 0..200 {
            if let Ok(Some(_)) = process.try_wait() {
                let mut cause = String::new();
                if let Some(mut stderr) = process.stderr.take() {
                    let _ = stderr.read_to_string(&mut cause).await;
                }
                return Err(failed(cause.trim().to_owned()));
            }
            if tokio::net::TcpStream::connect(("127.0.0.1", local_port))
                .await
                .is_ok()
            {
                return Ok(Self {
                    local_port,
                    process: std::sync::Mutex::new(process),
                });
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Err(failed("tiempo de espera agotado"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #59 · El reenvío `-L` lleva el host del destino; un literal IPv6 va entre corchetes.
    #[test]
    fn f_01_6_forward_spec_brackets_ipv6_hosts() {
        assert_eq!(
            forward_spec(40000, "db.local", 5432),
            "127.0.0.1:40000:db.local:5432"
        );
        assert_eq!(
            forward_spec(40000, "::1", 5432),
            "127.0.0.1:40000:[::1]:5432"
        );
    }
}
