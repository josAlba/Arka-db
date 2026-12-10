# 09 · CI/CD y releases

## Modelo de ramas (GitFlow ligero)
| Rama | Propósito | Protección |
|---|---|---|
| `main` | Código publicado; cada merge = release | PR obligatoria, 1 aprobación, CI verde, historial lineal, sin force push ni borrado |
| `develop` | Integración continua | PR obligatoria, CI verde, sin force push ni borrado |
| `feature/<issue>-<slug>` | Trabajo de una issue | — |
| `fix/<issue>-<slug>` | Corrección | — |
| `release/x.y.z` | Estabilización previa a `main` | — |
| `hotfix/x.y.z` | Urgente desde `main` | — |

Flujo: `feature/*` → PR a `develop` → `release/x.y.z` → PR a `main` → tag `vX.Y.Z` → workflow de release → merge back a `develop`.

La única rama de integración es `develop`: `ci.yml` e `integration.yml` se disparan en los PR a `main` y `develop`.
El test `ci_and_integration_target_the_develop_branch` (`app/tests/bundle.rs`) falla si un workflow o este documento
vuelve a usar otro nombre. Si el remoto conserva una rama histórica con otro nombre, se renombra a `develop` (#42).

## Pipelines (GitHub Actions)

### `ci.yml` (push y PR a `main`/`develop`)
Matriz `ubuntu-latest`, `macos-latest`, `windows-latest` con Rust estable, target `wasm32-unknown-unknown` y Trunk.

1. `cargo fmt --all --check`
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. `cargo test --workspace`
4. **`cargo test -p arka-db-core --test architecture`** (bloqueante)
5. **`cargo test -p arka-db-core --test cqrs`** (bloqueante)
6. `cargo llvm-cov` (informativo hasta completar la suite; objetivo 80 % de líneas y 90 % en dominio+aplicación)
7. `cargo deny check` (bloqueante: advisories, licencias y fuentes)
8. `cargo fmt --manifest-path ui/Cargo.toml -- --check`
9. `cargo clippy --manifest-path ui/Cargo.toml --target wasm32-unknown-unknown --all-targets -- -D warnings`
10. `cargo test --manifest-path ui/Cargo.toml --lib`
11. `cd ui && trunk build --release`
12. `arka-db --smoke-ui` en Linux, macOS y Windows (job `ui-smoke`): abre la ventana y falla si la interfaz no llega a
    llamar al motor. Sin instaladores en cada PR.

### `integration.yml` (PR a `main`/`develop` y nightly)
- Servicios Docker de GitHub Actions: PostgreSQL 17, MySQL 8.4, MariaDB y Redis 7 (con `requirepass`).
- `cargo test -p arka-db-engines --test live -- --ignored --nocapture`.
- `architecture`, `cqrs` y `cargo test --workspace` en el mismo job; falla si un contract test no pasa.
- No usa testcontainers ni necesita clientes instalados en el runner.

### `e2e.yml` (PR que toca `ui/` o `app/`)
- Instala Rust, `wasm32-unknown-unknown`, Trunk y WebDriver (Chromium/WebKit).
- `cargo test --manifest-path e2e/Cargo.toml` (`thirtyfour` + auditoría a11y).
- Publica el informe si falla.

### `release.yml` (tag `v*.*.*`)
- `cargo tauri build --target <triple>`:
  - macOS arm64 y x64 (`.dmg`)
  - Windows x64 (`.msi`/`.exe`)
  - Linux x64 (`.AppImage`, `.deb`)
- Ejecuta `arka-db --smoke-ui` en cada plataforma; si falla, no hay borrador.
- Renombra a `Arka-DB-<versión>-<so>-<arch>.<ext>`.
- Genera `SHA256SUMS` y sube a un **draft release**.
- Sin certificados, el resultado no está firmado; se documenta.
- Firma/notarización y auto-update firmado a partir de 1.0.

### `installer-smoke.yml` (al publicar o manual)
- Descarga los instaladores publicados, los instala como usuario (NSIS silencioso, DMG, `.deb`), arranca en modo
  smoke (`ARKA_DB_SMOKE_DIR`): abre el mapa, conecta a un PostgreSQL/Redis de prueba, ejecuta una consulta, cancela,
  captura pantallas y falla si algo no cuadra.

### Otros
- Dependabot semanal para `cargo` (motor y UI) y GitHub Actions.
- CodeQL para Rust.
- `cargo deny` y `cargo audit` como gates; no hay toolchain Node.

## Versionado
- SemVer + Conventional Commits.
- La versión vive en `[workspace.package]` del `Cargo.toml` raíz (Tauri la lee de ahí).
- `CHANGELOG.md` siguiendo *Keep a Changelog*.
- `v0.x` hasta 1.0; cambios incompatibles documentados.

## Checklist de release
- [ ] `main` y `develop` en verde.
- [ ] `CHANGELOG.md` actualizado y versión bumpeada.
- [ ] `README.md` y SDD sincronizados.
- [ ] `cargo deny` y `cargo audit` limpios.
- [ ] Instaladores generados en los 3 SO y smoke test OK.
- [ ] `THIRD_PARTY_NOTICES.md` actualizado si hubo reutilización.
- [ ] Notas de release con cambios, breaking changes y agradecimientos.
- [ ] Tag firmado (`git tag -s vX.Y.Z`).
- [ ] **No publicar ni hacer push de una release sin confirmación explícita del usuario.**

## Puesta en marcha en GitHub (cuando se decida publicar)
Un script idempotente (por defecto simula; `--apply` ejecuta) debe:
1. `gh repo create` (público) y push de `main` y `develop`.
2. Sincronizar labels y milestones.
3. Crear las issues del backlog referenciando `F-XX`.
4. Aplicar la protección de `main` y `develop`.
5. Activar *auto-delete head branches*, Discussions y topics.

> `main` exige 1 aprobación; `enforce_admins` desactivado para que el mantenedor único pueda fusionar sus releases.
> Endurecer cuando haya más mantenedores.

## Entornos
- **Local**: `cargo tauri dev`, Docker para integración, SQLite de datos local.
- **CI**: runners efímeros; sin secretos de producción; contenedores de prueba.
- **Release**: artefactos firmados cuando exista certificado; checksums siempre.
