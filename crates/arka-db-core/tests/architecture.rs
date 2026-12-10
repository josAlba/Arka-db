// SPDX-License-Identifier: GPL-3.0-or-later

//! Verifica las reglas de arquitectura bloqueantes de la constitución (XI).
//!
//! - Dirección de dependencias entre crates.
//! - Dominio sin E/S, async, Tauri, drivers, serde, reloj del sistema ni generación de ids.
//! - Aplicación sin infraestructura ni drivers.
//!
//! Si una comprobación falla, la respuesta es un puerto o una capa nueva, nunca una excepción en este test.

use std::fs;
use std::path::{Path, PathBuf};

use cargo_metadata::{DependencyKind, Metadata, MetadataCommand, Package};

const CORE: &str = "arka-db-core";
const CONTRACT: &str = "arka-db-contract";
const INFRA: &str = "arka-db-infra";
const ENGINES: &str = "arka-db-engines";
const APP: &str = "arka-db-app";

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|path| path.join("Cargo.toml").exists() && path.join("crates").exists())
        .expect("el crate core vive dentro del workspace")
        .to_path_buf()
}

fn metadata() -> Metadata {
    MetadataCommand::new()
        .manifest_path(workspace_root().join("Cargo.toml"))
        .no_deps()
        .exec()
        .expect("cargo metadata debe funcionar")
}

fn package<'a>(metadata: &'a Metadata, name: &str) -> &'a Package {
    metadata
        .packages
        .iter()
        .find(|package| package.name.as_str() == name)
        .unwrap_or_else(|| panic!("falta el crate {name}"))
}

fn normal_and_build_dependencies(package: &Package) -> Vec<String> {
    package
        .dependencies
        .iter()
        .filter(|dependency| dependency.kind != DependencyKind::Development)
        .map(|dependency| dependency.name.clone())
        .collect()
}

fn collect_rust_files(directory: &Path, files: &mut Vec<PathBuf>) {
    collect_files(directory, files, Some("rs"));
}

fn collect_files(directory: &Path, files: &mut Vec<PathBuf>, extension: Option<&str>) {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) => panic!("no se pudo leer {}: {error}", directory.display()),
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, files, extension);
        } else if extension.is_none_or(|extension| {
            path.extension()
                .is_some_and(|candidate| candidate == extension)
        }) {
            files.push(path);
        }
    }
}

fn contexts_with_layer(layer: &str) -> Vec<PathBuf> {
    let source = workspace_root().join("crates").join(CORE).join("src");
    let mut contexts = Vec::new();

    for entry in fs::read_dir(&source)
        .expect("src de core debe existir")
        .flatten()
    {
        let candidate = entry.path().join(layer);
        if candidate.is_dir() {
            contexts.push(candidate);
        }
    }

    contexts
}

fn assert_no_pattern(files: &[PathBuf], patterns: &[&str], rule: &str) {
    for file in files {
        let content = fs::read_to_string(file).expect("archivo Rust legible");
        for pattern in patterns {
            assert!(
                !content.contains(pattern),
                "{} contiene «{}» y viola: {}",
                file.display(),
                pattern,
                rule
            );
        }
    }
}

#[test]
fn f_00_xi_crates_only_depend_inwards() {
    let metadata = metadata();

    let contract = normal_and_build_dependencies(package(&metadata, CONTRACT));
    for dependency in &contract {
        assert!(
            matches!(dependency.as_str(), "serde" | "serde_json"),
            "arka-db-contract no puede depender de {dependency}"
        );
    }

    let core = normal_and_build_dependencies(package(&metadata, CORE));
    for dependency in &core {
        assert!(
            matches!(
                dependency.as_str(),
                "arka-db-contract" | "async-trait" | "serde" | "serde_json"
            ),
            "arka-db-core no puede depender de {dependency}"
        );
    }

    for forbidden in [
        INFRA, ENGINES, APP, "tauri", "tokio", "sqlx", "rusqlite", "redis", "reqwest",
    ] {
        assert!(
            !core.iter().any(|dependency| dependency == forbidden),
            "arka-db-core no puede depender de {forbidden}"
        );
    }

    let infra = normal_and_build_dependencies(package(&metadata, INFRA));
    for dependency in &infra {
        assert!(
            !matches!(dependency.as_str(), APP | ENGINES),
            "arka-db-infra no puede depender de {dependency}"
        );
    }

    let engines = normal_and_build_dependencies(package(&metadata, ENGINES));
    for dependency in &engines {
        assert!(
            !matches!(dependency.as_str(), CONTRACT | INFRA | APP | "tauri"),
            "arka-db-engines no puede depender de {dependency}"
        );
    }

    let app = normal_and_build_dependencies(package(&metadata, APP));
    for required in [CORE, CONTRACT, INFRA, ENGINES] {
        assert!(
            app.iter().any(|dependency| dependency == required),
            "arka-db-app debe componer {required}"
        );
    }
}

#[test]
fn f_00_xi_domain_has_no_io_async_drivers_serde_or_system_clock() {
    let mut files = Vec::new();
    for domain in contexts_with_layer("domain") {
        collect_rust_files(&domain, &mut files);
    }

    assert!(
        !files.is_empty(),
        "debe existir al menos un contexto con carpeta domain/"
    );

    assert_no_pattern(
        &files,
        &[
            "std::fs",
            "std::process",
            "std::net",
            "std::env",
            "std::time::SystemTime",
            "SystemTime::now",
            "Utc::now",
            "chrono",
            "tokio::",
            "async fn",
            ".await",
            "sqlx",
            "rusqlite",
            "redis::",
            "reqwest",
            "tauri",
            "uuid::",
            "serde::",
            "use serde",
            "unsafe",
        ],
        "el dominio es Rust puro, sin E/S, async, drivers, serde ni reloj",
    );

    assert_no_pattern(
        &files,
        &[
            "crate::shared::Bus",
            "crate::shared::Ctx",
            "crate::shared::Handler",
            "crate::shared::EventSink",
        ],
        "el dominio no conoce el bus ni el contexto de aplicación",
    );
}

#[test]
fn f_00_xi_application_does_not_know_infrastructure_or_drivers() {
    let mut files = Vec::new();
    for application in contexts_with_layer("application") {
        collect_rust_files(&application, &mut files);
    }

    assert_no_pattern(
        &files,
        &[
            "arka_db_infra",
            "arka_db_engines",
            "arka_db_app",
            "tauri::",
            "std::fs",
            "std::process",
            "std::net",
            "tokio::",
            "sqlx",
            "rusqlite",
            "redis::",
            "reqwest",
        ],
        "la aplicación solo conoce dominio, contrato y sus puertos",
    );
}

/// Contextos que pueden importarse entre sí (ADR-0016). Cualquier otro cruce exige ADR y actualizar esta tabla.
const ALLOWED_UPSTREAM: &[(&str, &[&str])] = &[
    ("connections", &[]),
    ("catalog", &["connections"]),
    ("query", &["connections"]),
    ("map", &["connections", "catalog"]),
    ("assistant", &["connections", "catalog"]),
    ("system", &[]),
    // Contextos previstos en el SDD: solo pueden mirar a los upstream publicados.
    ("schema", &["catalog", "connections"]),
    ("data", &["catalog", "connections", "query"]),
    ("health", &["connections"]),
    ("backup", &["connections", "catalog"]),
    ("advisor", &["connections", "catalog", "health"]),
    ("audit", &["connections"]),
    ("workspace", &["connections"]),
];

fn context_names(source: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(source)
        .expect("src de core")
        .flatten()
        .filter(|entry| entry.path().join("domain").is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

#[test]
fn f_00_xi_contexts_only_import_allowed_upstream_domains() {
    let source = workspace_root().join("crates").join(CORE).join("src");
    let contexts = context_names(&source);
    assert!(contexts.len() >= 4, "deben existir varios contextos");

    for context in &contexts {
        let allowed = ALLOWED_UPSTREAM
            .iter()
            .find(|(name, _)| name == context)
            .map(|(_, allowed)| *allowed)
            .unwrap_or(&[]);

        // La regla es sobre el DOMINIO: la aplicación puede consumir puertos de otros contextos.
        let mut files = Vec::new();
        collect_rust_files(&source.join(context).join("domain"), &mut files);
        for file in files {
            let content = fs::read_to_string(&file).expect("archivo legible");
            for other in &contexts {
                if other == context || !content.contains(&format!("crate::{other}::")) {
                    continue;
                }
                assert!(
                    allowed.contains(&other.as_str()),
                    "{} importa el contexto «{other}» y no está permitido por ADR-0016",
                    file.display()
                );
            }
        }
    }
}

#[test]
fn f_00_xi_ui_is_rust_only_and_depends_only_on_contract() {
    let ui = workspace_root().join("ui");

    assert!(
        ui.join("Cargo.toml").is_file(),
        "la UI debe ser un crate Rust"
    );

    for forbidden in [
        "package.json",
        "pnpm-lock.yaml",
        "tsconfig.json",
        "vite.config.ts",
        "eslint.config.js",
    ] {
        assert!(
            !ui.join(forbidden).exists(),
            "la UI no puede contener tooling Node: {forbidden}"
        );
    }

    let manifest = fs::read_to_string(ui.join("Cargo.toml")).expect("ui/Cargo.toml legible");
    for forbidden in [
        "arka-db-core",
        "arka-db-infra",
        "arka-db-engines",
        "tauri =",
    ] {
        assert!(
            !manifest.contains(forbidden),
            "la UI no puede depender de {forbidden}"
        );
    }
    assert!(
        manifest.contains("arka-db-contract"),
        "la UI debe usar el contrato IPC"
    );
    assert!(
        manifest.contains("leptos"),
        "la UI debe construirse con Leptos"
    );

    let mut files = Vec::new();
    collect_files(&ui.join("src"), &mut files, None);
    assert!(!files.is_empty(), "la UI debe tener código Rust");

    for file in files {
        let extension = file
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default();
        assert!(
            !matches!(extension, "ts" | "tsx" | "js" | "jsx"),
            "{} introduce JavaScript/TypeScript en la UI",
            file.display()
        );
    }
}

/// #45 · Una sola implementación de la redacción de secretos (`shared::redact_secrets`): un
/// arreglo de seguridad no puede llegar a historial/auditoría y no a salud, o al revés.
#[test]
fn f_00_vii_secret_redaction_has_a_single_implementation() {
    let mut files = Vec::new();
    for krate in [CORE, ENGINES, INFRA] {
        collect_rust_files(
            &workspace_root().join("crates").join(krate).join("src"),
            &mut files,
        );
    }
    collect_rust_files(&workspace_root().join("app").join("src"), &mut files);

    let implementations: Vec<_> = files
        .iter()
        .filter(|file| {
            let text = fs::read_to_string(file).unwrap_or_default();
            text.contains("fn redact_connection_strings(") || text.contains("fn redact_key_values(")
        })
        .map(|file| file.display().to_string())
        .collect();

    assert_eq!(
        implementations.len(),
        1,
        "la redacción de secretos vive solo en shared/redaction.rs: {implementations:?}"
    );
    assert!(implementations[0].ends_with("shared/redaction.rs"));
}
