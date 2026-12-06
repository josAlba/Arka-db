# 08 · Estrategia de testing (TDD)

## Ciclo obligatorio
1. **Red** — escribe el test a partir del criterio de aceptación (`F-XX.Y`). Ejecuta y comprueba que falla por la
   razón correcta.
2. **Green** — el mínimo código que lo hace pasar.
3. **Refactor** — limpia con los tests en verde. Commit.

Sin test rojo no hay código de producción. Sin excepciones por prisa, por UI o por «es un cambio pequeño».

## Pirámide

| Nivel | Qué | Herramienta | Dónde |
|---|---|---|---|
| Unitario dominio | VOs, agregados, servicios (`graph_layout`, `schema_diff`, `destructive_sql`) | `cargo test` | `crates/arka-db-core/src/**/domain` |
| Unitario aplicación | Handlers con puertos *fake* in-memory | `cargo test` | `crates/arka-db-core/src/**/application` |
| Contrato de puertos | Cada adaptador cumple su trait | `cargo test` | `crates/arka-db-infra/tests/contract` |
| Parsers y dialectos | SQL, DDL, planes, introspección con fixtures reales | `cargo test` | `crates/arka-db-engines/**/tests` |
| Integración | Motores reales en contenedores y SQLite temporal | `testcontainers` + `cargo test -- --ignored` | `crates/arka-db-engines/tests` |
| Arquitectura | Dependencias, dominio sin E/S, CQRS | `cargo test` | `crates/arka-db-core/tests/architecture.rs` |
| UI (lógica pura) | Formato, parser de resultados, layout, estados | `cargo test --lib` (workspace `ui/`) | `ui/src/**/*.rs` |
| E2E UI | Flujos reales en Chromium/WebKit con bridge Tauri simulado | Rust + `thirtyfour` (WebDriver) | `e2e/` |
| Rendimiento | Mapa, ERD, grid, cancelación | Criterion + trazas WebDriver | `benches/`, `e2e/perf` |
| Smoke | App real: abre mapa, conecta a una BD de prueba, consulta | modo `ARKA_DB_SMOKE_DIR` | `app/src/smoke.rs` |

## Reglas
- Dominio y aplicación: **sin mocks de librerías**; se usan **fakes** que implementan los puertos.
- Ningún test unitario lanza procesos, toca red, Docker ni bases de datos.
- Reloj y generador de ids inyectados; nunca la hora del sistema en el dominio.
- Nombres: `describe("F-03.2 Columna izquierda")` → `it("muestra todos los servidores agrupados")`.
- Cobertura: dominio + aplicación **≥ 90 %**; total **≥ 80 %** (`cargo llvm-cov`).
- Los tests de integración usan `tempfile`/testcontainers y se limpian siempre.
- Los fixtures de introspección son salidas reales capturadas, versionadas y anonimizadas.

## Tests de arquitectura (obligatorios, bloqueantes)

`crates/arka-db-core/tests/architecture.rs` comprueba:

1. **Grafo de crates**: `domain` no depende de `infra`, `engines`, `app`, `tauri`, drivers ni `serde`.
2. **Dominio puro**: no usa `std::fs`, `std::process`, `std::net`, `std::env`, `tokio`, `reqwest`, `rusqlite`,
   `redis`, reloj del sistema ni async.
3. **Aplicación**: no importa infraestructura, drivers ni Tauri; solo dominio, contrato y traits.
4. **CQRS**: commands mutan y devuelven `()`/id; queries no mutan; un handler por mensaje.
5. **UI**: solo importa `arka-db-contract`; no accede a base de datos, disco ni red.
6. **Sin `panic!`/`unwrap()`/`expect()`** en producción fuera de tests y arranque.

`crates/arka-db-core/tests/cqrs.rs` comprueba:
- Cada `Message` tiene `TYPE` único y `KIND` correcto.
- No hay dos handlers para el mismo mensaje.
- Las queries no reciben puertos de escritura.

Estos tests se ejecutan en cada PR y son **obligatorios para fusionar**. Si necesitas algo que prohíben, la respuesta
es un puerto nuevo, no una excepción en el test.

## Contract tests de adaptadores

Cada motor debe pasar la misma suite (ver [06](06-motores-y-adaptadores.md#contract-tests-por-adaptador)):

- Conexión, latencia, versión y capacidades.
- Introspección de tablas, columnas, PK, FK, índices, vistas y rutinas.
- `SELECT` con streaming, tipos, `NULL`, decimales y binarios.
- Cancelación y reutilización de la conexión.
- Errores estables (`DomainError.code`).
- `EXPLAIN` válido o `None` justificado.
- `ReadOnlyPolicy`: toda escritura falla.
- Cierre y liberación de recursos.

## Integración con motores

```bash
# Por defecto: unitarios + contrato con fakes; sin Docker.
cargo test

# Integración real (Docker obligatorio).
cargo test --workspace -- --ignored
```

- Matriz CI: PostgreSQL 16, MySQL 8.4, MariaDB 11.4, Redis 7; SQLite en archivo temporal.
- Cada contenedor se levanta con un esquema de prueba versionado (`fixtures/sql/<engine>/schema.sql`).
- Los tests son deterministas: sin `sleep` arbitrarios; esperas por condición con timeout.
- SQL Server y MongoDB se añaden en P1 con la misma suite.

## SQL y seguridad

- Tests de `SqlStatement::is_destructive` con una tabla de casos (positivos y negativos).
- Tests de quoting/escape por dialecto con nombres raros (espacios, mayúsculas, Unicode, `"`, `` ` ``, `]`, `\0`).
- Tests de SQL generado (SELECT/INSERT/UPDATE/DELETE/DDL) contra el motor real: el resultado debe ser válido.
- Tests de solo lectura: el adaptador rechaza escrituras aunque la UI las intente.
- Tests de redacción: los logs/auditoría no contienen secretos ni literales sensibles.

## Grafo y layout

- `GraphLayout` es determinista con semilla fija.
- Propiedades: sin solapamiento, aristas dentro del viewport, nodos estables al añadir uno, colores estables.
- Tests de rendimiento con 2 000 nodos / 10 000 aristas.
- Tests de zoom semántico: el nivel de detalle cambia en los umbrales.
- Tests de que el **mapa de inicio no dibuja aristas** (regresión de la decisión de diseño).

## UI y E2E

- E2E en Rust con `thirtyfour` (WebDriver) y el bridge Tauri simulado, sin base de datos real.
- Flujos: crear conexión, ver mapa, abrir esquema, ejecutar consulta, cancelar, editar fila, exportar, ajustes.
- Auditoría a11y: árbol de accesibilidad vía WebDriver + reglas estructurales propias; cero violaciones
  `critical`/`serious`, sin exclusiones, más revisión manual.
- Tests de movimiento reducido: no hay partículas/latidos; el estado sigue visible.
- Tests de teclado: columna izquierda, mapa, ERD, grid y paleta.
- Smoke real: app empaquetada contra un PostgreSQL/Redis de prueba; captura pantallas.

## Rendimiento

- Criterion para dominio puro (layout, diff, parser).
- Trazas de rendimiento vía WebDriver para mapa/ERD/grid; presupuesto < 16 ms por frame.
- Prueba de cancelación: < 500 ms.
- Prueba de primeras 200 filas: < 300 ms tras el primer `RowBatch`.
- Prueba de memoria: 10 conexiones + 100 000 filas paginadas < 300 MB.

## Cobertura y calidad
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test --workspace -- --ignored          # Docker
cargo llvm-cov --workspace --fail-under-lines 80
cargo deny check
cargo test --manifest-path ui/Cargo.toml --lib
cargo clippy --manifest-path ui/Cargo.toml --target wasm32-unknown-unknown --all-targets -- -D warnings
cd ui && trunk build --release
cd e2e && cargo test
```

## Definición de hecho (testing)
- [ ] Cada criterio de aceptación tiene un test que lo cita.
- [ ] El test falló antes (Red) y pasa ahora (Green).
- [ ] Dominio/aplicación con fakes; sin E/S.
- [ ] Contract test del adaptador si se añadió un motor.
- [ ] `architecture.rs`, `cqrs.rs`, `clippy`, `fmt` y cobertura en verde.
- [ ] E2E y auditoría a11y si se tocó UI.
- [ ] Presupuesto de rendimiento respetado si se tocó mapa/ERD/grid.
