// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::tunnel::TunnelSettings;

/// Ajustes compartidos por los adaptadores de copia de seguridad.
#[derive(Debug, Clone)]
pub struct BackupSettings {
    /// Carpeta para destinos relativos (por defecto, la carpeta de datos de la app).
    pub backup_dir: Option<PathBuf>,
    /// Tiempo máximo por operación. Es solo una red de seguridad contra procesos colgados: una
    /// base grande tarda horas y quien decide parar es el usuario, cancelando.
    pub timeout: Duration,
    /// Ajustes del túnel SSH reutilizados por los routers.
    pub tunnels: TunnelSettings,
}

impl Default for BackupSettings {
    fn default() -> Self {
        Self {
            backup_dir: None,
            timeout: Duration::from_secs(24 * 60 * 60),
            tunnels: TunnelSettings::default(),
        }
    }
}

impl BackupSettings {
    pub fn with_backup_dir(mut self, directory: impl Into<PathBuf>) -> Self {
        self.backup_dir = Some(directory.into());
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn with_tunnel_settings(mut self, tunnels: TunnelSettings) -> Self {
        self.tunnels = tunnels;
        self
    }
}

/// Resuelve el destino: las rutas absolutas se respetan; las relativas van a `backup_dir`.
pub(crate) fn resolve_destination(settings: &BackupSettings, raw: &str) -> PathBuf {
    let path = Path::new(raw);
    if path.is_absolute() {
        return path.to_path_buf();
    }
    match &settings.backup_dir {
        Some(directory) => directory.join(path),
        None => path.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_18_1_large_copies_are_not_cut_short_by_the_default_limit() {
        assert!(BackupSettings::default().timeout >= Duration::from_secs(12 * 60 * 60));
    }

    #[test]
    fn f_18_1_relative_destinations_live_in_the_backup_folder() {
        let settings = BackupSettings::default().with_backup_dir("/var/arka/backups");

        assert_eq!(
            resolve_destination(&settings, "shop.sql"),
            PathBuf::from("/var/arka/backups/shop.sql")
        );
        assert_eq!(
            resolve_destination(&settings, "/tmp/shop.sql"),
            PathBuf::from("/tmp/shop.sql")
        );
    }
}
