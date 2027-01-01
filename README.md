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

<img src="docs/screenshots/server-map.png" alt="Pantalla de inicio como carta celeste: cada servidor es una constelación con sus bases de datos" />

</div>

> [!NOTE]
> Arka DB está **en desarrollo**. La versión 0.8.0 corrige transacciones, sesiones, datos y copias en todos los motores,
> y acelera las consultas cortas. La 0.7.0 estrenó el rediseño **«Atlas estelar»**: inicio como carta
> celeste, ERD en canvas, panel SQL acoplable al lado, maximizado al centro o en ventana, tema oscuro «carta nocturna»
> y claro «carta diurna». Incluye además editor SQL con streaming, edición de datos, DDL/diff/migraciones,
> salud/optimizador, dumps, Redis, historial, IA inline, paleta de comandos, onboarding de primera ejecución e i18n
> ES/EN; algunos formularios profundos siguen en español. Los instaladores de la
> [página de releases](https://github.com/josAlba/Arka-db/releases) no están firmados.
>
> Las capturas son de la interfaz real en modo demo (`trunk serve --features demo`), con datos de ejemplo.

## Características

### Todo de un vistazo

La pantalla de inicio es una **carta celeste**: cada servidor es una constelación con su estado, latencia, entorno,
logo oficial del motor y sus bases de datos como astros, sin líneas entre servidores. El tamaño de cada astro indica
cuántos objetos tiene; las conexiones caídas quedan en niebla con un botón para reintentar. Pulsa una base para abrir
su ERD; con el teclado, las flechas mueven entre astros, `Tab` salta de servidor e `Intro` entra.

La **columna izquierda** agrupa las conexiones por entorno, con favoritos y acciones por fila (editar, duplicar,
copias, borrar con confirmación). Se oculta y muestra con un botón o `Ctrl/⌘ B` sin perder selección, scroll ni
nodos expandidos. El tema claro «carta diurna» se elige en Configuración:

<img src="docs/screenshots/server-map-light.png" alt="Pantalla de inicio con el tema claro «carta diurna»" />

### Esquema como grafo

Pulsa una base y entra en ella: tablas y relaciones con cardinalidad `1:1`, `1:N` y `N:M` siempre sobre su arista. La
tabla elegida se marca con una retícula naranja intensa, sus relacionadas en naranja suave y el resto en gris. La
columna de tablas indica la cardinalidad de cada relacionada y el árbol de la izquierda se despliega a la vez. El
grafo se dibuja en canvas para miles de tablas, con disposición en carta, rejilla o radial, modo «aislar» y
exportación.

<img src="docs/screenshots/schema-graph.png" alt="Grafo de tablas con la tabla orders seleccionada y sus relaciones resaltadas" />

### Consultas con streaming

Escribe SQL sobre la base abierta y ejecútalo con `Ctrl/⌘ + Intro`. Las filas llegan por lotes sin esperar al final,
puedes cancelar una consulta larga y la conexión sigue usable. El editor resalta por dialecto, autocompleta desde el
catálogo, ejecuta solo la selección, muestra una línea de tiempo por fases y colorea cada sentencia hasta saber cuál
falló. Las sentencias destructivas piden confirmación firmada.

<img src="docs/screenshots/query.png" alt="Panel SQL maximizado al centro con la consulta arriba y 200 filas de resultados debajo" />

### Primera ejecución

La primera vez que abres la app, un wizard de bienvenida te guía por **Perfil → Apariencia → IA opcional → Primera
conexión** y termina con un resumen. Cada paso se puede saltar (`Saltar`, `Saltar todo`), el paso de IA no hace
ninguna llamada si lo saltas y la marca se guarda: **no vuelve a aparecer**. En Ajustes › General puedes volver a
mostrarlo.

<img src="docs/screenshots/onboarding.png" alt="Wizard de primeros pasos con Perfil, Apariencia, IA opcional y Primera conexión" />

### Ubicación de la consulta

El panel SQL puede acoplarse a la **derecha** (por defecto), **arriba**, **maximizarse al centro** con los resultados
debajo o abrirse en una **ventana independiente** desde los iconos de su cabecera. Cambiar de sitio conserva SQL,
resultados, selección y línea de tiempo; la ventana usa el mismo bus CQRS y se enfoca si ya está abierta. Las columnas
izquierda y derecha se redimensionan y recuerdan su ancho.

### Salud, consultas y optimización

El panel **Salud** muestra conexiones, tamaño, actividad, bloqueos, caché y sparklines de los últimos minutos; el de
**Consultas** lista las más recientes, lentas, frecuentes o con más filas (con SQL redactado). **Optimizar** aplica
reglas locales con evidencia (tablas sin PK, `SELECT *`, consultas repetidas/lentas, índices candidatos/sin uso) y
propone SQL sin ejecutarlo.

### Datos y esquema

- **Datos**: abre una tabla desde el ERD, pagina/ordena y edita celdas por tipo. Los cambios se agrupan por PK y se
  aplican en una transacción; sin PK o en solo lectura la tabla queda de consulta.
- **DDL**: copia el `CREATE TABLE` del dialecto o ábrelo en el editor.
- **Diff y migraciones**: compara dos conexiones/bases/esquemas, revisa cambios por riesgo (`safe/warning/breaking`),
  genera un plan `up/down` y aplícalo con token firmado y confirmación tipada en producción. Los pasos manuales
  bloquean el plan.

### Copias de seguridad

Crea un dump (base/esquema/tablas; esquema, datos o ambos) y restáuralo con confirmación tipada. PostgreSQL/MySQL usan
los binarios oficiales sin poner secretos en la línea de comandos; SQLite usa su API nativa. Hay checksum, historial y
errores honestos si falta la herramienta.

### Redis, historial e IA

- **Redis**: `SCAN` paginado, inspector de string/hash/list/set/zset/stream y consola con guardias.
- **Historial**: cada ejecución queda con SQL redactado, duración, filas y estado; guarda consultas y consulta la
  auditoría.
- **IA inline**: pide un cambio en lenguaje natural, revisa el diff y aplica al editor. Nunca ejecuta.

<img src="docs/screenshots/history.png" alt="Historial de consultas con SQL redactado y consultas guardadas" />

### Ajustes y paleta

Tema oscuro/claro/sistema, densidad, movimiento reducido, idioma, fuente, límite de filas y timeout. `Ctrl/⌘ K` abre
la paleta de comandos con acciones reales y búsqueda difusa.

### Conexiones en cuatro pasos

Motor, datos de conexión, aspecto y prueba. Catálogo de 25 motores (6 disponibles/beta) con las capacidades de cada
uno, TLS, túnel SSH (agente, clave o contraseña), contraseñas en el llavero, color/icono, entornos
`development`/`test`/`staging`/`production` con etiqueta personalizada y modo solo lectura configurable. Al editar
una conexión, los secretos que no reescribes se conservan.

<img src="docs/screenshots/new-connection.png" alt="Asistente de nueva conexión en el paso de elegir motor, con PostgreSQL seleccionado y sus capacidades" />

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
| `Ctrl/⌘ Intro` | Ejecutar la selección o la consulta completa |
| `Ctrl/⌘ Mayús + Intro` | Ejecutar todo el editor |
| `Ctrl/⌘ Espacio` | Abrir el autocompletado |
| `Esc` | Cerrar el popup, cancelar o volver al mapa |

## Motores

| Motor | Estado | Autenticación y transporte |
|---|---|---|
| PostgreSQL | ✅ Disponible | Contraseña · TLS · túnel SSH |
| MySQL | ✅ Disponible | Contraseña · TLS · túnel SSH |
| MariaDB | ✅ Disponible | Contraseña · TLS · túnel SSH |
| SQLite | ✅ Disponible | Archivo local |
| Redis | ✅ Disponible | `AUTH` · TLS · túnel SSH |
| InfluxDB 2 | 🧪 Beta · solo catálogo | Token · lista los buckets; sin consultas ni edición de datos |
| SQL Server | ⏳ Previsto | v1.x |
| MongoDB | ⏳ Previsto | v1.x |
| CockroachDB, TimescaleDB, YugabyteDB, Redshift, Greenplum, QuestDB, TiDB, OceanBase, SingleStore, PlanetScale, DuckDB, ClickHouse, Cassandra/Scylla, Couchbase, Elasticsearch, Neo4j | 📋 Planificado | Catálogo visual; sin adaptador todavía |

El catálogo muestra **25 motores** y solo permite conectar a los que tienen adaptador probado (6 disponibles/beta). No
se anuncian como disponibles los planificados.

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
- **Caja de IA en el editor:** pide «añade un filtro por fecha», revisa el diff y aplica al editor; nunca ejecuta.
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
| Mapa de inicio y árbol de conexiones | ✅ Logos oficiales, grupos, favoritos, entornos, solo lectura y columna ocultable |
| Grafo de tablas | ✅ Canvas para miles de tablas, carta/rejilla/radial, aislar, teclado y exportación |
| Conexiones | ✅ Crear, editar, duplicar, borrar, grupos, favoritos y desbloqueo |
| Asistente IA | 🟡 OpenRouter + IA inline con diff; faltan streaming y otros proveedores |
| Editor SQL y resultados | ✅ Resaltado, autocompletado, selección, timeline, estados, grid y exportación |
| Salud, consultas y optimizador | ✅ PG/MySQL/MariaDB/SQLite/Redis; IA del optimizador pendiente |
| Dumps y restauración | ✅ PG/MySQL/MariaDB/SQLite; UI con jobs e historial |
| Redis | ✅ SCAN, inspector y consola |
| Historial, guardadas y auditoría | ✅ Local SQLite |
| Catálogo de motores | 🟡 25 motores; 6 con adaptador |
| Edición de datos | ✅ Grid, edición por PK y borrado; faltan INSERT/duplicar |
| DDL, diff y migraciones | ✅ DDL, comparación, plan y apply con token; faltan índices/rutinas |
| Ajustes, paleta e i18n | 🟡 Tema oscuro/claro, densidad, idioma, paleta y onboarding; i18n profundo parcial |
| Ubicación de consulta y ventana | ✅ Derecha, arriba, centro maximizado o ventana independiente |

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

**Arka DB** is a local, visual database manager written in Rust. The home screen is a star chart that shows every
server and its databases; opening one reveals a canvas ER graph of its tables. It connects to PostgreSQL, MySQL, MariaDB, SQLite, Redis
and InfluxDB (beta, bucket catalog only: no queries yet), with TLS and SSH tunnels. It has a SQL editor with dialect highlighting, autocomplete, selection
execution, streaming results, cancellation, per-statement status and a phase timeline; health/query inspection;
rule-based optimization; dumps/restore; Redis keyspace and console; history/audit; and an opt-in AI assistant that can
rewrite SQL with a diff. It also has data editing, DDL/schema diff/migrations, settings with light theme, a command
palette, a first-run onboarding wizard, official engine logos, a collapsible sidebar, dark and light themes, and a
query panel that can dock right/top, maximize to the centre or open in its own window; installers are unsigned.

## Licencia

[GPL-3.0](LICENSE). El código Apache-2.0 que se incorpore conserva sus avisos; ver
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Arka DB no usa DBeaver PRO ni marcas o logos de terceros.
