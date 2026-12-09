# Rendimiento · 2026-12-08

Medición local con contenedores Docker (PostgreSQL 17.12, MySQL 8.4.13, MariaDB 13.1.2, Redis 7.4.12),
`arka-db-engines` en perfil `test` y dataset `shop` de dos tablas.

## Consulta de 10 000 filas

| Motor | Primer lote | Total | Lotes | Filas |
|---|---:|---:|---:|---:|
| PostgreSQL | 147 ms | 222 ms | 40 | 10 000 |
| MySQL | 22 ms | 159 ms | 40 | 10 000 |

- Los lotes son de 256 filas; el primer lote llega muy por debajo del presupuesto de 300 ms.
- El grid de la UI todavía no está virtualizado: este dato mide el backend/streaming, no el render.

## SQL grande

- `SELECT '<1 MB>'` ejecutado correctamente en PostgreSQL y MySQL.
- El editor debe degradar el resaltado por encima de 20 000 caracteres; la ejecución envía el texto completo.

## Cancelación

| Motor | Tiempo hasta cancelar |
|---|---:|
| PostgreSQL (`pg_sleep(10)`) | 210 ms |
| MySQL (`SLEEP(10)`) | 180 ms |

Cumple el presupuesto de < 500 ms y la conexión se descarta sin dejar la sesión colgada.

## Reutilización de sesión (NFR-15)

| Motor | `Connect` nueva | `Connect` reutilizada | Total nueva | Total reutilizada |
|---|---:|---:|---:|---:|
| PostgreSQL | 149 ms | **0 ms** | 149 ms | 0 ms |
| MySQL | 1 ms | **1 ms** | 1 ms | 1 ms |

- Un `SELECT 1` concurrente esperó 378 ms al gate de la sesión PostgreSQL mientras se cancelaba
  `pg_sleep(2)`; la cancelación no alcanzó a la otra consulta.
- Los perfiles con túnel SSH no se cachean.

## Conclusiones y deuda (issue #32)

- El streaming por lotes y las fases no añaden un coste apreciable.
- Cada ejecución abre conexión/TLS/auth de nuevo; falta pool/sesión reutilizable (NFR-15).
- `ServerMap` introspecciona en serie; falta concurrencia acotada y caché TTL.
- La UI acumula todos los lotes en memoria y pinta hasta 500 filas; falta virtualización real y
  coalescer actualizaciones por frame.
- El resaltado/autocompletado debe ser incremental/debounced y con tope de tamaño.

Reproducir:

```bash
ARKA_LIVE_POSTGRES=55432 ARKA_LIVE_MYSQL=53306 \
  cargo test -p arka-db-engines --test live -- --ignored --nocapture
```
