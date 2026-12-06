# ADR-0007 · Seguridad: llavero, solo lectura y guardia de producción

- **Estado**: aceptada
- **Fecha**: 2026-12-06
- **Decisores**: mantenedor
- **Relacionado**: [07 · Seguridad](../sdd/07-seguridad-y-credenciales.md)

## Contexto
Una app de bases de datos maneja credenciales potentes y puede destruir datos con una sentencia. Los usuarios se
conectan a producción desde el portátil, a veces con prisa. La seguridad no puede depender de que la UI “se porte bien”.

## Decisión
1. **Credenciales solo en el llavero del sistema** (`keyring`); el perfil guarda `SecretRef`, nunca el secreto.
2. **Producción nace en solo lectura** (`ReadOnlyPolicy::Locked`). Escribir exige desbloqueo explícito por sesión,
   confirmación tipada y banner visible; al cerrar, vuelve a bloquearse.
3. **Detección de SQL destructivo** en el dominio, conservadora: `DROP`, `TRUNCATE`, `DELETE`/`UPDATE` sin `WHERE`,
   `ALTER` destructivo, `FLUSHALL`, etc. Ante duda, confirma.
4. **Wizard obligatorio** para acciones destructivas: SQL exacto, impacto, estrategia (transacción/backup) y
   confirmación.
5. **SQL generado** con identificadores citados por dialecto y valores parametrizados; nunca concatenación.
6. **Sin shell**; procesos con args en array. **Sin secretos** en logs, auditoría, exportaciones ni UI.
7. **La política se comprueba en el adaptador**, no solo en la UI.

## Consecuencias
- **Positivas**: el daño accidental baja drásticamente; credenciales protegidas; auditoría útil; confianza del usuario.
- **Negativas**: algo más de fricción para escribir en prod (deliberado); más tests de seguridad.
- **Neutrales**: el usuario experto puede desbloquear, pero siempre de forma consciente y auditada.

## Alternativas consideradas
| Alternativa | Por qué no |
|---|---|
| Guardar credenciales cifradas en SQLite | La clave tendría que estar en el equipo; el llavero es mejor |
| Solo lectura global | Demasiado rígido; el usuario necesita escribir en dev |
| Confiar en la UI para bloquear | Un bug de UI o un IPC mal filtrado saltaría la regla |
| Confirmar solo con “¿Seguro?” | Insuficiente para operaciones irreversibles en prod |

## Verificación
- Tests de `ReadOnlyPolicy` en cada adaptador (escritura rechazada).
- Tests de `SqlStatement::is_destructive` con tabla de casos.
- Tests de que logs/auditoría no contienen secretos.
- E2E: prod bloqueado, desbloqueo tipado, wizard de `DROP`.
- Revisión de seguridad en el checklist de PR.
