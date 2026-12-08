# ADR-0015 · Asesor de optimización (reglas + IA opcional)

- **Estado**: aceptada
- **Fecha**: 2026-12-08
- **Decisores**: mantenedor
- **Relacionado**: [02 · Especificación](../sdd/02-especificacion-funcional.md) F-21, [06 · Motores](../sdd/06-motores-y-adaptadores.md), [ADR-0008](0008-asistente-ia-opcional.md), [ADR-0014](0014-salud-y-consultas-del-motor.md)

## Contexto
El usuario quiere que Arka DB detecte índices que faltan, índices sin uso y consultas repetidas/lentas. La IA puede
priorizar y explicar, pero no debe ser obligatoria ni ejecutar DDL. Además, el análisis debe funcionar sin permisos de
estadísticas usando el historial local.

## Decisión
- El contexto `advisor` compone datos de `health`, `catalog` (esquema/índices) e historial local.
- **Reglas locales primero**, siempre disponibles: índice candidato por seq scans + filtros/joins, índice sin uso,
  consulta repetida/lenta, `SELECT *`, escritura sin `WHERE`, funciones sobre columnas indexadas, `ORDER BY` sin
  índice, tablas sin PK y estadísticas desactualizadas.
- **IA después, opt-in**: recibe el informe de reglas + esquema + estadísticas redactadas; devuelve explicaciones y
  prioridad. El JSON se valida; si falla, se usa el informe de reglas.
- `suggested_sql` es una **propuesta**. Nunca se ejecuta DDL ni se crea un índice automáticamente; «Crear migración»
  abre F-09 y exige su wizard/confirmación.
- Cada hallazgo lleva evidencia, severidad y confianza; sin evidencia no se muestra.
- Fuentes ausentes → `unavailable` con motivo; el informe sigue con lo disponible.
- Muestreo con intervalo, retención y cancelación; sin bucles sin consentimiento.

## Consecuencias
- **Positivas**: valor incluso sin IA/permisos; explicable y auditable; no toca la base.
- **Negativas**: las reglas pueden dar falsos positivos; hay que medir y permitir descartar hallazgos.
- **Neutrales**: la IA solo mejora la explicación/prioridad, no es fuente de verdad.

## Alternativas consideradas
| Alternativa | Por qué no |
|---|---|
| Solo IA | No funciona sin clave/red y no es determinista |
| Crear índices automáticamente | Riesgo de bloqueo/escritura y viola la guardia destructiva |
| Analizar solo el historial local | Pierde seq scans/índices del servidor |
| Enviar filas a la IA | Privacidad y tamaño; innecesario |

## Verificación
- Tests de reglas con fixtures (tabla con seq scans, índice sin uso, consulta repetida).
- Test de que la IA es opcional y un JSON inválido cae al informe de reglas.
- Test de que `suggested_sql` nunca se ejecuta y «Crear migración» pasa por F-09.
- Revisión de redacción y de que no se envían filas.
