# ADR-0006 · Reutilización de DBeaver CE / CloudBeaver (Apache-2.0)

- **Estado**: aceptada
- **Fecha**: 2026-12-06
- **Decisores**: mantenedor
- **Relacionado**: [Auditoría](../research/dbeaver-audit.md), [06 · Motores](../sdd/06-motores-y-adaptadores.md)

## Contexto
DBeaver CE y CloudBeaver son Apache-2.0 y ofrecen años de conocimiento en dialectos, introspección, DDL, grid, SQL y
planes. El proyecto es GPL-3.0 (compatible con Apache-2.0). Pero DBeaver CE es Java/Eclipse/OSGi/JDBC y CloudBeaver es
React/MobX/GraphQL/DI, acoplado a su servidor. Copiar sin criterio rompería la arquitectura Rust, el rendimiento y la
identidad visual.

## Decisión
1. **Portar metadatos**: tablas de dialecto (keywords, funciones, tipos, quoting, escape, comentarios, delimitador,
   palabras no transaccionales, test SQL) y valores por defecto (puertos). Se traducen a datos Rust/JSON, se prueban
   contra motores reales y llevan cabecera Apache-2.0 + aviso de cambios + `THIRD_PARTY_NOTICES.md`.
2. **Referencia, no copia**: ERD, SQL editor, grid, planes, transferencia, IA. Se usan para listar features, casos
   límite y patrones de UX; la implementación es propia.
3. **Spike de data grid**: evaluar vendorizar `@dbeaver/react-data-grid` (Apache-2.0) frente a `react-data-grid`
   (MIT) o TanStack. Si el desacoplamiento cuesta más de ~2 días, se usa la alternativa MIT.
4. **Prohibido**: DBeaver PRO, marcas/logos, iconos, código EPL/LGPL sin análisis, y copiar archivos sin registrar
   procedencia.
5. **Sin JVM/JDBC**: la arquitectura de drivers es nativa Rust (ADR-0002).

## Consecuencias
- **Positivas**: se acelera el conocimiento de dialectos sin arrastrar Java; se mantiene la arquitectura; licencias
  claras; la UI conserva la identidad Arka.
- **Negativas**: hay que reescribir y probar lo portado; cobertura menor que DBeaver; el grid puede requerir trabajo.
- **Neutrales**: el código Apache-2.0 incorporado sigue siendo Apache-2.0; el conjunto distribuido es GPL-3.0.

## Alternativas consideradas
| Alternativa | Por qué no |
|---|---|
| Incrustar DBeaver (JVM) | Peso, arranque, Eclipse; contradice “liviano” |
| Usar CloudBeaver como frontend | Acoplado a GraphQL/MobX/servidor; no es Tauri |
| Copiar ERD/SQL editor de DBeaver | Eclipse/GEF y Java; incompatible con React/Rust |
| No reutilizar nada | Se pierde conocimiento valioso y tiempo en dialectos |

## Verificación
- `THIRD_PARTY_NOTICES.md` actualizado en cada port.
- Cabeceras Apache-2.0 y aviso de cambios en archivos derivados.
- `cargo deny check` y revisión de licencias en CI.
- Tests de dialecto contra PG/MySQL/MariaDB/SQLite.
- Decisión del spike de grid registrada como enmienda a este ADR.
