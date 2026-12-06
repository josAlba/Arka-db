<div align="center">

<img src="docs/brand/logo.svg" width="112" alt="Arka DB" />

# Arka DB

**El gestor de bases de datos que se ve.**
Mapa de servidores, grafo de relaciones, SQL y datos en una app local, rápida y visual. Escrito en Rust.

[![Licencia](https://img.shields.io/badge/licencia-GPL--3.0-blue)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-Tauri%202-orange?logo=rust)](https://tauri.app)
[![React](https://img.shields.io/badge/React-19-61dafb?logo=react&logoColor=white)](https://react.dev)
[![Estado](https://img.shields.io/badge/estado-definici%C3%B3n%20(SDD)-informational)](#estado)

</div>

> **Estado: definición.** Este repositorio contiene el SDD, la marca y los agentes. Todavía **no hay código de
> producción**. La implementación empieza cuando la spec y los ADRs estén aprobados.

## Qué es

Arka DB es un gestor de bases de datos de escritorio con la calma visual de Arka y la profundidad de DBeaver o
DataGrip, pero sin JVM ni menús interminables.

- **Inicio = mapa vivo**: al abrir, ves todos tus servidores y bases de datos en un lienzo central, **sin líneas ni
  aristas**, con su estado, latencia, consultas activas y avisos. La **columna izquierda** tiene todos los servidores.
- **Esquema = grafo ER**: al entrar en una base de datos, ves sus tablas y relaciones. La **columna izquierda** lista
  todas las tablas; al seleccionar una, la seleccionada se pinta en **naranja intenso**, las relacionadas en
  **naranja suave**, el resto en **gris**, y las aristas muestran la cardinalidad (`1:1`, `1:N`, `N:M`).
- **Consultas**: Monaco, autocompletado desde el catálogo, ejecución con streaming, cancelación y plan visual.
- **Datos**: grid virtualizado, filtros, edición con transacción, vista previa del SQL y concurrencia optimista.
- **Esquema**: DDL, comparación, migraciones con impacto y aplicación segura.
- **Redis**: keyspace con `SCAN`, inspector de claves, TTL, memoria y mapa de namespaces.
- **Seguridad**: credenciales en el llavero, producción en solo lectura, guardia de SQL destructivo y auditoría.
- **IA opcional**: OpenRouter, Anthropic, OpenAI u Ollama; sugiere, nunca ejecuta.

## Capturas

Todavía no hay capturas de producto: estamos en fase de definición. El mapa y el ERD están especificados en
[`docs/sdd/05-ux-ui.md`](docs/sdd/05-ux-ui.md) con diagramas ASCII.

## Motores

| Motor | v1 | Notas |
|---|---|---|
| PostgreSQL | ✅ | `pg_catalog`, `EXPLAIN` JSON, cancelación |
| MySQL | ✅ | `information_schema`, `EXPLAIN` JSON |
| MariaDB | ✅ | Compatible con MySQL, dialecto propio |
| SQLite | ✅ | `PRAGMA`, `EXPLAIN QUERY PLAN`, archivo local |
| Redis | ✅ | `SCAN`, TTL, memoria, consola |
| SQL Server | 🚧 v1.x | `tiberius` |
| MongoDB | 🚧 v1.x | `mongodb` |

## Arquitectura

**Tauri 2 + Rust + React 19**. El motor es Rust puro con **DDD + CQRS + SOLID + Hexagonal + TDD**; la UI es un cliente
tipado sobre IPC. Nada de JVM ni JDBC.

```mermaid
flowchart LR
  UI["UI · React 19"] -->|IPC tipado| APP["app · Tauri"]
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

## Desarrollo (cuando exista el scaffold)

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p arka-db-core --test architecture   # bloqueante
cargo test -p arka-db-core --test cqrs           # bloqueante
cd ui && pnpm install && pnpm lint && pnpm typecheck && pnpm test
pnpm tauri dev
```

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
