# AGENTS.md — Arka DB

Guía operativa para **agentes de IA y personas** que trabajen en este repositorio. Es de lectura obligatoria antes de
cambiar nada.

> **Fase actual: oleada 1 (consultar) en construcción.** El workspace Cargo, el contrato IPC, el shared kernel, los
> tests de arquitectura/CQRS, la CI, el shell Tauri + Leptos y la ejecución SQL con streaming/cancelación ya existen.
> A partir de aquí se implementa por feature: toda pieza nueva necesita su spec `F-XX`, su ADR si hay decisión y su
> test rojo antes del código.

> **Fuente de verdad del diseño:** [`docs/sdd/`](docs/sdd/README.md).
> Si un cambio contradice el SDD, primero se actualiza el SDD (o se crea un ADR en `docs/adr/`) y después se programa.
> Nunca al revés.

---

## 1. Qué es Arka DB

Gestor de bases de datos de escritorio, local y visual, para PostgreSQL, MySQL, MariaDB, SQLite y Redis (SQL Server y
MongoDB en v1.x). Escrito en **Rust** con **DDD + CQRS + SOLID + Hexagonal + TDD**, sobre **Tauri 2** y con UI
**Leptos CSR (Rust/WASM) + Trunk**.

- **Inicio = mapa central de servidores y bases de datos**, con estado, agrupación, zoom semántico y **sin aristas ni
  líneas**. **Columna izquierda con todos los servidores.**
- **Esquema = grafo ER** con **columna izquierda de todas las tablas**; al seleccionar una tabla, la seleccionada va
  en **naranja intenso**, las relacionadas en **naranja suave**, el resto en **gris**, y las aristas muestran la
  cardinalidad (`1:1`, `1:N`, `N:M`).
- SQL editor, resultados con streaming/cancelación, grid de datos, DDL/diff/migraciones, planes visuales y Redis.
- Seguridad: llavero, solo lectura en producción, guardia de SQL destructivo, auditoría redactada.
- IA opcional (OpenRouter, Anthropic, OpenAI, Ollama), siempre como sugerencia.

## 2. Mapa del repositorio

```
docs/
├─ sdd/                 # Fuente de verdad del producto (00..11)
├─ adr/                 # Decisiones de arquitectura
├─ brand/               # Logo, paleta y tokens
└─ research/            # Auditoría DBeaver/CloudBeaver
.opencode/agents/       # Agentes canónicos de OpenCode (10)
.claude/agents/         # Espejo para Claude Code (si existe)
AGENTS.md               # Este documento
CLAUDE.md               # Puntero corto para Claude Code
README.md               # Presentación pública
THIRD_PARTY_NOTICES.md  # Atribuciones Apache-2.0
```

La estructura es:

```
crates/
├─ arka-db-contract/    # Mensajes CQRS y DTOs
├─ arka-db-core/        # Dominio + aplicación (sin E/S)
├─ arka-db-infra/       # Repos SQLite, llavero, SSH/TLS, pool
├─ arka-db-engines/     # Drivers: postgres, mysql, sqlite, redis…
└─ arka-db-platform/    # FFI del sistema (si hace falta)
app/                    # Tauri: composition root, IPC, eventos
ui/                     # Rust: Leptos CSR, features, design-system, ipc
.github/workflows/      # CI: Rust + UI
```

La estructura actual ya contiene `crates/arka-db-contract`, `crates/arka-db-core`, `crates/arka-db-infra`,
`crates/arka-db-engines`, `app/` y `ui/`. `arka-db-platform` se creará solo si hace falta FFI del sistema.

## 3. Comandos habituales

```bash
# Backend
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p arka-db-core --test architecture   # BLOQUEANTE
cargo test -p arka-db-core --test cqrs           # BLOQUEANTE
cargo test --workspace -- --ignored              # integración con Docker
cargo llvm-cov --workspace --fail-under-lines 80
cargo deny check

# UI Rust/WASM (desde ui/)
cargo fmt
cargo clippy --target wasm32-unknown-unknown --all-targets -- -D warnings
cargo test --lib
trunk build --release

# App completa (dos terminales)
# terminal 1: cd ui && trunk serve
# terminal 2: cargo run -p arka-db-app
```

**Antes de dar una tarea por terminada**, ejecuta `fmt`, `clippy`, `test`, `architecture`, `cqrs` y, si tocaste `ui/`,
`fmt`, `clippy` para `wasm32-unknown-unknown`, `test --lib` y `trunk build --release`. No se reporta «hecho» con
avisos ni pruebas en rojo.

## 4. Reglas de arquitectura obligatorias (bloqueantes)

> **DDD + CQRS + SOLID + Hexagonal son requisitos de aceptación, no sugerencias.** Un PR que los viole se rechaza
> aunque funcione. Ver [`00-constitucion.md`](docs/sdd/00-constitucion.md) XI y [`ADR-0003`](docs/adr/0003-cqrs-ddd-solid-obligatorios.md).

### 4.1 Regla de dependencias

```
app ──► infra ──► core (application) ──► core (domain)
 │        ├──► engines
 │        └──► platform
 └────────────► core (application)
ui ──► contract
```

- **Dominio** (`arka-db-core/src/<ctx>/domain`): Rust puro. **Prohibido** `tokio`, `sqlx`, `rusqlite`, `redis`,
  `reqwest`, `tauri`, `serde`, `std::fs`, `std::process`, `std::net`, `std::env` y el reloj del sistema.
- **Aplicación**: solo dominio, contrato y traits. **Prohibido** importar infraestructura, drivers o Tauri.
- **Infraestructura/engines**: implementan puertos; sin reglas de negocio.
- **`app/`**: único composition root; único lugar con implementaciones concretas.
- **UI**: solo `arka-db-contract`; sin acceso a base de datos, disco o red.

La comprobación es automática: `crates/arka-db-core/tests/architecture.rs` (y `cqrs.rs`) fallan si se rompe. Si
necesitas algo que el test prohíbe, la respuesta es **un puerto nuevo**, no una excepción en el test.

### 4.2 CQRS

- **Commands** mutan y devuelven `Result<() | Id>`; **nunca** read models.
- **Queries** no mutan y devuelven DTOs planos; **nunca** escriben.
- Un handler por mensaje; los buses son la única entrada desde IPC.

### 4.3 DDD

- Invariantes en agregados y value objects; constructores privados + factorías que devuelven `AppResult`.
- Lenguaje ubicuo de [`04`](docs/sdd/04-modelo-de-dominio.md); nombres de tipos, comandos, eventos y tests coinciden.
- Un contexto no importa el dominio de otro; se comunican por IDs, puertos o eventos.
- Nada de `panic!`/`unwrap()`/`expect()` fuera de tests y arranque.

### 4.4 SOLID

- **Módulos internos**: cada contexto con `domain/` y `application/`; sin `utils`/`helpers`. `shared` solo para lo
  transversal (errores, bus, `Ctx`, reloj, IDs, paginación) y nunca reglas de negocio. Ver
  [`03`](docs/sdd/03-arquitectura.md#organización-interna-de-módulos).
- **S**: un handler = un caso de uso; un componente = una responsabilidad.
- **O**: motor/proveedor nuevo = adaptador nuevo.
- **L**: todo adaptador pasa el contract test de su puerto.
- **I**: puertos pequeños; prohibido un gateway omnicomprensivo.
- **D**: la aplicación depende de traits; las implementaciones se inyectan.

## 5. Reglas de producto y UX

### 5.1 Mapa de inicio
- **Sin aristas ni líneas** entre servidores, bases o grupos. La pertenencia va por contención o agrupación.
- **Columna izquierda con todos los servidores**, agrupados, con búsqueda y filtros; comparte selección con el mapa.
- Estado con insignia + texto + patrón + movimiento; el color de identidad no cambia con el estado.

### 5.2 Grafo ER
- **Columna izquierda con todas las tablas** y vistas.
- Selección: **naranja intenso** la tabla seleccionada; **naranja suave** las relacionadas directas; **gris** el resto.
- Aristas con cardinalidad `1:1`, `1:N`, `N:M` (también `1:m`, `m:m`), dirección y columnas en el tooltip.
- El foco no depende solo del color: `aria-selected`, insignia y texto.
- 2 000 tablas / 10 000 aristas a 60 fps; con selección solo se dibujan las aristas del vecindario.

### 5.3 Marca
- Logo y paleta en [`docs/brand/`](docs/brand/README.md); tokens en [`tokens.css`](docs/brand/tokens.css).
- Acento naranja `#FF7A18`; neutros cálidos; el naranja intenso se reserva para acción, foco y consulta en curso.
- No inventes hex fuera de los tokens. No uses el logo de DBeaver/CloudBeaver.

## 6. Seguridad

- Credenciales **solo** en el llavero (`keyring`); el perfil guarda `SecretRef`.
- **Producción nace en solo lectura** (`ReadOnlyPolicy::Locked`); desbloqueo explícito por sesión y confirmación tipada.
- SQL destructivo (`DROP`, `TRUNCATE`, `DELETE`/`UPDATE` sin `WHERE`, `ALTER` destructivo, `FLUSHALL`…) → wizard con
  SQL exacto, impacto y confirmación.
- SQL generado con identificadores citados y valores parametrizados; nunca concatenación.
- Sin shell; procesos con args en array. Sin secretos en logs, auditoría, exportaciones ni UI.
- La IA es opt-in; redacta secretos/PII; nunca ejecuta SQL.

## 7. Reutilización y licencias

- Proyecto **GPL-3.0**; se puede incorporar **Apache-2.0** (compatible con GPLv3) con avisos, cabeceras y `NOTICE`.
- DBeaver CE y CloudBeaver son Apache-2.0: se pueden portar **datos de dialecto** y usar como referencia.
- **Prohibido**: DBeaver PRO, marcas/logos, código EPL/LGPL sin análisis y copiar sin registrar procedencia.
- Cada port se documenta en [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) y en
  [`docs/research/dbeaver-audit.md`](docs/research/dbeaver-audit.md).
- No se adopta Java/OSGi/JDBC: drivers nativos Rust (ADR-0002).

## 8. Agentes del proyecto

Los agentes canónicos están en [`.opencode/agents/`](.opencode/agents/). El espejo para Claude Code está en
`.claude/agents/` (mismo contenido, frontmatter de Claude).

| Agente | Especialidad | Cuándo usarlo |
|---|---|---|
| `domain-architect` | DDD, CQRS, agregados, VOs, puertos, ADRs | Antes de implementar una `F-XX` |
| `tdd-implementer` | Red-Green-Refactor en dominio/aplicación | Implementar una spec ya diseñada |
| `db-infrastructure` | Drivers, introspección, streaming, cancelación, SSH/TLS | Todo lo que habla con una BD |
| `schema-engineer` | DDL, diff, migraciones, impacto, riesgo | Cambios de esquema |
| `graph-ui` | Mapa sin aristas, columna de servidores, ERD naranja/gris, transiciones CSS/Leptos, a11y | Todo lo visual |
| `query-engine` | Editor SQL Rust (`syntect`/`sqlparser`), ejecución, resultados, planes, historial | Consultar y ver resultados |
| `ai-integration` | OpenRouter/Anthropic/OpenAI/Ollama, prompts, redacción | IA opcional |
| `reviewer` | Guardián de la constitución; no edita | Antes de abrir/aprobar un PR |
| `release-engineer` | CI/CD, Tauri, instaladores, SemVer, licencias | Releases y workflows |
| `docs-writer` | README, SDD, ADR, CHANGELOG, marca | Cerrar feature o release |

## 9. Flujo de trabajo

```
Idea ─▶ Spec (02) ─▶ Diseño (03/04/05) ─▶ ADR si hay decisión ─▶ Issue ─▶ Test rojo ─▶ Verde ─▶ Refactor ─▶ PR ─▶ develop
```

1. Lee la spec `F-XX` y los ADRs relacionados. Si no existe, se escribe primero.
2. Crea un worktree/rama `feature/<issue>-<slug>` desde `develop`.
3. **Red**: test que cita `F-XX.Y`; falla por la razón correcta.
4. **Green**: mínimo código.
5. **Refactor**: limpia, mantén verde.
6. Verifica: `fmt`, `clippy`, `test`, `architecture`, `cqrs`, UI si aplica.
7. Commit Conventional Commits. **No hagas push ni release sin confirmación explícita.**
8. PR con spec + issue + checklist.

## 10. Checklist de PR

- [ ] La spec `F-XX.Y` existe y el test la cita.
- [ ] El test falló antes (Red) y pasa ahora (Green).
- [ ] Dominio sin E/S/async/Tauri/drivers/reloj/serde.
- [ ] Aplicación sin infraestructura; puertos pequeños.
- [ ] Commands mutan y devuelven `()`/id; queries no mutan.
- [ ] `architecture.rs`, `cqrs.rs`, `clippy`, `fmt`, cobertura en verde.
- [ ] Seguridad: llavero, solo lectura, destructivo con wizard, SQL parametrizado, logs redactados.
- [ ] UI: mapa sin aristas; columna de servidores; ERD naranja/gris + cardinalidades; a11y.
- [ ] Rendimiento: mapa/ERD/grid/cancelación dentro de presupuesto.
- [ ] Docs/ADR actualizados; `NOTICE` si se reutilizó Apache-2.0.

## 11. Definition of Done

Una tarea está hecha cuando:
1. La spec existe y está actualizada.
2. El test rojo se vio fallar y ahora pasa.
3. `architecture.rs` y `cqrs.rs` pasan.
4. `clippy`, `fmt`, cobertura y (si aplica) E2E y auditoría a11y pasan.
5. La documentación y el ADR están sincronizados.
6. No hay secretos, `unwrap` ni shell.
7. El reviewer no tiene hallazgos bloqueantes.

## 12. Lo que **no** se hace

- No se implementa una feature sin spec ni se anuncia un motor sin adaptador.
- No se añaden dependencias sin revisar licencia/tamaño.
- No se rompe la regla de dependencias «solo para esta feature».
- No se escribe en producción sin desbloqueo explícito.
- No se copia código de DBeaver PRO ni se usan sus marcas.
- No se hace push ni release sin confirmación del usuario.
- No se prometen features no implementadas en README/notas.
