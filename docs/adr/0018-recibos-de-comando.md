# ADR-0018 · Recibos de comando (`CommandOutput`)

- **Estado**: aceptada
- **Fecha**: 2026-12-10
- **Decisores**: mantenedor
- **Relacionado**: [00 · Constitución](../sdd/00-constitucion.md) IV y XI, [03 · Arquitectura](../sdd/03-arquitectura.md),
  [ADR-0003](0003-cqrs-ddd-solid-obligatorios.md), issue #44

## Contexto
La constitución exige que un comando devuelva `Result<() | Id>` y nunca un *read model*. El contrato
(`arka-db-contract`) ya acotaba la salida de los comandos con el trait `CommandOutput`, pero tres comandos devolvían
un DTO y la excepción solo estaba comentada en el código, sin ADR ni test que la limitase:

| Comando | Salida | Por qué no basta un id |
|---|---|---|
| `data.apply` | `DataApplyResultDto` (`affected`, `sql_preview`) | Las filas afectadas y el SQL ejecutado solo existen en el instante de aplicar; no hay agregado que consultar después. |
| `schema.apply_migration` | `MigrationOutcomeDto` (pasos aplicados y paso fallido) | El paso que falló y el estado de la transacción son el efecto de esa ejecución; repetirla para leerlo no es posible. |
| `redis.command` | `RedisReplyDto` (`text`) | La respuesta de la consola depende de haber ejecutado el comando (`INCR`, `LPOP`…); una query no puede reproducirla sin volver a mutar. |

Persistir esos resultados para leerlos con una query añadiría un almacén y una carrera (el resultado se pide antes de
existir) sin ganar nada: no son el estado de un agregado sino el acuse del propio comando.

## Decisión
- Un comando devuelve `()`, `MutationId` o un **recibo de comando**: un DTO que describe el efecto de esa misma
  mutación y que no se puede obtener con una query posterior.
- Los recibos autorizados son, de forma **cerrada**: `DataApplyResultDto`, `MigrationOutcomeDto` y `RedisReplyDto`.
- Un recibo nunca contiene estado de un agregado ni listas de lectura (filas de una tabla, catálogo, perfiles…).
  Para eso existe una query.
- Añadir un recibo nuevo exige enmendar este ADR y la lista del test.

## Consecuencias
- **Positivas**: la excepción queda explícita, acotada y verificada; la UI conserva la información que necesita
  (filas afectadas, paso fallido, respuesta de consola) sin una segunda llamada imposible.
- **Negativas**: el contrato de esos tres comandos no es `()`/id puro.
- **Neutrales**: `CommandMessage` sigue exigiendo `Output: CommandOutput` en compilación; el test bloquea que se
  amplíe la lista sin pasar por aquí.

## Alternativas consideradas
| Alternativa | Por qué no |
|---|---|
| Devolver `MutationId` y leer el resultado con una query | Obliga a persistir acuses efímeros y la query compite con la escritura; la respuesta Redis no se puede releer. |
| Eventos con el resultado por `Ctx::emit` | Mueve el mismo dato a un canal menos tipado y complica la UI sin cambiar la semántica. |
| Dejar la excepción solo comentada | Es lo que la constitución prohíbe: sin ADR ni test cualquier comando podría devolver un read model. |

## Verificación
`crates/arka-db-core/tests/cqrs.rs` · `f_00_xi_command_outputs_are_unit_ids_or_adr_0018_receipts` recorre el contrato,
reúne todos los `impl CommandOutput for …` y exige que, aparte de `()` y `MutationId`, coincidan exactamente con la
lista de este ADR y que este ADR esté aceptado y los cite.
