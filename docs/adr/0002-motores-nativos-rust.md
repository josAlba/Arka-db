# ADR-0002 · Motores nativos Rust, sin JVM/JDBC

- **Estado**: aceptada
- **Fecha**: 2026-12-06
- **Decisores**: mantenedor
- **Relacionado**: [ADR-0001](0001-tauri-rust-react.md), [ADR-0006](0006-reutilizacion-dbeaver-cloudbeaver.md), [06 · Motores](../sdd/06-motores-y-adaptadores.md)

## Contexto
DBeaver soporta 350+ bases de datos gracias a JDBC sobre una JVM. Copiar ese enfoque daría cobertura inmediata, pero
arrastraría una JVM, un modelo Java, Eclipse/OSGi y un consumo incompatible con el objetivo de app liviana y rápida.
Arka DB necesita streaming de filas, cancelación fina, control de tipos, pool y un binario pequeño.

## Decisión
Implementar **drivers nativos Rust por motor**, detrás de los puertos de `arka-db-core`:
`tokio-postgres`, `mysql_async`, `rusqlite`/`libsql`, `redis`, `tiberius` (P1), `mongodb` (P1). Sin JVM, sin JDBC,
sin ODBC universal en v1.

## Consecuencias
- **Positivas**: binario pequeño, arranque rápido, control total de streaming/cancelación/tipos, sin JVM, mejor
  integración con `tokio` y con el dominio. Seguridad y auditoría propias.
- **Negativas**: cobertura de motores menor que DBeaver; más trabajo por motor; introspección heterogénea.
- **Neutrales**: la arquitectura de puertos permite añadir un motor sin tocar el núcleo; un sidecar JDBC podría
  existir en el futuro como adaptador opcional, pero no en v1.

## Alternativas consideradas
| Alternativa | Por qué no |
|---|---|
| Sidecar JVM + JDBC | Reutiliza 350+ drivers, pero pesa, arranca lento, añade IPC y contradice “liviano” |
| ODBC | Cobertura amplia, pero dependencias nativas por SO y poca ergonomía en Rust |
| Solo un motor (p. ej. PostgreSQL) | No cumple el objetivo multi-motor del producto |
| `sqlx` con `Any` | Cómodo para SQL estático, insuficiente para introspección dinámica y tipos por motor |

## Verificación
- Contract tests compartidos por motor ([06](../sdd/06-motores-y-adaptadores.md#contract-tests-por-adaptador)).
- Matriz de capacidades explícita; la UI oculta lo no soportado.
- CI con testcontainers para PostgreSQL, MySQL, MariaDB y Redis.
- `cargo deny` y auditoría de licencias.
