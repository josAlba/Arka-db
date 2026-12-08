# 06 · Motores y adaptadores

> **Regla obligatoria:** un motor nuevo se añade como **adaptador nuevo** que implementa los puertos de
> `arka-db-core`. No se toca el dominio, no se añaden `if engine == ...` en la aplicación y no se importa un driver
> desde la UI. Ver [00 · Constitución](00-constitucion.md) XI y [03 · Arquitectura](03-arquitectura.md).

## Matriz de motores

| Motor | Versión mínima | Prioridad | Driver Rust | Pool | Notas |
|---|---|---|---|---|---|
| PostgreSQL | 13 | **P0** | `tokio-postgres` (+ `deadpool-postgres`) | Sí | Esquemas, `pg_catalog`, `EXPLAIN (FORMAT JSON)`, `pg_cancel_backend` |
| MySQL | 8.0 | **P0** | `mysql_async` | Sí | `information_schema`, `EXPLAIN FORMAT=JSON`, `KILL QUERY` |
| MariaDB | 10.6 | **P0** | `mysql_async` | Sí | Compatible con MySQL; dialecto y versiones propias |
| SQLite | 3.35 | **P0** | `rusqlite` (bundled) o `libsql` | No (conexión local) | `PRAGMA`, `EXPLAIN QUERY PLAN`, `sqlite3_interrupt` |
| Redis | 6.2 | **P0** | `redis` (async) | Sí | `SCAN`, `TYPE`, `TTL`, `MEMORY USAGE`, `COMMAND` |
| SQL Server | 2019 | P1 | `tiberius` | Sí | `sys.*`, `SET SHOWPLAN_XML`, cancelación |
| MongoDB | 6.0 | P1 | `mongodb` | Sí | Colecciones, índices, documentos; mapping a nodos |
| InfluxDB | 2.x | P1 | HTTP API nativa (`reqwest`, rustls) | Sí | `/health`; buckets requieren token del `SecretStore` |
| CockroachDB | 23 | P2 | `tokio-postgres` | Sí | Protocolo PG; dialecto propio |
| DuckDB | 1.0 | P2 | `duckdb` | No | Archivo local; OLAP |

> DBeaver PRO soporta Redis y MongoDB; su código **no** es reutilizable (propietario). Se implementan con drivers
> Rust. La auditoría de reutilización está en [docs/research/dbeaver-audit.md](../research/dbeaver-audit.md).

## Puertos

```rust
#[async_trait]
pub trait ConnectionTester: Send + Sync {
    async fn test(&self, profile: &ConnectionProfile) -> Result<ConnectionReport>;
}

#[async_trait]
pub trait CatalogReader: Send + Sync {
    async fn snapshot(&self, session: &Session, ctx: &Ctx) -> Result<CatalogSnapshot>;
}

#[async_trait]
pub trait QueryExecutor: Send + Sync {
    async fn execute(
        &self,
        session: &Session,
        statement: &SqlStatement,
        sink: &mut dyn RowSink,
        ctx: &Ctx,
    ) -> Result<QueryOutcome>;
}

#[async_trait]
pub trait QueryCanceller: Send + Sync {
    async fn cancel(&self, session: &Session) -> Result<()>;
}

#[async_trait]
pub trait ExplainReader: Send + Sync {
    async fn explain(&self, session: &Session, statement: &SqlStatement) -> Result<ExecutionPlan>;
}

#[async_trait]
pub trait SchemaWriter: Send + Sync {
    async fn apply(&self, session: &Session, plan: &MigrationPlan, ctx: &Ctx) -> Result<MigrationOutcome>;
}

#[async_trait]
pub trait KeyValueReader: Send + Sync {
    async fn scan(&self, session: &Session, query: &KeyScan) -> Result<KeyPage>;
}

#[async_trait]
pub trait BackupRunner: Send + Sync {
    async fn dump(&self, job: &BackupJob, ctx: &Ctx) -> Result<BackupArtifact>;
}

#[async_trait]
pub trait RestoreRunner: Send + Sync {
    async fn restore(&self, plan: &RestorePlan, ctx: &Ctx) -> Result<RestoreOutcome>;
}
```

- `RowSink` recibe `RowBatch` y respeta backpressure; si la UI no consume, el driver pausa.
- `Ctx` lleva cancelación y emisión; el adaptador comprueba `ctx.is_cancelled()` entre lotes.
- Ningún puerto devuelve tipos del driver; solo DTOs del contrato.

## Ciclo de conexión

1. `ConnectionProfile` valida endpoint, entorno y política de solo lectura.
2. `SecretStore` resuelve las credenciales (nunca se loguean).
3. Si hay túnel, `SshTunnel` abre el canal y verifica la huella (TOFU).
4. El driver abre la sesión con TLS y timeouts; se mide la latencia.
5. Se crea el pool (o la conexión local en SQLite) y se registra la sesión.
6. `ConnectionReport` actualiza salud, versión y capacidades; el mapa se refresca.
7. Al cerrar: cancelar consultas, cerrar transacciones, cerrar túnel y pool. Si falla, se registra y se libera igual.

## Introspección

| Motor | Fuente principal | Notas |
|---|---|---|
| PostgreSQL | `pg_catalog`, `information_schema` | Esquemas, tablas, vistas, materializadas, columnas, índices, FKs, checks, rutinas, triggers, secuencias, tipos |
| MySQL/MariaDB | `information_schema` | `TABLES`, `COLUMNS`, `STATISTICS`, `KEY_COLUMN_USAGE`, `REFERENTIAL_CONSTRAINTS`, `ROUTINES`, `TRIGGERS` |
| SQLite | `sqlite_schema`, `PRAGMA table_info/index_list/index_info/foreign_key_list` | Sin esquemas; `main`, `temp`, adjuntos |
| Redis | `SCAN`, `TYPE`, `TTL`, `MEMORY USAGE`, `OBJECT ENCODING` | No hay catálogo relacional; se modela keyspace/namespaces |
| SQL Server | `sys.objects`, `sys.columns`, `sys.indexes`, `sys.foreign_keys` | P1 |
| MongoDB | `listCollections`, `listIndexes`, `sample` | P1; documentos como filas |
| InfluxDB | `/health` y buckets/measurements mediante API v2 | El endpoint de buckets requiere token; no se inventa catálogo sin credenciales |

- La introspección se pagina y se puede cancelar.
- Los nombres y tipos se normalizan al modelo de [04](04-modelo-de-dominio.md); lo desconocido es `None`, no un error.
- Las consultas de introspección viven en el adaptador, con tests de contrato y fixtures reales.
- El catálogo se cachea con `refreshed_at` y se invalida tras DDL propio.

## Ejecución y streaming

- Sentencias preparadas cuando el motor lo permite; valores siempre parametrizados.
- `RowBatch` de tamaño configurable (por defecto 256 filas); se emite por `dispatch_stream`.
- Backpressure: si el canal de la UI está lleno, el adaptador espera; no acumula memoria sin límite.
- Límite de filas por sentencia (por defecto 10 000) y `fetch more` por cursor/offset seguro.
- Varios result sets: el adaptador emite `ResultSetStarted`/`ResultSetFinished`.
- Errores: se traducen a `DomainError` con `code` estable (`pg.auth_failed`, `mysql.unknown_table`,
  `sqlite.busy`, `redis.wrong_type`) y mensaje accionable.

## Cancelación

| Motor | Mecanismo |
|---|---|
| PostgreSQL | `CancelToken` de `tokio-postgres` + `pg_cancel_backend(pid)` si hace falta |
| MySQL/MariaDB | `KILL QUERY <connection_id>` en una conexión auxiliar |
| SQLite | `sqlite3_interrupt` sobre el handle |
| Redis | Cerrar la conexión de la consulta; los comandos son cortos |
| SQL Server | `Attention`/cancel token |
| MongoDB | `maxTimeMS` + cancelación del cursor |

- Cancelar deja la sesión en `Idle` (o `Failed` si la transacción quedó rota) y la conexión sigue usable.
- Si el driver no puede cancelar, se avisa y se ofrece cerrar la sesión.

## Copias de seguridad y restauración

| Motor | Dump | Restauración | Notas |
|---|---|---|---|
| PostgreSQL | `pg_dump --format=plain\|custom` | `psql` / `pg_restore` | Credenciales por `PGPASSFILE` temporal `0600`; nunca en argv |
| MySQL/MariaDB | `mysqldump` / `mariadb-dump` | `mysql` / `mariadb` | Credenciales por `--defaults-extra-file` temporal `0600` |
| SQLite | API de backup de `rusqlite`; SQL `.dump` si se pide | Copia atómica o SQL | Sin binario externo obligatorio |
| Redis | `SCAN` + serialización de claves (P2) | `RESTORE`/comandos (P2) | Respetar TTL y tipos; nunca `KEYS *` |

- Los binarios externos son **opcionales**: se detectan en el equipo del usuario y se puede configurar la ruta. No se
  empaquetan ni se redistribuyen con Arka DB (evita licencias y tamaño).
- Sin shell: `tokio::process::Command` con argumentos en array.
- Escritura atómica: archivo temporal en el mismo directorio + `rename`; checksum SHA-256 al terminar.
- Cancelación: matar el proceso hijo o interrumpir la copia, borrar el temporal y dejar la conexión usable.
- La restauración se planifica antes de ejecutar (`RestorePlan`) y se audita con archivo, hash y resultado.

## Planes de ejecución

| Motor | Comando | Formato |
|---|---|---|
| PostgreSQL | `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` | JSON → `PlanNode` |
| MySQL | `EXPLAIN FORMAT=JSON` | JSON → `PlanNode` |
| SQLite | `EXPLAIN QUERY PLAN` | Filas → árbol |
| SQL Server | `SET SHOWPLAN_XML ON` | XML → `PlanNode` (P1) |
| MongoDB | `explain("executionStats")` | JSON → `PlanNode` (P1) |
| Redis | `SLOWLOG GET`, `COMMAND INFO` | Informativo |

- `ANALYZE` ejecuta la consulta: la UI lo advierte y pide confirmación si es de escritura.
- El plan se normaliza; lo que no exista queda `None`.
- El nodo más caro se marca por costo y, si hay datos reales, por tiempo.

## Tipos y valores

| Grupo | PostgreSQL | MySQL/MariaDB | SQLite | Redis |
|---|---|---|---|---|
| Entero | `int2/int4/int8` | `TINYINT…BIGINT` | `INTEGER` | — |
| Decimal | `numeric` | `DECIMAL` | `NUMERIC` | — |
| Texto | `text/varchar` | `VARCHAR/TEXT` | `TEXT` | string |
| Booleano | `bool` | `BOOLEAN/TINYINT(1)` | `INTEGER` | — |
| Fecha/hora | `date/time/timestamp/timestamptz` | `DATE/TIME/DATETIME/TIMESTAMP` | `TEXT/INTEGER` | — |
| JSON | `json/jsonb` | `JSON` | `TEXT` | — |
| Binario | `bytea` | `BLOB` | `BLOB` | string/binario |
| Array | `[]` | `JSON` | — | list/set/zset |
| Geo | `geometry/geography` | `GEOMETRY` | — | — |

- Decimal se serializa como string para no perder precisión; timestamp con zona.
- `NULL` es distinto de cadena vacía y de `0`.
- Binario se muestra como hex + preview; descarga bajo demanda.
- Los tipos desconocidos se muestran como texto y se marcan `unknown`.

## Identificadores y SQL generado

- Cada dialecto declara: quote de identificador, escape de cadena, comentarios, palabras clave, funciones,
  delimitador de sentencias, `RETURNING`, `LIMIT/OFFSET`, `ILIKE`, etc.
- Todo identificador se cita con el dialecto; nunca se concatena un nombre sin citar.
- Los valores van parametrizados; el SQL mostrado al usuario puede llevar literales solo para previsualización,
  nunca para ejecución.
- El SQL generado (SELECT/INSERT/UPDATE/DELETE, DDL, migraciones) se prueba con fixtures por motor.

## SSH, TLS y llavero

- OpenSSH del sistema para túneles (ADR-0011); secretos en el llavero o en agente; huella TOFU.
- TLS por motor: `disable`, `prefer`, `require`, `verify-ca`, `verify-full`; certificados de cliente.
- Las credenciales nunca se escriben en logs, SQLite, exportaciones ni en la UI.
- Si cambia una huella o un certificado, se bloquea la conexión y se pide confirmación.

## Reutilización de DBeaver CE (Apache-2.0)

Se puede **portar metadatos**, no la arquitectura:

- Tablas de dialecto: palabras clave, funciones, quoting, escape, comentarios, delimitador, palabras no
  transaccionales, tipo de test SQL (`SELECT 1`), mayúsculas de identificadores.
- Puertos y valores por defecto (PostgreSQL 5432, MySQL/MariaDB 3306, Redis 6379, etc.).
- Ideas de consultas de introspección y DDL, reescritas y probadas contra motores reales.
- **No** se porta código Java/OSGi/JDBC, ni la UI Eclipse, ni el ERD GEF/Zest, ni nada de DBeaver PRO.
- Cada archivo portado lleva cabecera Apache-2.0, aviso de cambios y entrada en `THIRD_PARTY_NOTICES.md`.

Ver [auditoría completa](../research/dbeaver-audit.md) y [ADR-0006](../adr/0006-reutilizacion-dbeaver-cloudbeaver.md).

## Contract tests por adaptador

Cada adaptador debe pasar la misma suite:

1. Conectar, medir latencia y reportar versión.
2. Introspección de un esquema de prueba (tablas, columnas, PK, FK, índice, vista, rutina).
3. Ejecutar `SELECT` con streaming, tipos y `NULL`.
4. Cancelar una consulta larga y seguir usando la conexión.
5. Error de autenticación, error de sintaxis y error de tabla inexistente → `DomainError` estable.
6. `EXPLAIN` devuelve un `ExecutionPlan` válido o `None` justificado.
7. Cerrar sesión y liberar recursos (pool, túnel).
8. Respetar `ReadOnlyPolicy`: toda escritura falla con `connection.read_only`.

Los tests de integración usan **testcontainers** (PostgreSQL, MySQL, MariaDB, Redis) y archivos temporales para
SQLite. Ver [08 · Testing](08-estrategia-testing.md).
