# ADR-0014 · Salud y consultas del motor

- **Estado**: aceptada
- **Fecha**: 2026-12-08
- **Decisores**: mantenedor
- **Relacionado**: [02 · Especificación](../sdd/02-especificacion-funcional.md) F-15/F-15.2, [06 · Motores](../sdd/06-motores-y-adaptadores.md), [ADR-0007](0007-seguridad-credenciales-modo-lectura.md)

## Contexto
El usuario quiere ver conexiones, tamaño, sesiones, bloqueos, consultas recientes y lentas. Cada motor expone fuentes
distintas y algunas requieren permisos o extensiones. Un único puerto `HealthReader` que devolviera todo sería un
gateway omnicomprensivo y mezclaría dos ritmos: snapshot de salud y listado paginado de consultas.

## Decisión
- Separar puertos:
  - `HealthReader::snapshot` → `HealthSnapshot` (conexiones, tamaño, actividad, locks, caché).
  - `QueryStatsReader::page` → `QueryStatPage` (recientes, lentas, frecuentes; filtros/orden/paginación).
- El histórico de 5 minutos (latencia, conexiones, consultas activas) vive en memoria del proceso; no se persiste ni se
  envía a la nube.
- Fuentes por motor: PG `pg_stat_activity`/`pg_stat_database`/`pg_locks`/`pg_stat_statements`; MySQL
  `performance_schema`/slow log; SQLite `PRAGMA` + tamaño de archivo; Redis `INFO`/`CLIENT LIST`/`SLOWLOG`.
- Si falta permiso/extensión: `MetricGap { metric, reason: permission|unsupported|timeout }` y el resto sigue.
- Todo es de solo lectura, con timeout y cancelación; nunca se instala una extensión ni se eleva privilegio.
- El SQL de las consultas se devuelve redactado; no se envían filas.

## Consecuencias
- **Positivas**: puertos pequeños (SOLID I), UI y optimizador consumen la misma fuente, degradación honesta.
- **Negativas**: más adaptadores y tests por motor; algunas métricas no estarán disponibles.
- **Neutrales**: el histórico se pierde al cerrar; es aceptable para diagnóstico local.

## Alternativas consideradas
| Alternativa | Por qué no |
|---|---|
| Un `HealthReader` con todo | Gateway omnicomprensivo; viola ISP |
| Instalar `pg_stat_statements` automáticamente | Cambia el servidor del usuario sin permiso |
| Guardar el histórico en SQLite | Datos de rendimiento sensibles y crecimiento sin límite |
| Enviar métricas a un servicio | Rompe la app local y la privacidad |

## Verificación
- Contract tests por motor (Docker) para snapshot y página de consultas.
- Test de permisos: sin acceso, `unavailable` con motivo; no se inventan ceros.
- Test de redacción del SQL y de que no se leen filas de usuario.
