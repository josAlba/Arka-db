//! Empaquetado y configuración de la app (docs/sdd/09-ci-cd-releases.md).

use std::path::Path;

fn read(file: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(file)).expect(file)
}

/// Sin firma, ni siquiera ad-hoc, macOS da la app descargada por «dañada».
#[test]
fn macos_bundle_is_at_least_adhoc_signed() {
    let config: serde_json::Value = serde_json::from_slice(&read("tauri.conf.json")).unwrap();
    assert_eq!(config["bundle"]["macOS"]["signingIdentity"], "-");
}

/// La rejilla de iconos de macOS deja 100 px transparentes por lado en un lienzo de 1024.
#[test]
fn macos_icon_keeps_the_system_margin() {
    let icns = read("icons/icon.icns");
    let mut offset = 8;
    let data = loop {
        let size = u32::from_be_bytes(icns[offset + 4..offset + 8].try_into().unwrap()) as usize;
        if &icns[offset..offset + 4] == b"ic10" {
            break &icns[offset + 8..offset + size];
        }
        offset += size;
    };

    let mut reader = png::Decoder::new(std::io::Cursor::new(data))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!((info.width, info.height), (1024, 1024));
    assert_eq!(info.color_type, png::ColorType::Rgba);
    let alpha = |x: usize, y: usize| pixels[(y * 1024 + x) * 4 + 3];

    for (x, y) in [(512, 90), (512, 933), (90, 512), (933, 512)] {
        assert_eq!(alpha(x, y), 0, "el margen ({x},{y}) debe ser transparente");
    }
    for (x, y) in [(512, 110), (512, 913), (110, 512), (913, 512)] {
        assert_eq!(alpha(x, y), 255, "la forma ({x},{y}) debe ser opaca");
    }
}

/// La interfaz es WASM y se descarga con `fetch` desde la propia app: sin `'self'` la ventana queda negra.
#[test]
fn csp_lets_the_ui_fetch_its_own_wasm() {
    let config: serde_json::Value = serde_json::from_slice(&read("tauri.conf.json")).unwrap();
    let csp = config["app"]["security"]["csp"].as_str().unwrap();
    let connect = csp
        .split(';')
        .map(str::trim)
        .find_map(|directive| directive.strip_prefix("connect-src "))
        .unwrap();
    assert!(connect.split(' ').any(|source| source == "'self'"));
}

/// #77 · InfluxDB es Beta y solo lista su catálogo: el README no puede prometer consultas.
#[test]
fn readme_presents_influxdb_as_catalog_only_beta() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let readme = std::fs::read_to_string(root.join("README.md")).unwrap();
    let row = readme
        .lines()
        .find(|line| line.starts_with("| InfluxDB"))
        .expect("fila de InfluxDB en la tabla de motores");

    assert!(row.contains("Beta"), "{row}");
    assert!(row.contains("solo catálogo"), "{row}");
    assert!(!row.contains("Disponible"), "{row}");
}

/// #42 · La rama de integración es `develop`: CI e Integration se disparan en sus PR y nadie usa `developer`.
#[test]
fn ci_and_integration_target_the_develop_branch() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let workflows = root.join(".github").join("workflows");
    for workflow in ["ci.yml", "integration.yml"] {
        let text = std::fs::read_to_string(workflows.join(workflow)).unwrap();
        let branches = text
            .split("pull_request:")
            .nth(1)
            .and_then(|rest| rest.lines().find(|line| line.contains("branches:")))
            .unwrap_or_else(|| panic!("{workflow} sin pull_request.branches"));
        assert!(
            branches
                .split(['[', ']', ','])
                .any(|branch| branch.trim() == "develop"),
            "{workflow} debe dispararse en PR a develop: {branches}"
        );
    }
    let docs = [
        "AGENTS.md",
        "docs/sdd/00-constitucion.md",
        "docs/sdd/09-ci-cd-releases.md",
    ];
    let workflow_files = std::fs::read_dir(&workflows)
        .unwrap()
        .map(|entry| entry.unwrap().path());
    for file in docs.iter().map(|doc| root.join(doc)).chain(workflow_files) {
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            !text.contains("developer"),
            "{} aún menciona `developer`",
            file.display()
        );
    }
}
