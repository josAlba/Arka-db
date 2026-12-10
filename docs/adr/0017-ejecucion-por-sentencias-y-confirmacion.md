# ADR-0017 · Ejecución por sentencias y confirmación destructiva firmada

- **Estado**: aceptada
- **Fecha**: 2026-12-08
- **Decisores**: mantenedor
- **Relacionado**: [02 · Especificación](../sdd/02-especificacion-funcional.md) F-06.4/F-07.8, [07 · Seguridad](../sdd/07-seguridad-y-credenciales.md), [ADR-0005](0005-ejecucion-streaming-cancelacion.md), [ADR-0007](0007-seguridad-credenciales-modo-lectura.md)

## Contexto
La auditoría demostró que `SqlStatement` clasificaba solo el primer keyword: `SELECT 1; DELETE ...`,
`WITH x AS (DELETE ... RETURNING *) SELECT ...` y `EXPLAIN ANALYZE DELETE` pasaban como lectura y se ejecutaban en una
conexión de producción bloqueada. Además, PostgreSQL/MySQL se abrían en modo normal y la única defensa era semántica.
La confirmación destructiva era un booleano `confirmDestructive` que cualquier cliente IPC podía enviar.

## Decisión
- **Dividir** el texto en sentencias con `SqlScript::parse`, respetando cadenas, comentarios, backticks y `$tag$`.
  Cada sentencia lleva su rango en bytes UTF-8 y se clasifica por separado.
- **Ejecutar una sentencia por llamada** al `QueryExecutor`; nunca enviar el texto multi-sentencia al driver. El
  handler emite `query.statement` (`Pending/Running/Ok/Error/Skipped/Cancelled`) y se detiene en el primer error salvo
  `continue_on_error`.
- **Guardia de solo lectura real en el motor**: PostgreSQL `SET default_transaction_read_only = on`; MySQL/MariaDB
  `SET SESSION TRANSACTION READ ONLY` al abrir cada conexión; SQLite flags `READ_ONLY`. La comprobación semántica es
  solo un error temprano, no la garantía.
- **Preview + token firmado**: `query.preview` devuelve sentencias, riesgo y un token HMAC-SHA256 ligado a la conexión
  y al SQL exacto, con caducidad de 5 minutos. `query.execute` exige el token para SQL destructivo; en producción
  exige además el nombre exacto de la conexión. No hay booleano de confirmación.
- El token se valida en el backend; un cliente IPC no puede saltarse la confirmación.
- La UI muestra el preview, el SQL exacto y el impacto antes de aplicar.

## Consecuencias
- **Positivas**: se cierra el bypass de escritura en producción; la confirmación tiene prueba de intención; la UI puede
  mostrar el estado por sentencia; el motor es la última defensa.
- **Negativas**: una llamada IPC extra (`preview`) antes de ejecutar; offsets en bytes que la UI convierte a UTF-16;
  `DELIMITER` de MySQL y cuerpos procedurales fuera de `$tag$` no se dividen (se ejecutan como una sola sentencia).
- **Neutrales**: `ANALYZE` se trata como escritura de forma conservadora. *Enmienda (#48)*: dentro de un `EXPLAIN`,
  `ANALYZE` es una opción del plan, así que `EXPLAIN ANALYZE SELECT` es lectura (el motor en solo lectura sigue siendo
  la garantía); `EXPLAIN ANALYZE DELETE/UPDATE/INSERT` sigue siendo escritura. La detección conservadora incluye
  además `SELECT … INTO`, `REPLACE INTO`/`REPLACE t`, `LOAD DATA|XML`, `LOAD 'lib'` y `EXECUTE`; `REPLACE(…)` como
  función de texto no cuenta.

## Alternativas consideradas
| Alternativa | Por qué no |
|---|---|
| Rechazar todo SQL multi-sentencia | Pierde una función básica del editor |
| Booleano `confirmDestructive` | Cualquier cliente IPC lo falsifica; sin prueba de preview |
| Token guardado en memoria | Necesita estado mutable en una query; caducidad y limpieza manual |
| Confiar solo en el clasificador | Falsos negativos en CTE/EXPLAIN/funciones con efectos |
| Abrir siempre en escritura y comprobar después | La escritura ya ocurrió |

## Verificación
- Tests de `SqlScript` con `;` en cadenas/comentarios/`$tag$`, CTE, `EXPLAIN ANALYZE` y `FOR UPDATE`.
- Tests de handler: locked + escritura oculta se rechaza antes de ejecutar; token inválido/caducado/otro SQL falla;
  producción exige nombre exacto; `continue_on_error` y `Skipped`.
- Live tests: PostgreSQL `lo_create` y MySQL `INSERT` rechazados por el motor en sesión locked.
- `cargo deny`, `architecture` y `cqrs` en verde.
