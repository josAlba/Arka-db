# ADR-0005 · Ejecución con streaming, backpressure y cancelación

- **Estado**: aceptada
- **Fecha**: 2026-12-06
- **Decisores**: mantenedor
- **Relacionado**: [03 · Arquitectura](../sdd/03-arquitectura.md), [06 · Motores](../sdd/06-motores-y-adaptadores.md), [07 · Seguridad](../sdd/07-seguridad-y-credenciales.md)

## Contexto
Una consulta puede devolver millones de filas y tardar minutos. Si esperamos al resultado completo, la UI se bloquea
y la memoria explota. Si no se puede cancelar, la conexión queda inservible. Además, el usuario necesita ver las
primeras filas cuanto antes.

## Decisión
- Ejecutar con **streaming de `RowBatch`** desde el driver hasta la UI por `dispatch_stream`/`Channel`.
- Aplicar **backpressure**: si la UI no consume, el adaptador pausa la lectura; no se acumulan filas sin límite.
- **Límite de filas** por sentencia (por defecto 10 000) y paginación segura para “traer más”.
- **Cancelación cooperativa** con `Ctx` y el mecanismo nativo de cada motor (cancel token, `KILL QUERY`,
  `sqlite3_interrupt`, cierre de cursor).
- La cancelación deja la sesión en `Idle` (o `Failed` si la transacción quedó rota) y la conexión sigue usable.
- Los errores se traducen a `DomainError` con código estable.

## Consecuencias
- **Positivas**: UI responsiva, memoria acotada, primeras filas rápidas, cancelación < 500 ms, conexión reutilizable.
- **Negativas**: más complejidad en el adaptador y en el contrato IPC; hay que probar cada motor.
- **Neutrales**: el grid virtualizado es imprescindible; no se renderizan millones de celdas.

## Alternativas consideradas
| Alternativa | Por qué no |
|---|---|
| Esperar el result set completo | Bloquea, consume memoria y no escala |
| Paginación solo con `LIMIT/OFFSET` | No sirve para consultas arbitrarias ni para resultados grandes |
| Cerrar la conexión para cancelar | Rompe la sesión y el pool; inaceptable |
| WebSocket/HTTP en lugar de IPC | Añade red y servidor a una app local |

## Verificación
- Test de cancelación < 500 ms en PG/MySQL/MariaDB/SQLite/Redis.
- Test de backpressure: el productor se pausa si el consumidor no lee.
- Test de memoria: 100 000 filas paginadas < 300 MB.
- Test de primeras 200 filas < 300 ms tras el primer `RowBatch`.
- Contract tests por motor.
