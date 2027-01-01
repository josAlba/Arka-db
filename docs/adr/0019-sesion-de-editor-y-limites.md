# ADR-0019 · Una sesión del motor por base abierta

- **Estado**: aceptada
- **Fecha**: 2026-12-31
- **Decisores**: mantenedor
- **Relacionado**: [02 · Especificación](../sdd/02-especificacion-funcional.md) F-06.4/F-07.1/F-07.8, [ADR-0005](0005-ejecucion-streaming-cancelacion.md), [ADR-0007](0007-seguridad-credenciales-modo-lectura.md), [ADR-0017](0017-ejecucion-por-sentencias-y-confirmacion.md)

## Contexto
La revisión de 0.7.1 contra motores reales demostró que ejecutar «una sentencia por llamada» no garantizaba una
sesión única:

- MySQL/MariaDB devolvía la conexión al pool tras cada sentencia. El pool la reinicia, así que `ROLLBACK` no deshacía
  nada, las variables y tablas temporales se perdían y `SET SESSION TRANSACTION READ ONLY` desaparecía. `USE` quedaba
  en una conexión cualquiera del pool y mandaba consultas posteriores a otra base.
- PostgreSQL cancelaba la sentencia al llegar al límite de filas. Dentro de una transacción eso la aborta, y el
  `COMMIT` siguiente deshacía los cambios informando «OK».
- Con túnel SSH cada sentencia abría túnel y conexión propios, también `BEGIN` y `COMMIT` de una migración.
- El divisor usaba las mismas reglas léxicas para todos los motores: `'C:\'` en PostgreSQL y `#` o `/*! */` en MySQL
  escondían sentencias al clasificador.

## Decisión
- **Una conexión dedicada** por conexión + base + política de escritura + ámbito (`SessionScope`). Nunca vuelve a un
  pool entre sentencias. Las ejecuciones de la misma sesión se serializan; esperar turno se puede cancelar y no
  consume el tiempo máximo de la sentencia.
- **Ámbitos separados** para el editor y las migraciones: ninguno puede cerrar la transacción del otro.
- **Túnel SSH compartido** por la sesión mientras siga vivo.
- La base del espacio de trabajo **manda al empezar cada script**; `USE` vale hasta que el script termina.
- **Límite de filas sin efectos**: el resultado se marca `truncated`. Una escritura con `RETURNING` nunca se cancela;
  se descartan las filas sobrantes. Una lectura en transacción se corta con `SAVEPOINT` en PostgreSQL y con
  `KILL QUERY` en MySQL/MariaDB, que no aborta la transacción.
- **Reglas léxicas por motor** (`SqlSyntax`): escapes, comentarios, comillas, `$tag$`, `DELIMITER` y cuerpos
  `BEGIN … END` de rutinas y triggers.
- **Solo lectura**: el clasificador trata como escritura cambiar el modo de la transacción o variables globales, y
  los adaptadores reafirman el modo antes de cada sentencia de una sesión bloqueada.

## Consecuencias
- **Positivas**: las transacciones, `USE`, `@variables` y tablas temporales funcionan; el límite de filas no cambia
  datos; se pueden crear triggers y procedimientos.
- **Negativas**: dos ejecuciones simultáneas sobre la misma base esperan turno. Una transacción abierta con `BEGIN`
  sigue abierta (con sus bloqueos) hasta `COMMIT`/`ROLLBACK` o hasta cerrar la sesión.
- **Neutrales**: la primera lectura dentro de una transacción PostgreSQL añade un viaje para el `SAVEPOINT`.

## Alternativas consideradas
| Alternativa | Por qué no |
|---|---|
| Mantener el pool y desactivar su reinicio | `BEGIN` y `UPDATE` podrían caer en conexiones distintas |
| Una sesión nueva por script | `BEGIN` en una ejecución y `COMMIT` en la siguiente dejaría de funcionar |
| Añadir `LIMIT` al SQL del usuario | Reescribe la consulta; falla con CTE, `RETURNING` y varios motores |

## Verificación
- Live: `BEGIN; UPDATE; ROLLBACK`, `USE`, tabla temporal y límite de filas en transacción en PostgreSQL, MySQL y MariaDB.
- Live: una sesión bloqueada sigue bloqueada tras varias consultas y tras intentar cambiar el modo.
- Tests de `SqlScript` por motor.
