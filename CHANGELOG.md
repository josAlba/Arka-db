# Changelog

Todos los cambios relevantes de Arka DB se documentan aquí. Formato basado en
[Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y versionado [SemVer](https://semver.org/lang/es/).

> **En desarrollo.** `v0.1.0` se etiquetó pero no llegó a publicarse. El changelog registra la documentación, las
> decisiones y el código que ya compila y pasa CI.

## [Unreleased]

## [0.8.0] - 2027-01-01

Revisión completa de consultas, datos, copias e interfaz.

### Fixed
- **Transacciones** (ADR-0019): cada base abierta usa una sola sesión del motor, también por SSH. `BEGIN`/`COMMIT`/
  `ROLLBACK`, `USE`, variables y tablas temporales funcionan en MySQL y MariaDB. Si se pierde la conexión con una
  transacción abierta se avisa (`query.transaction-lost`).
- El límite de filas ya no aborta la transacción ni deshace un `INSERT … RETURNING`, y se avisa del resultado cortado.
- La solo lectura no caduca tras varias consultas ni se elude con `SET` o `/*! … */`.
- El divisor SQL sigue las reglas de cada motor: escapes con `\`, `#`, `DELIMITER`, triggers y procedimientos.
- Los errores muestran la causa que da el motor.
- El DDL conserva longitud, precisión, `unsigned`, `AUTO_INCREMENT`, valores por defecto y reglas de las claves
  foráneas; el comparador detecta cambios de longitud.
- Datos: orden por el tipo real y páginas estables en todos los motores; edición de `timestamptz`, `BIT`, enums y
  valores especiales.
- Salud de MySQL/MariaDB con vistas; TTL y claves binarias de Redis; Redis con TLS «Si se puede» ya no va en claro si
  el servidor ofrece TLS.
- Copias: clientes de MariaDB, restauración SQL atómica en PostgreSQL y SQLite sin mezclar el `-wal` anterior. SQLite
  no sobrescribe otro archivo existente.
- «Probar» al editar una conexión usa la contraseña guardada; volver a solo lectura revoca el desbloqueo.
- Interfaz: no se pierden ediciones de datos ni el SQL al navegar; Esc cancela la confirmación o la consulta antes de
  salir; la ventana separada conserva su contenido tras un DDL; no se mezclan datos de dos conexiones.

### Changed
- Un `BEGIN` sin cerrar mantiene sus bloqueos hasta `COMMIT` o `ROLLBACK`.
- Los upserts y `SHOW CREATE` ya no piden confirmación.
- TLS «Si se puede» por defecto en conexiones nuevas de PostgreSQL, MySQL y MariaDB.
- «Abrir en el editor» añade el SQL al final en vez de reemplazarlo.
- El límite de tiempo de las copias pasa de 30 minutos a 24 horas.
- Datos: `F2`/Enter edita la celda. Resultados: Ctrl+C copia la celda y Ctrl+Mayús+C la fila.

### Performance
- Las consultas cortas ya no esperan ~50 ms al sondeo de cancelación; PostgreSQL no relee los certificados en cada una.
- El total de filas se cuenta solo en la primera página. Árbol y claves de Redis virtualizados.

## [0.7.1] - 2026-12-10

Arreglos sobre 0.7.0 y documentación al día.

### Fixed
- Editar una conexión ya no borra la contraseña del túnel SSH: vacía conserva la del llavero.
- Borrar una conexión desde la X del árbol no hacía nada en Tauri (`window.confirm` no se muestra en el webview);
  ahora pide confirmación con un diálogo propio de la app.
- El título del modal de copias mostraba el literal `t("backup.title_prefix")`; el modal se ajusta a su contenido.
- El catálogo del modo demo marcaba MongoDB/SQL Server como Beta e InfluxDB como Previsto, al revés que el real.

### Docs
- Capturas del README regeneradas con el rediseño «Atlas estelar» y textos al día.

## [0.7.0] - 2026-12-10

Rediseño total **«Atlas estelar»** e implementación de las issues #41–#77. Incluye también el contenido de 0.6.0,
que no llegó a publicarse.

### Added
- Inicio como carta celeste con todas las bases (sin aristas); pulsar una base abre su ERD. Animación «amanecer»
  una vez por sesión, respetando reduced motion.
- ERD en canvas para 2k/10k tablas, con navegación por teclado, retícula naranja en la seleccionada, relacionadas en
  ámbar, resto en gris y chips `1:1`/`1:N`/`N:M` siempre sobre su arista (#72, #75).
- Panel SQL acoplable, maximizado al centro con resultados debajo o en ventana; columnas izquierda y derecha
  redimensionables y persistidas.
- i18n completa ES/EN de ERD, mapa, editor, timeline y app (#73); foco y teclado en el árbol (#76).
- Concurrencia optimista al editar datos (#67), «Guardar consulta actual» (#70), paginación de colecciones Redis (#62).
- `DESIGN.md` con el sistema visual y modo `demo` de la UI (`trunk serve --features demo`).

### Changed
- Tokens de color, tipografía (Hanken Grotesk + JetBrains Mono, sin serif ni itálica) y movimiento; tema oscuro
  «carta nocturna» y claro «carta diurna» (#74). Hojas CSS divididas en `ui/styles/`.
- Salud como lectura operativa, iconos SVG de trazo, wizard y ajustes rediseñados.
- InfluxDB queda como catálogo Beta sin consultas, datos, DDL ni comparación (#77).
- Introspección PostgreSQL sin N+1 y cancelable (#64); WAL y `busy_timeout` en SQLite (#43).

### Fixed
- Pánico con `delete_rule` NULL en PostgreSQL (#47), tipos reales en resultados (#57), códigos de error SQLite (#56).
- Streaming correlacionado (#50), sin auto-ejecución (#51), viewport del grid al cambiar layout (#54), editor y
  resultados conservados al volver al mapa (#55), Esc ya no abandona la base al cerrar un diálogo (#65).
- Rollback con Ctx cancelado y tras fallo de COMMIT (#66), sesión SQLite tras restore (#69), caché del mapa (#52),
  guardado transaccional de perfiles (#53), hosts heredados inválidos ya no rompen la lista (#59).

### Security
- El riesgo destructivo de `apply_migration` se calcula en el servidor (#41); redacción unificada de secretos (#45);
  límite de filas y timeout de sentencia (#46); detección de escritura SQL y EXPLAIN ANALYZE (#48); SQL fuera de la URL
  (#49); restauración de secretos si el borrado falla (#58); validación de host (#59); allowlist Redis en solo lectura
  y confirmación tipada (#60, #61); timeout MySQL (#63); auditoría con retención (#68); backups endurecidos (#71).

### Known limitations
- E2E dependientes de Tauri, tests contra bases reales, 60 fps con 10k tablas y auditoría axe no verificados en CI.
- A zoom muy bajo el ERD oculta nombres de relacionadas que no caben sin cruzar líneas (visibles al pasar el ratón).

## [0.6.0] - 2026-12-09 (no publicada)

### Added
- Onboarding de primera ejecución en pasos (perfil, apariencia, IA opcional con Saltar, primera conexión) que solo se
  muestra una vez y puede repetirse desde Ajustes.
- Logos oficiales de motores (Simple Icons, CC0) en catálogo, wizard, mapa, árbol y paleta, con fallback a iniciales.
- Columna izquierda ocultable con botón y `Ctrl/Cmd+B`, conservando selección/scroll/expansión; overlay en estrecho.
- Consulta acoplable a la derecha o arriba sin perder estado, y apertura en ventana independiente con el mismo bus CQRS.

### Known limitations
- La ventana independiente no hereda resultados/timeline ya pintados; recibe conexión, base y SQL.
- Logos no disponibles en Simple Icons (Greenplum, QuestDB, Yugabyte) usan iniciales.
- El estado de la columna no se persiste entre sesiones.

## [0.5.0] - 2026-12-09

Oleadas **Datos/esquema** y **Productividad**: edición de datos, DDL/diff/migraciones, ajustes, tema claro, paleta de
comandos e i18n del chrome principal.

### Added
- Explorador/edición de datos: grid paginado/ordenado, edición inline por tipo, borrador por PK, aplicar/borrar y
  guardias de solo lectura/sin PK (sin INSERT/duplicar todavía).
- DDL por tabla, comparación de esquemas con diff por objeto/riesgo y plan de migración con up/down e impacto.
- Wizard de migración con token firmado, confirmación tipada en producción y paso fallido; transacción PG/SQLite y
  aviso de no atomicidad en MySQL/MariaDB.
- Ajustes General/Editor: tema oscuro/claro/sistema, densidad, movimiento reducido, idioma, tamaño de fuente, límite de
  filas y timeout.
- Paleta de comandos `Ctrl/Cmd+K` con acciones reales y búsqueda difusa.
- i18n es/en del chrome principal, tema claro y `prefers-reduced-motion`.

### Security
- Migraciones destructivas con token ligado a conexión+script, nombre tipado en producción y sesión desbloqueada.
- Datos con UPDATE/DELETE por PK, transacción y binding nativo; sin PK solo lectura.

### Known limitations
- i18n profundo incompleto (algunas tablas/formularios siguen en español).
- INSERT/duplicar en datos y rollback automático de migraciones quedan para iteración.
- DDL no cubre índices/secuencias/rutinas/triggers/vistas (no están en el catálogo normalizado).

## [0.3.0] - 2026-12-09

Oleada **«Consultar»**: editor SQL real, resultados en streaming, seguridad de solo lectura, salud y optimizador,
dumps, Redis e IA inline. La edición de datos/DDL y los ajustes completos quedan para 0.4/0.5.

### Added
- Editor SQL con resaltado por dialecto, selector de lenguaje, autocompletado, ejecución de la selección y línea de
  tiempo por fases.
- Ejecución por sentencias con estado en el editor (verde/rojo/omitida), bloqueo mientras corre, `continue_on_error`
  y error identificando la sentencia.
- Resultados con streaming, grid virtualizado, exportación CSV/JSON/NDJSON/SQL y portapapeles.
- Salud y consultas del motor (`health.snapshot`, `health.queries`): conexiones, tamaño, actividad, locks, caché,
  sparklines y SQL redactado.
- Pestaña Optimizar con reglas locales, evidencia, severidad/confianza y SQL propuesto; sin ejecutar DDL.
- Dumps y restauración: PG/MySQL con binarios oficiales sin secretos en argv, SQLite nativo, checksum y jobs.
- Redis real: SCAN por cursor, inspector por tipo y consola con guardias.
- Historial, consultas guardadas y auditoría en SQLite con retención y SQL redactado.
- Caja de IA en el editor: reescritura con diff, explicación, avisos y deshacer; nunca ejecuta.
- Catálogo visual de 25 motores (6 disponibles/beta y 19 planificados) con capacidades.
- Entornos `development`/`test`/`staging`/`production` + etiqueta personalizada y modo solo lectura configurable.
- Conexiones: editar, duplicar, borrar, grupos, favoritos y desbloqueo de sesión.

### Security
- La guardia de solo lectura ya no se salta con multi-sentencia, CTE ni `EXPLAIN ANALYZE`.
- PostgreSQL/MySQL abren sesión de solo lectura real; editar target/entorno/TLS/SSH revoca el desbloqueo.
- Confirmación destructiva con token HMAC ligado a conexión+SQL y nombre tipado en producción.
- `cargo deny` bloqueante; serde_json y SQLite actualizados.

### Performance
- Pool/sesión reutilizable (PG con gate, MySQL Pool, SQLite) y mapa con introspección concurrente, timeout y caché TTL.
- 10k filas: PG 171–292 ms, MySQL 104–208 ms; cancelación 157–310 ms; SQL de 1 MB correcto.

### Fixed
- MySQL selecciona la base de la conexión (`db_name`).
- Layout del ERD, timeline plegable con grid visible, fit con ResizeObserver y mapa sin órbitas.
- MySQL/MariaDB sin bloqueo al cerrar el pool; columnas duplicadas y FK en PostgreSQL/MySQL.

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
