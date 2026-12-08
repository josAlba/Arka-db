<div align="center">

<img src="docs/brand/logo.png" width="140" alt="Logo de Arka DB" />

# Arka DB

**El gestor de bases de datos que se ve.**

Tus servidores en un mapa, tus tablas en un grafo.<br />
Una app de escritorio local, escrita en Rust.

[![CI](https://github.com/josAlba/Arka-db/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/josAlba/Arka-db/actions/workflows/ci.yml)
[![Licencia](https://img.shields.io/badge/licencia-GPL--3.0-blue)](LICENSE)
[![Tauri](https://img.shields.io/badge/Tauri%202-Rust-orange?logo=rust)](https://tauri.app)
[![Leptos](https://img.shields.io/badge/Leptos-WASM-ef3939)](https://leptos.dev)
[![Estado](https://img.shields.io/badge/estado-en%20desarrollo-informational)](#estado-del-proyecto)

[Características](#características) · [Motores](#motores) · [Primeros pasos](#primeros-pasos) ·
[Asistente IA](#asistente-ia) · [Arquitectura](#arquitectura) · [English](#english)

<br />

<img src="docs/screenshots/server-map.png" alt="Pantalla de inicio con una tarjeta animada por servidor y sus bases de datos" />

</div>

> [!NOTE]
> Arka DB está **en desarrollo**. Hoy sirve para conectarse, explorar la estructura y ejecutar consultas SQL con
> resultados en streaming. La edición de datos, DDL y migraciones todavía no existen. Los instaladores de la
> [página de releases](https://github.com/josAlba/Arka-db/releases) no están firmados.
>
> Las capturas son de la interfaz real con datos de ejemplo.

## Características

### Todo de un vistazo

La pantalla de inicio muestra cada servidor con su estado, latencia y bases de datos, sin líneas entre ellos. A
partir de cinco conexiones las tarjetas se compactan para que sigan cabiendo.

<img src="docs/screenshots/server-map-many.png" alt="Pantalla de inicio con diez conexiones en tarjetas compactas" />

### Esquema como grafo

Pulsa una base y entra en ella: tablas y relaciones con cardinalidad `1:1`, `1:N` y `N:M`. La tabla elegida se pinta
en naranja intenso, sus relacionadas en naranja suave y el resto en gris. La columna izquierda la despliega a la vez.

<img src="docs/screenshots/schema-graph.png" alt="Grafo de tablas con la tabla orders seleccionada y sus relaciones resaltadas" />

### Consultas con streaming

Escribe SQL sobre la base abierta y ejecútalo con `Ctrl/⌘ + Intro`. Las filas llegan por lotes sin esperar al final,
puedes cancelar una consulta larga y la conexión sigue usable. Las sentencias destructivas piden confirmación.

### Conexiones en cuatro pasos

Motor, datos de conexión, aspecto y prueba. Con TLS, túnel SSH, contraseña guardada en el llavero del sistema y un
color e icono propios para reconocer cada conexión.

<img src="docs/screenshots/new-connection.png" alt="Asistente de nueva conexión en el paso de elegir motor" />

### Siempre a mano

| | |
|---|---|
| **Búsqueda global** | Salta a cualquier conexión, base o tabla |
| **Avisos** | Las conexiones que no responden, con el motivo |
| **Perfil** | Nombre local y avatar de Gravatar opcional |
| **Árbol de conexiones** | Entorno → conexión → bases → tablas → columnas |

| Atajo | Acción |
|---|---|
| `Ctrl/⌘ K` | Buscar |
| `Ctrl/⌘ I` | Abrir o cerrar el asistente |
| `Ctrl/⌘ Intro` | Ejecutar la consulta (en el editor) o enviar al asistente |
| `Esc` | Quitar la selección o volver al mapa |

## Motores

| Motor | Estado | Autenticación y transporte |
|---|---|---|
| PostgreSQL | ✅ Disponible | Contraseña · TLS · túnel SSH |
| MySQL | ✅ Disponible | Contraseña · TLS · túnel SSH |
| MariaDB | ✅ Disponible | Contraseña · TLS · túnel SSH |
| SQLite | ✅ Disponible | Archivo local |
| Redis | ✅ Disponible | `AUTH` · TLS · túnel SSH |
| InfluxDB 2 | ✅ Disponible | Token (lista los buckets) |
| SQL Server | ⏳ Previsto | v1.x |
| MongoDB | ⏳ Previsto | v1.x |

## Primeros pasos

### Instalar

Descarga el instalador de tu sistema desde [releases](https://github.com/josAlba/Arka-db/releases) (Linux, Windows y
macOS). No están firmados, así que el sistema pedirá confirmación al abrirlos; comprueba la descarga con
`SHA256SUMS`.

### Requisitos

- Rust estable 1.89 o superior.
- El objetivo `wasm32-unknown-unknown` y [Trunk](https://trunkrs.dev). No hace falta Node.
- Un cliente `ssh` si vas a usar túneles.
- En Linux, las bibliotecas de WebKitGTK:

```bash
sudo apt-get install build-essential libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev
```

### Ejecutar desde el código

```bash
git clone https://github.com/josAlba/Arka-db.git
```

```bash
rustup target add wasm32-unknown-unknown
```

```bash
cargo install trunk --locked
```

En una terminal, desde la raíz del proyecto, la interfaz:

```bash
cd ui && trunk serve
```

En otra, la aplicación:

```bash
cargo run -p arka-db-app
```

El pie de la ventana debe mostrar «Motor conectado».

## Asistente IA

Es **opcional** y no hace ninguna llamada hasta que lo configuras en **Configuración → Asistente IA** con tu clave de
[OpenRouter](https://openrouter.ai) y un modelo.

<img src="docs/screenshots/assistant.png" alt="Asistente IA proponiendo una consulta SQL junto al grafo de tablas" />

- **Qué se envía:** tu mensaje, la conversación y los nombres, tipos y claves de las tablas de la base abierta. Puedes
  verlo antes de enviar.
- **Qué no se envía:** filas, valores por defecto, contraseñas de conexión ni direcciones de tus servidores.
- **Propone, no ejecuta:** las respuestas son sugerencias que tú revisas.
- El círculo del cuadro de texto estima cuánto contexto del modelo estás usando.

OpenRouter reenvía la petición al proveedor del modelo elegido y puede cobrarte por ella. Todavía no hay streaming ni
otros proveedores.

## Seguridad y privacidad

- Las contraseñas, frases de paso y claves de API se guardan en el **llavero del sistema**.
- Las conexiones de producción se abren en **solo lectura** y el motor lo impone; el desbloqueo es por sesión y exige
  confirmación tipada.
- El SQL destructivo se previsualiza y exige un token firmado ligado a la conexión y al SQL exacto.
- **Sin telemetría.** Gravatar solo se consulta si escribes tu correo en el perfil.

Detalle en [seguridad y credenciales](docs/sdd/07-seguridad-y-credenciales.md).

## Arquitectura

**Tauri 2 + Rust + Leptos**, con DDD, CQRS, SOLID, arquitectura hexagonal y TDD. La interfaz es Rust compilado a
WASM y habla con el motor por un contrato IPC tipado. Sin JVM, JDBC, Node ni TypeScript.

```mermaid
flowchart LR
  UI["UI · Leptos (WASM)"] -->|IPC tipado| APP["app · Tauri"]
  APP --> BUS["Bus CQRS"]
  BUS --> CORE["core · dominio y aplicación"]
  CORE --> PORTS["puertos"]
  PORTS -.-> INFRA["infra · SQLite local, llavero, OpenRouter"]
  PORTS -.-> ENG["engines · drivers y túnel SSH"]
```

## Estado del proyecto

| Área | Estado |
|---|---|
| Fundaciones: workspace, contrato IPC, bus CQRS y CI | ✅ |
| Mapa de inicio y árbol de conexiones | 🟡 En curso |
| Grafo de tablas | 🟡 Faltan filtros, layouts y exportación |
| Conexiones | 🟡 Editar, borrar, duplicar, grupos y favoritos; faltan import/export y pestañas |
| Asistente IA | 🟡 Faltan streaming y otros proveedores |
| Editor SQL y resultados | 🟡 Resaltado, autocompletado, selección y streaming/cancelación; faltan historial, planes, multi-result set y exportación |
| Edición de datos, DDL y migraciones | ⏳ Previsto |
| Dumps y restauración | ⏳ Previsto (F-18) |
| Catálogo ampliado de motores | ⏳ Previsto (F-19) |

El plan por versiones está en el [roadmap](docs/sdd/10-roadmap.md).

## Documentación

| Documento | Contenido |
|---|---|
| [SDD](docs/sdd/README.md) | Fuente de verdad: visión, especificación, arquitectura, dominio, UX y testing |
| [Constitución](docs/sdd/00-constitucion.md) | Reglas obligatorias del proyecto |
| [ADRs](docs/adr/) | Decisiones de arquitectura |
| [Marca](docs/brand/README.md) | Logo, paleta, tipografía y movimiento |
| [AGENTS.md](AGENTS.md) | Guía operativa para agentes y personas |

## Contribuir

1. Lee [`AGENTS.md`](AGENTS.md) y el [SDD](docs/sdd/README.md).
2. Toda funcionalidad entra por una especificación `F-XX` con criterios de aceptación; las decisiones técnicas, por un
   ADR.
3. TDD: test en rojo, en verde y refactor.
4. Antes de abrir un PR:

```bash
cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

```bash
cd ui && cargo fmt --check && cargo clippy --target wasm32-unknown-unknown -- -D warnings && cargo test --lib && trunk build --release
```

## English

**Arka DB** is a local, visual database manager written in Rust. The home screen shows every server and its
databases; opening one reveals an ER graph of its tables. It connects to PostgreSQL, MySQL, MariaDB, SQLite, Redis
and InfluxDB, with TLS and SSH tunnels, and offers an opt-in AI assistant that only sees your schema. Work in
progress: it has a SQL editor with streaming results and cancellation, while data editing, DDL and migrations are
still pending; installers are unsigned.

## Licencia

[GPL-3.0](LICENSE). El código Apache-2.0 que se incorpore conserva sus avisos; ver
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Arka DB no usa DBeaver PRO ni marcas o logos de terceros.
