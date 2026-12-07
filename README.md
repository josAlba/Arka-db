<div align="center">

<img src="docs/brand/logo.png" width="120" alt="Arka DB" />

# Arka DB

**El gestor de bases de datos que se ve.**
Mapa de servidores, grafo de relaciones, SQL y datos en una app local, rápida y visual. Escrito en Rust.

[![Licencia](https://img.shields.io/badge/licencia-GPL--3.0-blue)](LICENSE)
[![CI](https://github.com/josAlba/Arka-db/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/josAlba/Arka-db/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-Tauri%202-orange?logo=rust)](https://tauri.app)
[![Leptos](https://img.shields.io/badge/Leptos-Rust%20%2F%20WASM-ef3939)](https://leptos.dev)
[![Estado](https://img.shields.io/badge/estado-fundaciones%20%C2%B7%20MVP%200.1-informational)](#estado)

</div>

> **Estado: fundaciones (0.0.x) · MVP 0.1.0 en construcción.** El workspace Rust, el contrato IPC, el bus CQRS, la
> ventana Tauri y los adaptadores de catálogo SQLite, MySQL/MariaDB y Redis ya compilan. La siguiente rebanada conecta
> el wizard y la UI con esos adaptadores de extremo a extremo.

## Qué es

Arka DB es un gestor de bases de datos de escritorio con la calma visual de Arka y la profundidad de DBeaver o
DataGrip, pero sin JVM ni menús interminables.

- **Inicio = mapa vivo**: al abrir, ves todos tus servidores y bases de datos en un lienzo central, **sin líneas ni
  aristas**, con su estado, latencia, consultas activas y avisos. La **columna izquierda** tiene todos los servidores.
- **Esquema = grafo ER**: al entrar en una base de datos, ves sus tablas y relaciones. La **columna izquierda** lista
  todas las tablas; al seleccionar una, la seleccionada se pinta en **naranja intenso**, las relacionadas en
  **naranja suave**, el resto en **gris**, y las aristas muestran la cardinalidad (`1:1`, `1:N`, `N:M`).
- **Consultas**: editor SQL en Rust con resaltado (`syntect`), autocompletado desde el catálogo, ejecución con
  streaming, cancelación y plan visual.
- **Datos**: grid virtualizado, filtros, edición con transacción, vista previa del SQL y concurrencia optimista.
- **Esquema**: DDL, comparación, migraciones con impacto y aplicación segura.
- **Redis**: keyspace con `SCAN`, inspector de claves, TTL, memoria y mapa de namespaces.
- **Seguridad**: credenciales en el llavero, producción en solo lectura, guardia de SQL destructivo y auditoría.
- **IA opcional**: OpenRouter, Anthropic, OpenAI u Ollama; sugiere, nunca ejecuta.

## Estado

| Pieza | Estado |
|---|---|
| **Oleada 0 · fundaciones** | ✅ Workspace Cargo, contrato IPC, shared kernel, bus CQRS, tests `architecture`/`cqrs`, CI y shell Tauri + Leptos |
| **Mapa de inicio (F-03)** | 🟡 Árbol de conexiones, bases animadas sin aristas y zoom al grafo |
| **Grafo de tablas (F-04)** | 🟡 Relaciones con cardinalidad, foco de selección, pan y zoom; faltan filtros, layouts y exportación |
| **Conexiones (F-01)** | 🟡 Wizard por pasos, llavero, TLS y túnel SSH; faltan editar, borrar, grupos y favoritos |
| **Barra superior** | 🟡 Búsqueda de conexiones, bases y tablas, avisos, perfil con Gravatar y configuración |
| **Asistente IA (SDD 11)** | 🟡 Opcional, con OpenRouter y círculo de contexto; faltan streaming y otros proveedores |
| **SQL Server y MongoDB** | ⏳ v1.x |

## Capturas

![Mapa de inicio: bases agrupadas por servidor, sin aristas](docs/screenshots/server-map.png)

![Grafo de tablas con la tabla seleccionada en naranja y expandida en la columna](docs/screenshots/schema-graph.png)

![Nueva conexión por pasos, con color e icono](docs/screenshots/new-connection.png)

![Asistente IA junto al grafo, con el contexto del esquema y el círculo de uso](docs/screenshots/assistant.png)

Capturas de la interfaz real con datos de ejemplo. El diseño está especificado en
[`docs/sdd/05-ux-ui.md`](docs/sdd/05-ux-ui.md).

## Motores

| Motor | Estado | Notas |
|---|---|---|
| PostgreSQL | ✅ conecta | Contraseña, TLS, túnel SSH |
| MySQL | ✅ conecta | Contraseña, TLS, túnel SSH |
| MariaDB | ✅ conecta | Contraseña, TLS, túnel SSH |
| SQLite | ✅ conecta | Archivo local |
| Redis | ✅ conecta | `AUTH`, TLS, túnel SSH |
| InfluxDB 2 | ✅ conecta | Token; lista buckets |
| SQL Server | 🚧 v1.x | `tiberius` |
| MongoDB | 🚧 v1.x | `mongodb` |

## Arquitectura

**Tauri 2 + Rust + Leptos**. El motor es Rust puro con **DDD + CQRS + SOLID + Hexagonal + TDD**; la UI es Rust
compilado a WASM con **Leptos CSR + Trunk**, un cliente tipado sobre IPC. Nada de JVM, JDBC, Node ni TypeScript.

```mermaid
flowchart LR
  UI["UI · Leptos (Rust/WASM)"] -->|IPC tipado| APP["app · Tauri"]
  APP --> BUS["Bus CQRS"]
  BUS --> CORE["core · dominio + aplicación"]
  CORE --> PORTS["puertos (traits)"]
  PORTS -.-> INFRA["infra · SQLite, llavero, SSH/TLS"]
  PORTS -.-> ENG["engines · drivers Rust"]
```

- **Inicio**: mapa de servidores/bases, sin aristas, columna izquierda de servidores.
- **Esquema**: grafo ER con columna de tablas, selección naranja/gris y cardinalidades.
- **Reglas obligatorias**: [`docs/sdd/00-constitucion.md`](docs/sdd/00-constitucion.md) y
  [`docs/adr/0003`](docs/adr/0003-cqrs-ddd-solid-obligatorios.md). Un PR que las viole se rechaza.

## Documentación

| Documento | Contenido |
|---|---|
| [SDD](docs/sdd/README.md) | Fuente de verdad: visión, spec, arquitectura, dominio, UX, testing, roadmap |
| [Especificación funcional](docs/sdd/02-especificacion-funcional.md) | Features `F-XX` con Gherkin |
| [Auditoría DBeaver/CloudBeaver](docs/research/dbeaver-audit.md) | Qué se puede reutilizar y con qué licencia |
| [Marca](docs/brand/README.md) | Logo, paleta, tipografía y movimiento |
| [ADRs](docs/adr/) | Decisiones de arquitectura |
| [AGENTS.md](AGENTS.md) | Guía operativa para agentes y personas |
| [Agentes](.opencode/agents/) | 10 agentes especializados |

## Reutilización y licencias

- El proyecto es **GPL-3.0**.
- Se puede incorporar código **Apache-2.0** (compatible con GPLv3) manteniendo avisos, cabeceras y `NOTICE`.
- DBeaver CE y CloudBeaver son Apache-2.0: se usan como **referencia** y se portan **datos de dialecto** con
  atribución. **No** se usa DBeaver PRO, ni sus marcas/logos, ni su arquitectura Java/OSGi/JDBC.
- Detalle en [la auditoría](docs/research/dbeaver-audit.md) y [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Desarrollo

Requisitos: Rust stable (1.85+), `wasm32-unknown-unknown`, Trunk y, en Linux, WebKitGTK 4.1. No hace falta Node.

```bash
# Motor
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p arka-db-core --test architecture   # bloqueante
cargo test -p arka-db-core --test cqrs           # bloqueante
cargo build -p arka-db-app

# UI (Rust/WASM)
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
cd ui
cargo fmt
cargo clippy --target wasm32-unknown-unknown --all-targets -- -D warnings
cargo test --lib
trunk build --release
```

Para abrir la app en desarrollo, arranca Trunk y el binario en dos terminales:

```bash
cd ui && trunk serve        # http://localhost:1420
cargo run -p arka-db-app    # ventana Tauri
```

El pie debe mostrar «Motor conectado · contrato 0.1.0». Sin Tauri, `trunk serve` abre una vista de navegador con el
estado «sin motor Tauri».

## Contribuir

1. Lee [`AGENTS.md`](AGENTS.md) y [`docs/sdd/README.md`](docs/sdd/README.md).
2. Toda feature entra por la spec `F-XX` con criterios de aceptación.
3. Si hay una decisión técnica, se crea un ADR.
4. TDD: test rojo → verde → refactor.
5. **No se hace push ni release sin confirmación del mantenedor.**

## English

**Arka DB** is a local, visual, Rust-powered database manager. Its home screen is a **server/database map without
edges** plus a **left column with every server**. Opening a database shows an **ER graph with a table column**;
selecting a table paints it **orange**, its direct neighbours **light orange**, everything else **grey**, and labels
relationships with `1:1`, `1:N` and `N:M`. Spec-first, DDD/CQRS/SOLID/TDD, GPL-3.0. See the [SDD](docs/sdd/README.md).

## Licencia

GPL-3.0. Ver [LICENSE](LICENSE).
