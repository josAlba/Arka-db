# 03 · Arquitectura

## Vista general

Arka DB es una aplicación **Tauri 2** con el motor en **Rust** y la interfaz en **Leptos CSR (Rust/WASM) + Trunk**
(ADR-0010). El núcleo es hexagonal (puertos y adaptadores), con DDD y CQRS. La UI es un cliente tipado: no conoce
drivers, disco ni red; solo el contrato IPC. No hay JavaScript ni TypeScript escritos a mano, ni toolchain Node.

```mermaid
flowchart TB
    subgraph UI["arka-db-ui · Rust · Leptos CSR + Trunk (WASM)"]
        MAP["Mapa de inicio<br/>(servidores + bases, sin aristas)"]
        ERD["Grafo del esquema<br/>(tablas + relaciones)"]
        SQL["Editor SQL + resultados"]
        DAT["Grid de datos"]
    end

    subgraph APP["arka-db-app · Tauri 2 · composition root"]
        IPC["IPC tipado<br/>dispatch / dispatch_stream"]
        BUS["Bus CQRS"]
        EVT["Eventos → UI"]
        WIRE["wiring.rs"]
    end

    subgraph CORE["arka-db-core · sin E/S"]
        CMD["Commands + handlers"]
        QRY["Queries + handlers"]
        DOM["Dominio<br/>Connection · Catalog · Graph · Query · Schema"]
        PORTS[["Puertos (traits)"]]
        PROJ["Proyecciones / read models"]
    end

    subgraph INFRA["arka-db-infra · adaptadores"]
        REPO["Repositorios SQLite"]
        SEC["Llavero"]
        TUN["SSH / TLS"]
        POOL["Pool y sesiones"]
    end

    subgraph ENG["arka-db-engines · drivers"]
         PG["PostgreSQL"]
         IF["InfluxDB"]
         MY["MySQL / MariaDB"]
        SQ["SQLite"]
        RD["Redis"]
        MS["SQL Server (P1)"]
         MG["MongoDB (P1)"]
    end

    MAP & ERD & SQL & DAT --> IPC
    IPC --> BUS
    BUS --> CMD & QRY
    CMD & QRY --> DOM
    CMD & QRY --> PORTS
    PORTS -. implementan .-> INFRA
    PORTS -. implementan .-> ENG
    PROJ --> EVT
    EVT --> MAP & ERD & SQL & DAT
    WIRE --> INFRA & ENG
```

## Capas = crates (regla de dependencia impuesta por Cargo)

| Capa | Crate / ruta | Puede depender de | Contiene |
|---|---|---|---|
| **Contrato** | `crates/arka-db-contract` | `serde` | Mensajes CQRS (`Message` con `TYPE`, `KIND`, `Output`) y DTOs |
| **Dominio** | `crates/arka-db-core/src/<ctx>/domain` | `shared` | VOs, agregados, servicios de dominio, eventos |
| **Aplicación** | `crates/arka-db-core/src/<ctx>/application` | dominio, `shared` | Handlers (uno por mensaje), puertos (traits) |
| **Infraestructura** | `crates/arka-db-infra` | `arka-db-core`, tokio, rusqlite/sqlx, keyring | Repos, llavero, SSH/TLS, pool, proyecciones |
| **Motores** | `crates/arka-db-engines` | `arka-db-core` solo traits/DTOs, drivers | Adaptadores PostgreSQL, InfluxDB, MySQL/MariaDB, SQLite, Redis… |
| **Plataforma** | `crates/arka-db-platform` (si hace falta) | FFI del sistema | El único crate con `unsafe`; notificaciones, energía, rutas |
| **Entrega** | `app/` (`arka-db-app`) | todo lo anterior + Tauri | Composition root, IPC, eventos, ventana |
| **UI** | `ui/` | **solo** `arka-db-contract` | Pantallas, mapas, grafos, editor y grid en **Rust (Leptos CSR + Trunk)** |

`crates/arka-db-core/tests/architecture.rs` verifica que el núcleo no declara dependencias de E/S ni usa
`std::fs`, `std::process`, `std::net`, `std::env`, reloj del sistema ni async.

## Organización interna de módulos

Cada contexto del núcleo sigue la misma forma; no hay carpetas `utils`, `helpers` ni `misc`:

```
crates/arka-db-core/src/<contexto>/
├─ mod.rs                 # API pública del contexto (reexports mínimos)
├─ domain/
│  ├─ mod.rs
│  ├─ <agregado>.rs       # agregado + invariantes
│  └─ <value_object>.rs   # VO con constructor privado/factoría -> AppResult
└─ application/
   ├─ mod.rs
   ├─ ports.rs            # traits pequeños, uno por responsabilidad
   ├─ dto.rs              # mapeo dominio -> contrato (sin lógica de negocio)
   └─ <caso_de_uso>.rs    # un handler por mensaje
```

- `domain` no conoce `serde`, `Ctx`, `Bus`, reloj, drivers ni el contrato.
- `application` conoce dominio, contrato y sus puertos; nunca infraestructura.
- Un contexto no importa el dominio de otro: se comunica por IDs, DTOs o eventos.
- Los handlers son finos: validan la entrada, orquestan puertos y mapean a DTO. La regla vive en el dominio.
- `pub` solo para la API del contexto; el resto `pub(crate)`.

Contrato: un módulo por contexto (`connection`, `catalog`, `query`, `health`, `backup`, `advisor`…), con DTOs planos
y mensajes CQRS. Motors: un módulo por motor + routers. Infra: un adaptador por archivo. UI:
`features/<feature>/{mod.rs, model.rs, view.rs, state.rs}`, con `model` puro y testeable.

## Shared kernel

`crates/arka-db-core/src/shared/` es deliberadamente pequeño y **sin reglas de negocio**:

| Pieza | Para qué |
|---|---|
| `AppResult`, `DomainError` | Errores con `code` estable, mensaje y detalles redactados |
| `Bus`, `Handler` | Registro y despacho CQRS; un handler por mensaje |
| `Ctx`, `EventSink`, `CancelToken` | Streaming y cancelación cooperativa |
| `Clock`, `Timestamp` | Tiempo inyectado; el dominio no lee el reloj |
| `IdGenerator` | IDs inyectados; el dominio no usa UUID directamente |
| `Page` | Paginación común de read models |
| `ValueObject` | Helper de validación de VOs |

Reglas:
- Nada específico de un contexto (`ConnectionId`, `SqlStatement`, `HealthSnapshot`…) vive en `shared`.
- Si una pieza solo la usan dos contextos, se queda en uno y se expone por su API; no se sube a `shared` por comodidad.
- `shared` no depende de infraestructura ni de motores; solo de `arka-db-contract`.
- Un tipo compartido con invariantes sigue siendo un VO con factoría, no un `struct` público con campos mutables.

## Bounded contexts

| Contexto | Responsabilidad | Agregados / modelos clave |
|---|---|---|
| `connections` | Perfiles, credenciales, grupos, entornos, salud | `ConnectionProfile`, `ConnectionGroup`, `Endpoint`, `Environment` (`development`/`test`/`staging`/`production` + etiqueta), `ReadOnlyPolicy` |
| `catalog` | Introspección y metadatos normalizados | `CatalogSnapshot`, `DbObject`, `Table`, `Column`, `Index`, `Constraint`, `Routine` |
| `map` | Read model del inicio: estado de servidores y bases | `ServerMap`, `ServerNode`, `DatabaseNode`, `ServerStatus` |
| `health` | Salud, conexiones, tamaño, actividad, sesiones y bloqueos | `HealthSnapshot`, `ConnectionStats`, `QueryActivity`, `LockInfo`, `SizeStat` |
| `schema` | Grafo ER, relaciones, selección/foco, DDL, diff y migraciones | `SchemaGraph`, `Relation`, `Cardinality`, `SchemaSelection`, `SchemaDiff`, `MigrationPlan` |
| `query` | Editor, ejecución, resultados, planes, historial | `QuerySession`, `SqlStatement`, `QueryResult`, `ExecutionPlan` |
| `data` | Navegación y edición de filas | `DataPage`, `RowDraft`, `CellChange`, `OptimisticLock` |
| `keyvalue` | Redis: keyspace, claves, TTL, consola | `RedisKey`, `KeyValue`, `Namespace`, `KeyTtl` |
| `backup` | Dumps, restauración, copias programadas y retención | `BackupJob`, `DumpRequest`, `BackupArtifact`, `RestorePlan` |
| `drivers` | Catálogo de motores, protocolos y capacidades | `DriverDescriptor`, `EngineFamily`, `EngineCapabilities`, `DriverStatus` |
| `advisor` | Optimización: reglas, evidencia y propuestas | `OptimizationReport`, `OptimizationFinding`, `IndexCandidate`, `QuerySample` |
| `workspace` | Pestañas, disposición, favoritos, consultas guardadas | `WorkspaceLayout`, `Tab`, `SavedQuery`, `RecentObject` |
| `assistant` | IA opcional multi-proveedor | `AiProviderConfig`, `PromptContext`, `Suggestion` |
| `audit` | Registro de acciones y consultas | `AuditEntry`, `AuditFilter` |

Relaciones (context map):
- `connections` es **upstream compartido** (identidad, perfil, secretos resueltos, solo lectura) y `catalog` publica
  `CatalogSnapshot` como lenguaje publicado; `query`, `catalog`, `map` y `assistant` pueden consumirlos. Cualquier
  otro cruce de dominios exige ADR. Ver [ADR-0016](../adr/0016-mapa-de-contextos.md).
- `map` es **downstream** de `connections` y `catalog` (read model, *conformist*).
- `schema` consume `CatalogSnapshot` y produce `SchemaGraph` y `SchemaDiff`; no conoce drivers.
- `query` consume `CatalogSnapshot` para autocompletado; `data` consume `query` para paginar.
- `keyvalue` es independiente; comparte el puerto de conexión y el de ejecución de comandos.
- `assistant` es genérico: recibe contexto (esquema, SQL, plan) y devuelve sugerencias; no conoce motores.
- `audit` se alimenta de eventos de `query`, `data` y `schema`.

## CQRS

```rust
pub trait Message: Serialize + DeserializeOwned + Send + 'static {
    const TYPE: &'static str;          // p. ej. "query.execute"
    const KIND: MessageKind;           // Query | Command
    type Output: Serialize + DeserializeOwned;
}

#[async_trait]
pub trait Handler<M: Message>: Send + Sync {
    async fn handle(&self, msg: M, ctx: &Ctx) -> AppResult<M::Output>;
}
```

- `Bus::register::<M, _>(handler)` (un handler por mensaje; duplicados = pánico en arranque).
- `dispatch_json(kind, type, payload, ctx)` valida que el tipo exista y sea de la clase indicada.
- **Commands** mutan y devuelven `()` o un id; **queries** devuelven DTOs y no mutan. `data.apply`,
  `schema.apply_migration` y `redis.command` devuelven un recibo de comando cerrado
  ([ADR-0018](../adr/0018-recibos-de-comando.md)).
- `Ctx` lleva streaming (`ctx.emit(chunk)` → `tauri::ipc::Channel`) y cancelación cooperativa
  (`cancel_stream` → `ctx.is_cancelled()`).
- Middlewares del bus para auditoría y tiempos.

### Flujo de una consulta
```
UI ─▶ invoke("dispatch_stream", {type:"query.execute", payload}) ─▶ ipc
   ─▶ Bus ─▶ ExecuteQueryHandler ─▶ SqlStatement::parse() (dominio valida)
   ─▶ QueryExecutor::execute() (puerto) ─▶ PostgresDriver (tokio-postgres)
   ─▶ RowBatch ─▶ ctx.emit() ─▶ UI pinta filas
   ─▶ QueryFinished (evento) ─▶ proyección historial/auditoría ─▶ UI refresca
```

### Flujo de un command destructivo
```
UI ─▶ invoke("dispatch", {type:"schema.apply_migration", payload}) ─▶ Bus
   ─▶ ApplyMigrationHandler ─▶ MigrationPlan (dominio valida riesgo)
   ─▶ SchemaWriter::apply() (puerto) ─▶ driver ─▶ transacción
   ─▶ MigrationApplied (evento) ─▶ auditoría + refresco de catálogo + mapa
```

## Puertos principales

| Puerto | Contexto | Adaptador(es) |
|---|---|---|
| `ConnectionTester` | connections | `PostgresTester`, `MySqlTester`, `SqliteTester`, `RedisTester` |
| `SecretStore` | connections | `KeyringSecretStore` (llavero del sistema) |
| `CatalogReader` | catalog | `PostgresCatalog`, `InfluxDbCatalog`, `MySqlCatalog`, `SqliteCatalog`, `RedisCatalog` |
| `QueryExecutor` | query | `PostgresExecutor`, `MySqlExecutor`, `SqliteExecutor`, `RedisExecutor` |
| `QueryCanceller` | query | Cancel token por driver (`pg_cancel`, `KILL QUERY`, `sqlite3_interrupt`) |
| `ExplainReader` | query | `PostgresExplain`, `MySqlExplain`, `SqliteExplain` |
| `SchemaWriter` | schema | DDL por dialecto + transacciones |
| `DataWriter` | data | `INSERT`/`UPDATE`/`DELETE` parametrizados |
| `KeyValueReader/Writer` | keyvalue | `RedisKeyspace` |
| `BackupRunner` / `RestoreRunner` | backup | `PgDumpRunner`, `MySqlDumpRunner`, `SqliteBackupRunner` (nativos o binarios externos) |
| `DriverRegistry` | drivers | Registro estático en `arka-db-engines`; descriptores por motor y protocolo |
| `HealthReader` | health | `PgHealth`, `MySqlHealth`, `SqliteHealth`, `RedisHealth` |
| `QueryStatsReader` | health | `PgQueryStats`, `MySqlQueryStats`, `RedisSlowLog`, historial local |
| `AdvisorCollector` / `OptimizationRules` | advisor | Estadísticas + esquema + historial; reglas locales; `AiAdvisor` opcional |
| `MapReader` | map | Proyección SQLite + salud en vivo |
| `WorkspaceStore<T>` | workspace | `JsonDocumentStore` / SQLite con escritura atómica |
| `AiCompletionPort` | assistant | `OpenRouterProvider`, `AnthropicProvider`, `OpenAIProvider`, `OllamaProvider` |
| `AuditStore` | audit | SQLite con retención y redacción |
| `Clock` / `IdGenerator` | shared | Inyectados; nunca `Utc::now()` en dominio |

## Reglas de arquitectura obligatorias y verificación

> **Bloqueantes.** No son recomendaciones. Un PR que las viole se rechaza aunque funcione.

### Regla de dependencias
```
arka-db-app ──► arka-db-infra ──► arka-db-core (application) ──► arka-db-core (domain)
      │                ├──► arka-db-engines
      │                └──► arka-db-platform
      └──────────────────────► arka-db-core (application)
arka-db-ui ──► arka-db-contract
```

- `domain`: prohibido `tokio`, `sqlx`, `rusqlite`, `redis`, `reqwest`, `tauri`, `serde`, `std::fs`, `std::process`,
  `std::net`, `std::env`, reloj del sistema.
- `application`: prohibido importar `arka-db-infra`, `arka-db-engines`, `arka-db-app`, `tauri` o drivers.
- `infra` y `engines`: implementan puertos; sin reglas de negocio.
- `app`: único composition root; único lugar con implementaciones concretas.
- `ui`: solo `arka-db-contract`; prohibido importar el núcleo, drivers, SQLite o red. Es un crate Rust/WASM
  (Leptos + Trunk) y no introduce Node, TypeScript ni JavaScript escrito a mano.

### Verificación automática
| Test | Qué comprueba | Bloquea |
|---|---|---|
| `crates/arka-db-core/tests/architecture.rs` | Grafo de crates, imports prohibidos, dominio sin E/S/async/reloj/serde, aplicación sin infraestructura, UI Rust sin Node | Sí |
| `crates/arka-db-core/tests/cqrs.rs` | Commands mutan y devuelven `()`/id; queries no mutan; un handler por mensaje | Sí |
| `crates/arka-db-infra/tests/contract/*` | Cada adaptador cumple su puerto | Sí |
| `cargo clippy --workspace --all-targets -- -D warnings` | Lints y `unwrap`/`panic` fuera de tests | Sí |
| `cargo llvm-cov` | Dominio + aplicación ≥ 90 % | Sí |
| `cargo deny check` | Licencias y dependencias | Sí |

Si necesitas algo que el test prohíbe, la respuesta es **un puerto nuevo**, no una excepción en el test.

### CQRS obligatorio
- Commands: `Result<() | Id>`, mutan, validan invariantes.
- Queries: `Result<Dto>`, no mutan, no abren transacciones de escritura.
- Un handler por mensaje; los buses son la única entrada desde la UI.
- La UI no compone consultas SQL de negocio ni hace `JOIN`s; pide read models.

### DDD obligatorio
- VOs inmutables con validación en constructor; agregados con invariantes.
- IDs entre contextos; no referencias directas a agregados de otro contexto.
- Eventos de dominio en pasado (`QueryFinished`, `MigrationApplied`).
- Lenguaje ubicuo en [04](04-modelo-de-dominio.md).

### SOLID obligatorio
- **S**: un handler = un caso de uso; un componente = una responsabilidad.
- **O**: motor/proveedor nuevo = adaptador nuevo, sin tocar el núcleo.
- **L**: contract tests compartidos por puerto.
- **I**: puertos pequeños; prohibido un gateway omnicomprensivo.
- **D**: traits en aplicación; implementaciones en infraestructura; wiring en `app`.

## Estructura de carpetas prevista

```
Cargo.toml
crates/
├─ arka-db-contract/          # mensajes CQRS y DTOs
├─ arka-db-core/              # dominio + aplicación (sin E/S)
│  ├─ src/shared/             # Result, DomainError, Bus, Ctx, Clock, IdGenerator
│  ├─ src/{connections,catalog,map,schema,query,data,keyvalue,workspace,assistant,audit}/
│  │  ├─ domain/
│  │  └─ application/
│  └─ tests/architecture.rs
├─ arka-db-infra/             # repos SQLite, llavero, SSH/TLS, pool, proyecciones
├─ arka-db-engines/           # postgres, mysql, sqlite, redis, sqlserver, mongodb
└─ arka-db-platform/          # FFI del sistema (si hace falta)
app/                          # Tauri: main.rs, wiring.rs, ipc.rs, events.rs
ui/                           # Rust: Leptos CSR, features, design-system, ipc, styles
docs/                         # SDD, ADR, brand, research
```

## Datos locales

- SQLite en el directorio de datos de la app: perfiles (sin secretos), grupos, ajustes, disposición, historial,
  consultas guardadas, instantáneas de catálogo y auditoría.
- Migraciones versionadas y escritura atómica; copia de seguridad antes de migrar.
- Perfiles, historial y ajustes abren conexiones propias al mismo fichero y los comandos Tauri corren en paralelo.
  Todas pasan por `arka_db_infra::local_store::open`, que aplica `journal_mode = WAL`, `busy_timeout = 5000 ms`,
  `synchronous = NORMAL` y `foreign_keys = ON`. Las escrituras compuestas (perfil + opciones, historial +
  retención + auditoría, lote de ajustes) van en una transacción (#43).
- Los secretos **nunca** se escriben en SQLite; solo referencias al llavero.
- Exportación/importación de ajustes y conexiones sin secretos por defecto.

## Seguridad (resumen)

- Tauri con CSP estricta (incluye `wasm-unsafe-eval`), `freezePrototype` y capabilities mínimas.
- IPC solo acepta mensajes registrados en el bus y de la clase correcta.
- Credenciales en el llavero; logs y auditoría redactados.
- Producción en solo lectura; destructivo con wizard y confirmación tipada.
- SQL generado con identificadores citados y valores parametrizados.
- Sin shell; procesos externos con args en array (si algún día hay CLI opcional).

## Decisiones clave
- [ADR-0001](../adr/0001-tauri-rust-react.md) Tauri 2 + Rust + React 19 (UI sustituida por ADR-0010).
- [ADR-0002](../adr/0002-motores-nativos-rust.md) Drivers nativos; sin JVM/JDBC.
- [ADR-0003](../adr/0003-cqrs-ddd-solid-obligatorios.md) CQRS, DDD y SOLID obligatorios y verificados.
- [ADR-0004](../adr/0004-mapa-y-grafo.md) Mapa de inicio sin aristas + grafo ER secundario.
- [ADR-0005](../adr/0005-ejecucion-streaming-cancelacion.md) Streaming, backpressure y cancelación.
- [ADR-0006](../adr/0006-reutilizacion-dbeaver-cloudbeaver.md) Reutilización Apache-2.0 con atribución.
- [ADR-0007](../adr/0007-seguridad-credenciales-modo-lectura.md) Llavero, solo lectura y guardia de producción.
- [ADR-0008](../adr/0008-asistente-ia-opcional.md) IA opcional multi-proveedor.
- [ADR-0009](../adr/0009-marca-y-tema-calido.md) Marca y tema cálido derivados del logo.
- [ADR-0010](../adr/0010-ui-en-rust.md) UI en Rust con Tauri 2 + Leptos (sustituye la UI de ADR-0001).
- [Índice de ADRs](../adr/README.md).
