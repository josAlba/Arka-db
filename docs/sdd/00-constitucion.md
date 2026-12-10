# 00 · Constitución del proyecto

Principios **no negociables**. Un PR que viole alguno se rechaza aunque funcione.

## I. Spec primero
- Cada comportamiento observable existe antes como criterio de aceptación en `02-especificacion-funcional.md`.
- Los IDs de spec (`F-XX.Y`) se citan en tests (`it("F-03.2 ...")`) e issues.
- Si un cambio contradice el SDD, primero se actualiza el SDD (o se crea un ADR) y después se programa.

## II. TDD estricto (Red → Green → Refactor)
- No hay código de producción sin un test que haya fallado antes.
- Dominio y aplicación: **≥ 90 %** de cobertura de líneas. Total del proyecto: **≥ 80 %**.
- Los tests del dominio no tocan disco, red, Docker, bases de datos ni Tauri.
- Nombres de test con el ID de spec y el comportamiento, no con el nombre del método.

## III. Domain-Driven Design
- El dominio es Rust puro (`arka-db-core`): sin E/S, sin runtime asíncrono, sin Tauri, sin drivers.
- Lenguaje ubicuo en [04](04-modelo-de-dominio.md); los nombres del código coinciden con él.
- Bounded contexts aislados. Un contexto habla con otro por su capa de aplicación o por eventos, nunca importando su dominio.
- Invariantes en agregados y value objects: constructores privados + factorías que devuelven `Result`.
- Los IDs cruzan contextos; los agregados no.

## IV. CQRS
- **Commands** cambian estado y devuelven `Result<() | Id>`; nunca devuelven modelos de lectura. La única excepción
  son los recibos de comando cerrados de [ADR-0018](../adr/0018-recibos-de-comando.md) (efecto de la propia mutación).
- **Queries** no tienen efectos secundarios y devuelven *read models* (DTOs planos y serializables).
- Un handler por mensaje. Los buses son la única puerta de entrada desde la UI (vía IPC).
- Las consultas pesadas se pagan con read models y proyecciones; la UI no hace `JOIN`s mentales.

## V. SOLID
- **S**: un handler = un caso de uso. Los componentes de UI no contienen reglas de negocio.
- **O**: un motor nuevo se añade con un adaptador nuevo; no se toca el núcleo.
- **L**: todo adaptador cumple el contrato de su puerto; se verifica con *contract tests* compartidos.
- **I**: puertos pequeños (`CatalogReader` ≠ `QueryExecutor` ≠ `SchemaWriter`).
- **D**: la aplicación depende de traits; la infraestructura los implementa; el *composition root* los conecta.

## VI. El mapa es la app, el grafo es la herramienta
- **Inicio = mapa de servidores y bases de datos**: nodos con estado, disposición espacial, agrupación y zoom.
  **Sin aristas, sin líneas entre servidores.** La columna izquierda lista todos los servidores.
- **Esquema = grafo ER**: tablas, vistas y claves foráneas con aristas. Es una vista secundaria, se abre al entrar
  en una base de datos o esquema. Tiene **columna izquierda con todas las tablas**.
- **Selección en el ERD**: la tabla seleccionada va en **naranja intenso**; sus relacionadas directas, en **naranja
  suave**; el resto, en **gris**. Las aristas del vecindario muestran la cardinalidad (`1:1`, `1:N`, `N:M`).
  El foco no depende solo del color: hay insignia, texto y `aria-selected`.
- El color de identidad (motor, servidor, grupo) no cambia con el estado; el estado se expresa con insignia, texto,
  patrón, grosor y movimiento.
- Toda acción destructiva se ve antes de ejecutarse: wizard, resumen de efectos, SQL equivalente y confirmación.
- El movimiento comunica estado. Nada se anima «porque sí». Con `prefers-reduced-motion`, el estado sigue siendo legible.

## VII. Seguridad por defecto
- Credenciales **solo** en el llavero del sistema (`keyring`). Nunca en texto plano, logs, telemetría, exportaciones
  ni en la UI.
- Conexiones de **producción** nacen en **solo lectura**. Para escribir hay que desbloquear explícitamente y confirmar.
- Toda sentencia destructiva (`DROP`, `TRUNCATE`, `DELETE` sin `WHERE`, `ALTER` destructivo…) pasa por un wizard con
  previsualización, SQL exacto y confirmación tipada cuando la pérdida es irreversible.
- Comandos externos con `tokio::process::Command` y argumentos en array. **Nunca** a través de un shell ni interpolando.
- SQL generado por la app: identificadores citados con el dialecto del motor; valores siempre parametrizados.
- Logs y auditoría redactan secretos, cadenas de conexión y datos sensibles.
- La IA es opcional y sus salidas son **sugerencias**; nunca se ejecutan solas.

## VIII. Rendimiento como requisito
- Arranque < 1,5 s en hardware medio; primera conexión usable < 60 s.
- Mapa fluido (60 fps) con 200 servidores y 2 000 bases de datos visibles; zoom semántico y virtualización.
- Esquema fluido con 2 000 tablas y 10 000 aristas; las aristas se dibujan en canvas/SVG optimizado.
- Primeras 200 filas de una consulta < 300 ms tras el primer `RowBatch` del motor.
- Cancelar una consulta < 500 ms y siempre deja la conexión utilizable.
- Memoria < 300 MB con 10 conexiones abiertas y una consulta de 100 000 filas paginada.
- SQL de hasta 1 MB se ejecuta completo; el resaltado/autocompletado se degrada por encima de 20 000 caracteres sin
  bloquear la UI.
- Consultas repetidas reutilizan sesión/pool cuando el motor lo permite; no se paga TLS/auth en cada ejecución.
- La UI procesa los `RowBatch` en lote: no re-renderiza todo el grid en cada mensaje; scroll y selección estables.

## IX. Reutilización con higiene de licencias
- El proyecto es **GPL-3.0**. Se puede incorporar código **Apache-2.0** (compatible con GPLv3) manteniendo avisos,
  cabeceras y `NOTICE`; el conjunto sigue siendo GPL-3.0.
- DBeaver CE y CloudBeaver son Apache-2.0: se pueden portar tablas de dialectos, metadatos y utilidades con atribución.
- **Prohibido**: código de DBeaver PRO, marcas/logos de DBeaver, componentes EPL/LGPL incompatibles sin análisis, y
  copiar código sin registrar la procedencia.
- Cada reutilización se documenta en [la auditoría](../research/dbeaver-audit.md) y en `THIRD_PARTY_NOTICES.md`.
- No se adopta la arquitectura Java/OSGi/JDBC de DBeaver: el producto es Rust nativo y liviano (ADR-0002).

## X. Calidad continua
- CI verde obligatoria en `main` y `develop` (fmt, clippy, tests, build en 3 SO, E2E y licencias).
- Conventional Commits. Versionado SemVer.
- Toda decisión arquitectónica relevante → ADR.
- Accesibilidad WCAG 2.1 AA; teclado primero; i18n español/inglés desde v1.0.
- Sin telemetría por defecto. Si algún día existe, es opt-in y transparente.

## XI. Cumplimiento obligatorio de DDD, CQRS y SOLID

**No es opcional. Es condición de merge.** Un PR que viole cualquiera de estas reglas se cierra aunque el código
funcione y los tests funcionales pasen.

### Regla de dependencias (hexagonal)
```
arka-db-app ──► arka-db-infra ──► arka-db-core (application) ──► arka-db-core (domain)
      │                ├──► arka-db-engines (drivers)
      │                └──► arka-db-platform (FFI, si existe)
      └──────────────────────► arka-db-core (application)
arka-db-ui ──► arka-db-contract (solo contrato tipado)
```
- El dominio **no** puede importar: `tokio`, `sqlx`, `reqwest`, `tauri`, `serde`, `std::fs`, `std::process`,
  `std::net`, `std::env`, reloj del sistema ni ningún driver.
- La aplicación **no** puede importar infraestructura, drivers ni Tauri. Solo dominio, contrato y traits.
- La infraestructura implementa puertos; no contiene reglas de negocio.
- `arka-db-app` es el **único** composition root: instancia adaptadores concretos.
- La UI solo conoce `arka-db-contract`; no accede a base de datos, disco ni red directamente.

### CQRS obligatorio
- Un `Command` muta y devuelve `Result<() | Id>`; **nunca** un read model (recibos cerrados: ADR-0018).
- Una `Query` no muta nada y devuelve un DTO plano; **nunca** escribe ni abre transacciones de escritura.
- Un handler por mensaje; los buses son la única entrada desde IPC.
- Los handlers de aplicación dependen de puertos, no de implementaciones.

### DDD obligatorio
- Invariantes protegidas en agregados y VOs; constructores privados y factorías que devuelven `Result`.
- El lenguaje ubicuo de [04](04-modelo-de-dominio.md) manda en nombres de tipos, comandos, eventos y tests.
- Un contexto no importa el dominio de otro; se comunican por IDs, puertos o eventos.
- Nada de `panic!`, `unwrap()` ni `expect()` fuera de tests y arranque.

### SOLID obligatorio
- **S**: un handler = un caso de uso; un componente = una responsabilidad.
- **O**: un motor/proveedor nuevo añade un adaptador; no modifica los existentes.
- **L**: todo adaptador pasa el *contract test* de su puerto.
- **I**: puertos pequeños; prohibido un `DatabaseGateway` que lo haga todo.
- **D**: la aplicación depende de traits; las implementaciones se inyectan.

### Verificación automática (bloqueante)
| Regla | Comprobación | Dónde |
|---|---|---|
| Dependencias de capas | Grafo de crates y `use` prohibidos | `crates/arka-db-core/tests/architecture.rs` |
| Dominio sin E/S/async/reloj/serde | Análisis de imports y tipos | `crates/arka-db-core/tests/architecture.rs` |
| Aplicación sin infraestructura | Imports y `Cargo.toml` | `crates/arka-db-core/tests/architecture.rs` |
| Queries no escriben | Handlers de query sin puertos de escritura | `crates/arka-db-core/tests/architecture.rs` |
| Commands no devuelven read models | `CommandOutput` = `()`/`MutationId`/recibos de ADR-0018 | `crates/arka-db-core/tests/cqrs.rs` |
| Puertos pequeños | Tamaño y cohesión de traits | Revisión + `clippy` |
| Contract tests de adaptadores | Cada puerto tiene suite compartida | `crates/arka-db-infra/tests/contract` |
| Cobertura | Dominio + aplicación ≥ 90 % | `cargo llvm-cov` en CI |

`cargo test -p arka-db-core --test architecture` y `cargo clippy --workspace --all-targets -- -D warnings` son
**obligatorios** en cada PR. Si necesitas algo que el test prohíbe, la respuesta es **un puerto nuevo**, no una
excepción en el test.

### Checklist de PR (resumen)
- [ ] La spec `F-XX.Y` existe y el test la cita.
- [ ] El test falló antes (Red) y pasa ahora (Green).
- [ ] Dominio sin E/S/async/Tauri/drivers; application sin infraestructura.
- [ ] Commands mutan y devuelven `()`/id; queries no mutan.
- [ ] Puertos pequeños; adaptador conectado solo en el composition root.
- [ ] `architecture.rs`, `clippy`, `fmt` y tests en verde.
- [ ] Seguridad: sin shell, secretos en llavero, destructivo con wizard.
- [ ] Docs/ADR actualizados; `NOTICE` si se reutilizó código Apache-2.0.
