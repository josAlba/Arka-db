# 04 · Modelo de dominio

## Lenguaje ubicuo

| Término | Significado en Arka DB | Código |
|---|---|---|
| Servidor | Perfil de conexión con un motor, host y credenciales referenciadas | `ConnectionProfile`, `ServerId` |
| Conexión | Sesión abierta contra un servidor | `ConnectionSession` |
| Motor | Tecnología del servidor (PostgreSQL, MySQL, MariaDB, SQLite, Redis…) | `EngineKind` |
| Entorno | Contexto operativo de una conexión (`dev`, `staging`, `prod`) | `Environment` |
| Catálogo | Metadatos normalizados de una base de datos | `CatalogSnapshot` |
| Objeto | Cualquier entidad del catálogo (tabla, vista, rutina…) | `DbObject` |
| Tabla | Relación con columnas y claves | `Table` |
| Columna | Atributo tipado de una tabla o vista | `Column` |
| Relación | Clave foránea o dependencia entre objetos | `Relation` |
| Mapa | Pantalla de inicio: servidores y bases, **sin aristas** | `ServerMap` |
| Nodo de servidor | Tarjeta de un servidor en el mapa | `ServerNode` |
| Nodo de base | Tarjeta/chip de una base en el mapa | `DatabaseNode` |
| Esquema | Vista ER con tablas y relaciones | `SchemaGraph` |
| Arista | Conexión entre dos nodos del esquema ER | `GraphEdge` |
| Consulta | Sesión de edición/ejecución SQL | `QuerySession` |
| Sentencia | Fragmento SQL ejecutable | `SqlStatement` |
| Resultado | Filas, columnas y mensajes de una ejecución | `QueryResult` |
| Lote | Bloque de filas que llega por streaming | `RowBatch` |
| Plan | Plan de ejecución del motor | `ExecutionPlan` |
| Migración | Cambio de esquema planificado | `MigrationPlan` |
| Instantánea | Foto del catálogo sin datos | `CatalogSnapshot` |
| Espacio de trabajo | Pestañas, disposición y preferencias | `Workspace` |
| Solo lectura | Política que prohíbe mutaciones | `ReadOnlyPolicy` |
| Auditoría | Registro de acciones que mutan | `AuditEntry` |

## Shared kernel
- `Result<T, E = DomainError>` — `ok(value)` / `fail(error)`; sin excepciones para errores de negocio.
- `DomainError` — `code` estable (`query.cancelled`, `schema.breaking-change`), `message`, `details`.
- `ValueObject<T>` — igualdad estructural, inmutable.
- `Clock` e `IdGenerator` — inyectados; el dominio nunca lee la hora del sistema ni genera UUIDs.
- `Page<T>` — `items`, `nextCursor`, `total?` para read models paginados.

## connections

### `EngineKind` (VO)
```rust
pub enum EngineKind {
    Postgres,
    MySql,
    MariaDb,
    Sqlite,
    Redis,
    SqlServer,   // P1
    MongoDb,     // P1
}
```
- `default_port()`, `display_name()`, `capabilities()`.
- Un adaptador se registra por `EngineKind`; añadir un motor no modifica el dominio.

### `Endpoint` (VO)
- `host` (no vacío, sin `\0`), `port` (1..65535), `database?`, `schema?`.
- `is_local()` para SQLite y hosts locales.
- Normaliza IPv4/IPv6 y nombres; rechaza espacios y esquemas desconocidos.

### `CredentialsRef` (VO)
- Referencia opaca al llavero (`SecretRef`), nunca el secreto.
- `user` puede ser visible; `password`/`passphrase` solo por referencia.
- `method ∈ {password, key_file, agent, none}`.

### `SshTunnel` (VO)
- `host`, `port` (22), `user`, `auth: CredentialsRef`, `host_key_fingerprint?`.
- `TlsMode ∈ {disable, prefer, require, verify_ca, verify_full}` + certificados opcionales.
- La huella se confirma TOFU y se guarda; si cambia, se bloquea y se avisa.

### `Environment` (VO)
- Valores por defecto: `Development | Test | Staging | Production`.
- `label: Option<EnvironmentLabel>` (≤ 32, trim, sin controles) para etiquetas como «QA» o «Preproducción».
- `Production` implica `ReadOnlyPolicy::Locked` por defecto; la etiqueta no cambia la semántica.
- `badge_color()` semántico; nunca se usa como color de toda la tarjeta.
- `read_only_override: Option<bool>` en el perfil permite marcar una conexión de desarrollo/test como solo lectura;
  en producción no puede desbloquearse sin confirmación tipada y el desbloqueo de sesión.

### `ConnectionProfile` (agregado)
```rust
pub struct ConnectionProfile {
    id: ConnectionId,
    name: ConnectionName,          // único por grupo, 1..80
    engine: EngineKind,
    endpoint: Endpoint,
    credentials: CredentialsRef,
    tunnel: Option<SshTunnel>,
    environment: Environment,
    group: Option<GroupId>,
    color: IdentityColor,
    read_only: ReadOnlyPolicy,
    read_only_override: Option<bool>,
    pool: PoolSettings,
    version: u64,
}
```
- Invariantes: nombre no vacío y único en el grupo; `port` válido; `prod` no puede estar en `ReadWrite` sin
  confirmación explícita; SQLite exige ruta local; Redis no exige base.
- Operaciones: `create`, `update`, `lock`, `unlock(confirmation)`, `touch`, `mark_health`.
- Eventos: `ConnectionCreated`, `ConnectionUpdated`, `ConnectionLocked`, `ConnectionUnlocked`.

### `ConnectionGroup` (agregado)
- `id`, `name` (único, ≤ 40), `color`, `icon`, `order`.
- Borrar un grupo deja sus servidores sin grupo; no borra conexiones.
- `ConnectionProfile` referencia `GroupId`, no el agregado.

### `PoolSettings` (VO)
- `max_connections` (1..64, por defecto 5), `min_idle`, `connect_timeout`, `idle_timeout`, `statement_timeout`.
- Validación: `min_idle ≤ max_connections`; timeouts > 0.

## catalog

### `CatalogSnapshot` (agregado de lectura)
```rust
pub struct CatalogSnapshot {
    connection: ConnectionId,
    engine: EngineKind,
    server_version: ServerVersion,
    databases: Vec<Database>,
    refreshed_at: Timestamp,
    state: CatalogState,           // Fresh | Stale | Refreshing | Error
}
```
- `Database { name, schemas: Vec<Schema>, size_bytes? }`
- `Schema { name, tables, views, routines, sequences, types }`
- `Table { name, kind: TableKind, columns, primary_key, indexes, foreign_keys, checks, triggers, comment? }`
- `Column { name, ordinal, data_type, nullable, default?, is_primary_key, is_unique, comment? }`
- `Index { name, columns, unique, method?, predicate? }`
- `ForeignKey { name, columns, referenced_table, referenced_columns, on_delete, on_update }`
- `Routine { name, kind: Function | Procedure, signature, language?, return_type? }`
- `Trigger { name, table, timing, event, definition }`
- `Sequence { name, start, increment, current? }`
- `UserType { name, kind: Enum | Domain | Composite, values? }`

### Reglas
- El catálogo normaliza nombres y tipos entre motores; lo que no existe se representa como `None`, no como error.
- Las capacidades no soportadas se ocultan en la UI; el dominio no inventa datos.
- El catálogo es **inmutable** una vez construido; se reemplaza por una nueva instantánea.

## map (inicio)

### `ServerMap` (read model)
```rust
pub struct ServerMap {
    servers: Vec<ServerNode>,
    groups: Vec<MapGroup>,
    generated_at: Timestamp,
}
```

### `ServerNode`
```rust
pub struct ServerNode {
    id: ConnectionId,
    name: String,
    engine: EngineKind,
    environment: Environment,
    health: ServerHealth,
    status: ServerStatus,
    latency_ms: Option<u32>,
    databases: Vec<DatabaseNode>,
    active_queries: u32,
    slow_queries: u32,
    read_only: bool,
    last_error: Option<String>,
    position: Option<NodePosition>,
}
```

### `DatabaseNode`
- `name`, `size_bytes?`, `tables`, `active_queries`, `locks`, `status`.
- Pertenece visualmente a su servidor; **no hay arista**.

### `ServerStatus`
```rust
pub enum ServerStatus {
    Online, Connecting, Querying, Idle, Slow,
    ReadOnly, Error, Offline, Disabled,
}
```
- `severity()` para ordenar y agregar; `is_actionable()`.
- El color de identidad no cambia con el estado; la UI usa insignia + texto + patrón.

### Invariantes del mapa
- Un servidor aparece **una vez**; sus bases aparecen dentro o junto a él.
- **Cero aristas** en el mapa. Si un layout intenta dibujar una, es un bug de UI, no una feature.
- La disposición guardada no puede solapar nodos; lo nuevo se coloca en el primer hueco razonable.
- La columna izquierda y el mapa comparten el mismo `ConnectionId` seleccionado.

## health

### `HealthSnapshot`
- `connection`, `engine`, `captured_at`, `status`, `latency_ms`, `server_version`, `uptime_seconds`.
- `connections: ConnectionStats`, `activity: QueryActivity`, `sizes: Vec<SizeStat>`, `locks: Vec<LockInfo>`,
  `cache: Option<CacheStats>`, `unavailable: Vec<MetricGap>`.
- Invariantes: lo que el motor/usuario no permite medir se declara en `unavailable`; nunca se inventa un valor.

### `ConnectionStats`
- `current`, `max`, `active`, `idle`, `idle_in_transaction`, `rejected`, `aborted`.

### `QueryActivity`
- `active`, `slow`, `transactions`, `commits`, `rollbacks`, `deadlocks`, `rows_read`, `rows_written`.

### `SizeStat`
- `scope: Database | Table | Index | Wal | Temp`, `name`, `bytes`, `growth_bytes?`.

### `LockInfo`
- `pid`, `user?`, `relation?`, `mode`, `granted`, `blocking_pid?`, `query_redacted?`, `wait_ms?`.

### `CacheStats`
- `hit_ratio`, `blocks_hit`, `blocks_read`.

### `MetricGap`
- `metric`, `reason` (`permission`, `unsupported`, `timeout`), `message`.

### `QueryStat`
- `fingerprint`, `sql_redacted`, `calls`, `total_ms`, `mean_ms`, `max_ms`, `rows`, `user?`, `database?`,
  `first_seen?`, `last_seen?`, `source: Activity | Statements | SlowLog | LocalHistory`.
- Invariantes: el SQL se guarda redactado; nunca se incluyen filas ni valores; `mean_ms` se deriva de `total_ms/calls`
  si el motor no lo da.

### `HealthHistory`
- Ventana de 5 minutos: `latency: Vec<(Timestamp, u32)>`, `connections: Vec<(Timestamp, u32)>`,
  `active_queries: Vec<(Timestamp, u32)>`.

## schema (ERD)

### `SchemaGraph` (agregado de lectura)
```rust
pub struct SchemaGraph {
    connection: ConnectionId,
    database: String,
    schema: String,
    nodes: Vec<GraphNode>,
    edges: Vec<GraphEdge>,
    generated_at: Timestamp,
}
```

### `GraphNode`
- `id: ObjectId`, `kind: Table | View | MaterializedView | Routine`, `label`, `columns`,
  `position?`, `pinned`, `collapsed`, `size`.
- `ObjectId` es estable: `connection + database + schema + object`.

### `GraphEdge`
- `id`, `from: ObjectId`, `to: ObjectId`, `kind: ForeignKey | ViewDependency | RoutineDependency`,
  `cardinality: OneToOne | OneToMany | ManyToMany`, `label?`, `columns: Vec<(String, String)>`.
- `Cardinality` display: `1:1`, `1:N`, `N:M` (la UI acepta `1:m` y `m:m` como sinónimos).
- `direction: Outgoing | Incoming` para pintar la flecha y el tooltip (`orders.customer_id → customers.id`).
- Varias FK entre las mismas tablas se agrupan o se dibujan en paralelo (`parallelIndex`).

### `TableListItem` (read model de la columna izquierda)
- `object: ObjectId`, `name`, `kind: Table | View | MaterializedView`, `schema`, `rows_estimate?`,
  `has_relations: bool`, `selected: bool`, `relation: Selected | Related | Unrelated`.
- La lista se ordena por nombre y se agrupa por esquema; el filtro es de UI, no de dominio.

### `SchemaSelection` (VO)
- `primary: Option<ObjectId>`, `additional: Vec<ObjectId>`.
- `highlight(selection, graph) -> GraphHighlight`:
  - `selected: Set<ObjectId>` (naranja intenso),
  - `related: Set<ObjectId>` (naranja suave, vecinos a 1 salto),
  - `unrelated: Set<ObjectId>` (gris),
  - `visible_edges: Set<EdgeId>` (solo las del vecindario).
- Invariantes: `primary` está en `selected`; `related` y `unrelated` son disjuntos; `selected` y `related` son
  disjuntos; si no hay selección, todos son `Unrelated` y se ven todas las aristas.
- El cálculo es **puro y determinista**, con tests de propiedad; no toca la UI ni el driver.

### `GraphLayout` (servicio de dominio)
- Entrada: `SchemaGraph`, `LayoutMode`, `GraphScope`, `GraphFilter`.
- Salida: posiciones deterministas y segmentos.
- Modos: `Hierarchical | Force | Radial | Grid | Manual`.
- Invariantes: nodos sin solapamiento; aristas dentro del viewport; mismo input → mismo output (salvo `Force`
  con semilla fija). El layout corre fuera del dominio si necesita CPU (worker), pero la **política** de qué
  mostrar es del dominio.

### `GraphScope`
- `WholeSchema | Focus { center, depth } | Selection { ids } | Filtered { filter }`.
- `GraphFilter`: texto, solo tablas/vistas, con/sin relaciones, esquema, profundidad.

### `SchemaDiff`
- `from`, `to`, `changes: Vec<ObjectChange>`.
- `ObjectChange { object, kind: Added | Removed | Modified, details }`.
- `MigrationPlan { steps: Vec<MigrationStep>, risk: RiskLevel, destructive: bool }`.
- `MigrationStep { order, up_sql, down_sql?, risk, impact: Vec<ImpactRef> }`.

## query

### `QuerySession` (agregado)
```rust
pub struct QuerySession {
    id: QuerySessionId,
    connection: ConnectionId,
    statements: Vec<SqlStatement>,
    state: SessionState,
    transaction: TransactionState,
}
```
- `SessionState ∈ {Idle, Running, Cancelling, Failed, Closed}`.
- `TransactionState ∈ {None, Active, Failed}`.
- Invariantes: no se ejecuta una sentencia si la sesión está cerrada; cancelar deja la sesión en `Idle` o `Failed`
  según el motor; una transacción fallida no se reutiliza sin `ROLLBACK`.

### `SqlStatement` (VO)
- `text` no vacío, `kind: Select | Insert | Update | Delete | Ddl | Other`, `parameters: Vec<Parameter>`.
- `is_destructive()`: `DROP`, `TRUNCATE`, `DELETE` sin `WHERE`, `ALTER` destructivo, `UPDATE` sin `WHERE`,
  `FLUSHALL` en Redis. La detección es conservadora: ante duda, pide confirmación.
- `qualified_tables()` para impacto y auditoría (parser best-effort; si falla, se marca `unknown`).

### `QueryResult`
- `columns: Vec<ColumnMeta>`, `batches: Vec<RowBatch>`, `messages`, `affected_rows?`, `duration_ms`,
  `plan: Option<ExecutionPlan>`, `phases: Vec<PhaseTiming>`, `state`.
- `RowBatch { rows: Vec<Vec<CellValue>>, index }`.
- `PhaseTiming { phase: Connect | Prepare | Send | Execute | FirstRow | Stream | Finish,
  status: Pending | Running | Done | Skipped | Failed, duration_ms?, detail?, started_at }`.
  El total es `duration_ms`; una fase no medida es `Skipped` con motivo, nunca `0`.
- `SqlStatement` gana un `range: Range<usize>` (offsets sobre el texto enviado) y un servicio de dominio
  `split_statements(text)` que respeta cadenas, comentarios, backticks y `$tag$`. No divide por `;` dentro de ellos.
- `StatementExecution { index, range, state: Pending | Running | Ok | Error | Skipped | Cancelled,
  duration_ms?, rows?, affected_rows?, error? }`; forma parte del `QueryResult` y del resumen.
- Invariantes: una sentencia `Error` detiene las siguientes salvo `continue_on_error`; las omitidas nunca se ejecutan;
  el rango siempre cae dentro del texto enviado.
- `CellValue ∈ {Null, Bool, Int, Float, Decimal, Text, Bytes, Date, Time, Timestamp, Json, Array, Geo}`.
- Los valores se serializan sin perder precisión (decimal como string, timestamp con zona).

### `ExecutionPlan`
- `nodes: Vec<PlanNode>`, `edges: Vec<PlanEdge>`, `total_cost`, `actual_time_ms?`.
- `PlanNode { id, op, relation?, cost, rows_estimated, rows_actual?, time_ms?, loops?, details }`.
- `PlanEdge { from, to, rows?, width? }`.
- El plan se normaliza entre motores; lo que no exista queda `None`.

### `QueryHistoryEntry` (proyección)
- `id`, `connection`, `sql` (redactado opcional), `started_at`, `duration_ms`, `rows`, `state`, `error?`, `plan?`.

## data

### `DataPage` (read model)
- `table`, `columns`, `rows`, `next_cursor?`, `total?`, `filter`, `sort`.

### `RowDraft` (agregado)
- `table`, `primary_key`, `original: Row`, `changes: Vec<CellChange>`, `state: Clean | Dirty | Applying | Conflict`.
- `CellChange { column, old, new }`.
- Invariantes: solo se edita con PK (o clave única); el `WHERE` se construye con la PK original; conflicto si la fila
  cambió (`version`/`updated_at`/hash).

### `OptimisticLock`
- `ByPrimaryKey | ByVersionColumn | ByUpdatedAt | None`.
- `None` ⇒ edición deshabilitada (solo lectura) con explicación.

## keyvalue (Redis)

### `RedisKey` / `KeyValue`
- `RedisKey { name, kind: String|Hash|List|Set|ZSet|Stream, ttl_ms?, size_bytes?, encoding? }`.
- `KeyValue` varía por tipo; se modela como enum.
- `Namespace { prefix, keys, bytes, avg_ttl_ms }`.

### Reglas
- `SCAN` por cursor; nunca `KEYS *` en producción.
- Las mutaciones respetan `ReadOnlyPolicy`; `FLUSHALL`/`FLUSHDB` exigen confirmación tipada.

## backup

### `DumpRequest` (VO)
- `connection`, `scope: Database | Schema | Tables(Vec<QualifiedName>)`, `content: SchemaOnly | DataOnly | SchemaAndData`,
  `format: Sql | PostgresCustom | SqliteFile`, `destination: PathBuf`.
- Invariantes: ruta con forma válida y extensión coherente con el formato, nunca sobrescribir sin confirmación.
  La comprobación de que el destino es escribible y la creación del temporal son responsabilidad del adaptador; el
  dominio no toca el sistema de archivos.

### `BackupJob` (agregado)
- `id`, `request`, `state: Queued | Running | Cancelling | Done | Failed`, `artifact?`, `started_at`, `duration_ms`,
  `bytes`, `checksum`, `error?`.
- Invariantes: un job cancelado elimina el archivo temporal; `Done` exige checksum; nunca guarda credenciales.

### `BackupArtifact`
- `path`, `format`, `bytes`, `sha256`, `created_at`, `engine`, `database`, `schema_only`.

### `RestorePlan`
- `source`, `target`, `objects: Vec<RestoreObject>`, `risk: RiskLevel`, `destructive: bool`, `pre_backup?`.
- `RestoreObject { qualified_name, kind, action: Create | Replace | Drop }`.
- Invariantes: en producción exige confirmación tipada y copia previa por defecto; si el motor no permite transacción,
  el plan lo declara y muestra los pasos.

## advisor

### `OptimizationReport`
- `generated_at`, `window`, `sources: Vec<AdvisorSource>`, `unavailable: Vec<MetricGap>`,
  `findings: Vec<OptimizationFinding>`, `summary`.
- Invariantes: todo hallazgo cita evidencia; nunca se ejecuta DDL; el informe es inmutable una vez generado.

### `OptimizationFinding`
- `id`, `kind: MissingIndex | UnusedIndex | RepeatedQuery | SlowQuery | SelectStar | MissingPrimaryKey |
  UnusedPredicate | StaleStats`, `severity: Info | Warning | Critical`, `confidence: Low | Medium | High`,
  `table?`, `columns`, `evidence: Vec<EvidenceRef>`, `suggested_sql?`, `explanation`, `source`.
- Invariantes: `suggested_sql` es una propuesta; en producción se marca destructivo si aplica.

### `IndexCandidate`
- `table`, `columns` (en orden), `reason`, `seq_scans`, `seq_tup_read`, `estimated_rows`, `existing_indexes`,
  `proposed_sql`, `confidence`.

### `QuerySample`
- `fingerprint`, `sql_redacted`, `calls`, `mean_ms`, `max_ms`, `rows`, `first_seen`, `last_seen`, `source`.

### `AdvisorSource`
- `EngineStats | Schema | LocalHistory | ExplainPlan | Ai`.

## workspace

### `Workspace` (agregado)
- `tabs: Vec<Tab>`, `active_tab`, `layout: WorkspaceLayout`, `recents`, `favorites`.
- `Tab { id, kind: Server | Database | Schema | Query | Data | Settings, connection?, object?, title, dirty }`.
- `WorkspaceLayout { map_mode, map_positions, schema_layouts, panel_sizes, theme }`.
- Persistencia local; nunca en la nube.

### `SavedQuery` (agregado)
- `id`, `name` (único por carpeta), `folder?`, `connection?`, `sql`, `tags`, `created_at`, `updated_at`.
- Exportable sin secretos.

## assistant

### `AiProviderConfig`
- `kind ∈ {openrouter, anthropic, openai, ollama}`, `model`, `base_url?` (solo https, salvo Ollama local),
  `has_api_key`.
- La clave vive en `SecretStore` bajo `ai.<kind>.apiKey`; el dominio solo ve `has_api_key`.

### `PromptContext`
- `engine`, `dialect`, `schema_summary`, `selected_objects`, `current_sql`, `plan?`, `user_question`.
- `token_budget`; se recorta primero el contexto menos relevante y se indica en el prompt (nunca en silencio).

### `Suggestion`
- `kind: NlToSql | Explain | Optimize | SchemaAnswer | MigrationDraft`, `text`, `sql?`, `citations?`.
- La UI la muestra como diff/sugerencia; **nunca** se ejecuta automáticamente.

## Eventos de dominio (v1)
`ConnectionCreated`, `ConnectionUpdated`, `ConnectionLocked`, `ConnectionUnlocked`, `CatalogRefreshed`,
`ServerHealthChanged`, `QueryStarted`, `QueryBatchReceived`, `QueryFinished`, `QueryCancelled`, `QueryFailed`,
`RowDraftApplied`, `SchemaDiffComputed`, `MigrationApplied`, `RedisKeyUpdated`, `AuditRecorded`.

Se publican en un `EventBus` en proceso; las proyecciones actualizan `ServerMap`, historial y auditoría; la UI se
suscribe para invalidar queries.

## Invariantes transversales
- Un `ConnectionId` no se reutiliza.
- Un `ObjectId` es estable mientras el objeto exista; si se renombra, se emite `ObjectRenamed` y se conserva el id
  cuando el motor lo permita; si no, se trata como eliminado + añadido.
- Ningún command devuelve un read model; ninguna query muta.
- Ningún secreto entra en el dominio: solo `SecretRef`.
- Ningún timestamp se genera en el dominio: se inyecta `Clock`.
- Ningún id se genera en el dominio: se inyecta `IdGenerator`.
