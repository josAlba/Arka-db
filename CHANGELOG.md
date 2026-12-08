# Changelog

Todos los cambios relevantes de Arka DB se documentan aquí. Formato basado en
[Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y versionado [SemVer](https://semver.org/lang/es/).

> **En desarrollo.** `v0.1.0` se etiquetó pero no llegó a publicarse. El changelog registra la documentación, las
> decisiones y el código que ya compila y pasa CI.

## [Unreleased]

### Added
- El CI y la release abren la ventana de la app (`--smoke-ui`) y fallan si la interfaz no carga.
- Ejecución SQL real con streaming de filas y cancelación en PostgreSQL, MySQL/MariaDB y SQLite
  (`query.execute`, `query.started`, `query.rows`, `query.finished`, `query.failed`).
- Editor SQL y grid de resultados en la UI con `Ctrl/⌘ + Intro`, botón Cancelar, barra de estado y
  confirmación explícita de SQL destructivo.
- Editor con resaltado por dialecto, selector de lenguaje según el motor de la conexión, autocompletado
  desde el catálogo y ejecución de solo la selección (`Ctrl/⌘ + Intro`).
- Guardia de solo lectura en el handler y en cada adaptador: producción bloquea escrituras incluso si la UI
  se equivoca.
- Refresco manual del catálogo (`catalog.refresh`) con estado «Actualizando/Actualizado hace X» e invalidación
  automática tras ejecutar DDL.
- Ciclo de vida de conexiones: editar, duplicar y borrar desde el árbol; grupos personalizados, favoritos y
  detalle seguro sin secretos.
- Desbloqueo de escritura por sesión para producción con confirmación tipada del nombre; el perfil sigue bloqueado
  al reiniciar.
- Specs y ADRs para dumps/restauración (F-18, ADR-0012) y catálogo de motores (F-19, ADR-0013).

### Security
- La guardia de solo lectura ya no se puede saltar con `SELECT 1; DELETE`, CTE con escritura ni `EXPLAIN ANALYZE`:
  las sentencias se dividen y clasifican por separado.
- PostgreSQL y MySQL abren la sesión en solo lectura cuando la conexión está bloqueada; el motor rechaza escrituras
  aunque el clasificador falle.
- Confirmación destructiva con `query.preview` y token HMAC ligado a conexión+SQL (5 min); producción exige el nombre
  exacto. Se elimina el booleano falsificable.
- Editar target/entorno/nombre/TLS/SSH revoca el desbloqueo de sesión; `prod` nunca se restaura escribible.
- `cargo deny` bloqueante y dependencias actualizadas (`serde_json`, SQLite 3.54).

### Added
- Exportación de resultados a CSV, JSON, NDJSON y SQL `INSERT`, y del ERD a Mermaid, DBML y SVG, con nombre de archivo por conexión/base/fecha.

- Panel de salud y consultas del motor: conexiones, tamaño, actividad, bloqueos, caché, sparklines y SQL redactado, con «No disponible» honesto y refresco cada 15 s.

- Pestaña Optimizar con reglas locales, evidencia, severidad/confianza y SQL propuesto; la IA se declara como hueco y nunca se ejecuta DDL.
- Correcciones de layout real: toolbar del ERD sin solapes, `fit` con ResizeObserver, timeline plegable con grid visible y mapa sin órbitas ni trazos.

- Dumps y restauración: crear copia (ámbito/contenido/formato), polling de job, checksum, historial y restauración con confirmación tipada; errores `tool-missing` honestos.
- Catálogo de 25 motores con estado/familia/protocolo/capacidades (6 disponibles/beta; el resto planificado, no seleccionable).

- Caja de IA en el editor: reescribe SQL con diff, explicación y avisos; aplicar no ejecuta y se puede deshacer.
- Catálogo visual de motores en el wizard con búsqueda/filtros, capacidades y planned no seleccionables.

### Performance
- Sesiones/pool reutilizables por conexión (PG con gate para cancelación segura, MySQL Pool, SQLite local).
  `Connect` reutilizada ~0 ms; 10k filas en 104–292 ms según motor; cancelación 157–310 ms.
- Workflow de integración con PostgreSQL, MySQL, MariaDB y Redis reales.

## [0.2.2] - 2026-12-08

### Fixed
- La ventana ya no se queda en negro: la política de seguridad impedía a la app instalada cargar su propia interfaz
  (afectaba a la 0.2.0 y la 0.2.1).
- El pie muestra la versión en lugar del código que la genera.

## [0.2.1] - 2026-12-08

### Fixed
- macOS: la app se firma ad-hoc, para que no aparezca como «dañada» tras descargarla (sigue sin notarizar: la primera
  vez hay que permitirla en Ajustes del Sistema › Privacidad y seguridad).
- macOS: el icono respeta el margen y la forma del sistema, sin el borde gris.
- macOS: el `.dmg` ya no incluye `.VolumeIcon.icns`.

## [0.2.0] - 2026-12-07

Primera versión con instaladores. Sirve para conectarse y explorar la estructura de las bases; todavía no hay editor
SQL. Los instaladores no están firmados.

### Fixed
- La app instalada guarda conexiones y ajustes en su carpeta de datos, no en la carpeta desde la que se abre.
- El workflow de release compila la interfaz WASM, usa runners vigentes y publica las sumas de verificación.

### Added
- Tarjetas compactas en el inicio a partir de cinco conexiones; README reescrito con logo y capturas.
- Columna izquierda con el logo, **Inicio** y **Conexiones** (árbol desplegable).
- Barra superior: búsqueda de conexiones, bases y tablas (`Ctrl/⌘ K`), avisos de conexiones que fallan,
  configuración y perfil local con avatar de Gravatar opcional.
- Asistente IA opcional con OpenRouter (`Ctrl/⌘ I`): contexto del esquema visible antes de enviar, círculo de uso,
  redacción de credenciales y clave en el llavero. Propone; nunca ejecuta.
- Mapa de inicio animado con las bases agrupadas por servidor y zoom hacia el grafo de tablas.
- Grafo de tablas con cardinalidad `1:1`, `1:N`, `N:M` y foco de selección.
- Columna izquierda en árbol, con tamaño de tabla en MySQL/MariaDB y PostgreSQL.
- Adaptadores de catálogo PostgreSQL e InfluxDB.
- Wizard de conexión para MySQL, MariaDB, PostgreSQL, SQLite, Redis e InfluxDB, con contraseña en el llavero,
  TLS y túnel SSH; color e icono por conexión.
- Corregidos en MySQL/MariaDB un bloqueo al cerrar el pool y en PostgreSQL las columnas duplicadas.
- Nuevo icono de la aplicación y capturas reales en el README.
- Corregida en MySQL/MariaDB la lectura de claves foráneas y del ordinal de columnas.
- **Fundaciones (oleada 0):** workspace Cargo con `arka-db-contract`, `arka-db-core`, `arka-db-infra`,
  `arka-db-engines` y `arka-db-app`.
- Contrato IPC tipado (`Message`, `CommandMessage`, `QueryMessage`, `DispatchRequest`, `ErrorDto`, `StreamEvent`).
- Shared kernel: `AppResult`/`DomainError`, `Bus` CQRS, `Ctx` con streaming y cancelación, `Clock`, `IdGenerator`,
  `Timestamp`, `Page` y `ValueObject`.
- Dominio inicial de `connections`: `ConnectionId`, `EngineKind`, `Environment` y `ReadOnlyPolicy` con producción
  bloqueada por defecto.
- Adaptadores de infraestructura: `SystemClock` y `UuidIdGenerator`.
- Shell Tauri 2 con IPC `dispatch`, `dispatch_stream` y `cancel`, y consulta de vida `system.ping`.
- UI **Rust/Leptos CSR + Trunk** (WASM) con tokens de marca, columna de servidores, mapa de inicio sin aristas
  (estado vacío), inspector e IPC tipado sin Node ni TypeScript.
- ADR-0010: UI en Rust con Tauri 2 + Leptos; sustituye la capa de UI de ADR-0001.
- Tests bloqueantes `architecture` y `cqrs`, más tests unitarios de dominio, shared kernel e infraestructura.
- Persistencia local de perfiles SQLite e introspección real de SQLite, MySQL, MariaDB y Redis.
- Wiring Tauri del mapa, listado y creación de conexiones SQLite mediante IPC; router de catálogo por motor.
- Workflows de integración Docker, empaquetado Tauri multiplataforma, checksums y releases draft.
- CI en GitHub Actions para Rust (fmt, clippy, test, build) y UI (lint, typecheck, test, build).
- Logo PNG 1024 × 1024 para README y set de iconos Tauri generado desde el SVG de marca.
- SDD completo en `docs/sdd/` (constitución, visión, especificación funcional, arquitectura, dominio, UX, motores,
  seguridad, testing, CI/CD, roadmap e IA).
- Reglas de arquitectura **obligatorias y bloqueantes**: DDD + CQRS + SOLID + Hexagonal (ADR-0003).
- Mapa de inicio **sin aristas** con columna izquierda de todos los servidores (ADR-0004, F-03).
- Grafo ER con columna izquierda de tablas y selección **naranja intenso / naranja suave / gris**, aristas con
  cardinalidad `1:1`, `1:N`, `N:M` (F-04, ADR-0004).
- Marca: logo vectorial, paleta cálida derivada y tokens CSS (`docs/brand/`), ADR-0009.
- Auditoría de reutilización de DBeaver CE / CloudBeaver (Apache-2.0), ADR-0006.
- 10 agentes especializados en `.opencode/agents/` y espejo en `.claude/agents/`.
- Guías `AGENTS.md`, `CLAUDE.md`, plantilla de PR y `THIRD_PARTY_NOTICES.md`.

### Changed
- La UI pasa de React/TypeScript a **Rust/Leptos + Trunk**; se elimina Node, pnpm y el tooling JS del repositorio.
- El mapa de inicio no dibuja relaciones; el ERD es una vista secundaria con relaciones y cardinalidades.

### Security
- Credenciales solo en el llavero; producción en solo lectura; SQL destructivo con wizard (ADR-0007).

## [0.0.0] - 2026-12-06

### Added
- Definición inicial del proyecto Arka DB.
