// SPDX-License-Identifier: GPL-3.0-or-later

//! Dónde vive el almacén local (conexiones y ajustes).

use std::fs;
use std::path::{Path, PathBuf};

use arka_db_core::shared::{AppResult, DomainError};

const FILE: &str = "arka-db-connections.sqlite";

/// Almacén dentro de la carpeta de datos de la app. Las versiones anteriores lo creaban en la
/// carpeta desde la que se abrían (`previous`): se copia la primera vez.
pub fn prepare(data_dir: &Path, previous: &Path) -> AppResult<PathBuf> {
    let failed = |error: std::io::Error| {
        DomainError::new(
            "storage.unavailable",
            "No se pudo preparar la carpeta de datos",
        )
        .with_detail("cause", error.to_string())
    };
    fs::create_dir_all(data_dir).map_err(failed)?;
    let store = data_dir.join(FILE);
    let old = previous.join(FILE);
    if !store.exists() && old.is_file() {
        fs::copy(old, &store).map_err(failed)?;
    }
    Ok(store)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("arka-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("carpeta");
        path
    }

    #[test]
    fn f_01_7_the_store_lives_in_the_data_folder_even_if_it_does_not_exist_yet() {
        let root = scratch("nuevo");

        let store = prepare(&root.join("datos/app"), &root).expect("preparar");

        assert_eq!(store, root.join("datos/app").join(FILE));
        assert!(root.join("datos/app").is_dir());
        assert!(!store.exists());
        fs::remove_dir_all(root).expect("limpiar");
    }

    #[test]
    fn f_01_7_a_previous_store_is_copied_once_and_never_overwrites() {
        let root = scratch("migrar");
        let data = root.join("datos");
        fs::write(root.join(FILE), "antiguo").expect("antiguo");

        let store = prepare(&data, &root).expect("preparar");
        assert_eq!(fs::read_to_string(&store).expect("leer"), "antiguo");

        fs::write(&store, "nuevo").expect("nuevo");
        prepare(&data, &root).expect("preparar");
        assert_eq!(fs::read_to_string(&store).expect("leer"), "nuevo");
        assert!(root.join(FILE).exists(), "el original no se borra");
        fs::remove_dir_all(root).expect("limpiar");
    }
}
