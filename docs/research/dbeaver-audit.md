# Auditoría · DBeaver CE y CloudBeaver

**Fecha**: 2026-12-06 · **Rama inspeccionada**: `devel` · **Objetivo**: decidir qué se puede reutilizar en Arka DB
(Rust + Tauri + React) sin comprometer la arquitectura, el rendimiento ni las licencias.

## Resumen ejecutivo

- **DBeaver CE** es **Apache-2.0**, pero está escrito en **Java 21** sobre **Eclipse RCP/OSGi** y usa **JDBC**.
  No se puede incorporar su UI ni su capa de datos a un producto Rust sin arrastrar una JVM y Eclipse. Se puede
  **portar metadatos** (dialectos, puertos, ideas de introspección/DDL) con atribución.
- **CloudBeaver** es **Apache-2.0** y está escrito en **TypeScript + React 19**, pero su webapp está acoplada a
  **MobX, un DI propio (`core-di`), GraphQL (`core-sdk`) y su servidor**. No se puede enchufar tal cual a Tauri.
  Se puede **usar como referencia** y, si un spike lo valida, **vendorizar** el data grid.
- **DBeaver PRO** (Redis, MongoDB, etc.) es **propietario**: no se reutiliza. Redis y MongoDB se implementan con
  drivers Rust.
- **Decisión**: no se adopta la arquitectura de DBeaver; se portan tablas de dialecto y se construye el grafo/mapa
  propio. Ver [ADR-0006](../adr/0006-reutilizacion-dbeaver-cloudbeaver.md).

## Qué es cada repositorio

| Repo | Lenguaje / stack | Licencia | Tamaño | Qué aporta |
|---|---|---|---|---|
| [`dbeaver/dbeaver`](https://github.com/dbeaver/dbeaver) | Java 21, Eclipse RCP, OSGi, JDBC, Maven/Tycho | **Apache-2.0** (con dependencias EPL/LGPL) | 164 plugins | Gestor de escritorio completo: SQL, datos, ERD, transfer, IA |
| [`dbeaver/cloudbeaver`](https://github.com/dbeaver/cloudbeaver) | TypeScript, React 19, MobX, GraphQL, Vite, Yarn PnP | **Apache-2.0** | 145 paquetes | Webapp: navegador, SQL editor, data grid, admin, IA |
| [`dbeaver/dbvr`](https://github.com/dbeaver/dbvr) | Java | **Apache-2.0** | Pequeño | CLI de base de datos; no aporta a Rust |
| DBeaver PRO | Java | **Propietario** | — | Redis, MongoDB, drivers comerciales; **no reutilizable** |

## Hallazgos de arquitectura

### DBeaver CE
- Núcleo de modelo separado de la UI (`org.jkiss.dbeaver.model.*`), lo que permitió a CloudBeaver reutilizarlo en el
  servidor. Es una buena lección de separación, no una pieza que podamos importar.
- Conectividad vía **JDBC**: la mayor parte del valor (350+ drivers) depende de la JVM. Arka DB no quiere JVM.
- ERD en `org.jkiss.dbeaver.model.erd` y `org.jkiss.dbeaver.ui.editors.erd`, sobre **GEF/Zest**; fuertemente acoplado
  a Eclipse. Se usa como referencia de UX (entidades, rutas ortogonales, notaciones, exportación), no como código.
- Transferencia de datos en `org.jkiss.dbeaver.data.transfer` (CSV, JSON, SQL, XML, XLSX); la lógica de formatos es
  útil como referencia, pero está escrita para el modelo Java.
- IA en `org.jkiss.dbeaver.model.ai` / `ui.ai`: abstracción de proveedor y contexto; buena referencia conceptual.
- `AGENTS.md` del repo: instrucciones de agentes y convenciones; útil como referencia de proceso, no se copia.

### CloudBeaver
- Webapp modular con `core-*` (fundaciones) y `plugin-*` (features). Regla clara: los `core-*` no dependen de
  `plugin-*`; sin ciclos; se importa por exports públicos. Es una buena referencia de arquitectura de plugins.
- Estado con **MobX**, DI propio (`core-di`), i18n (`core-localization`), theming (`core-theming`), navegación
  (`core-navigation-tree`), conexiones (`core-connections`), ejecución (`core-executor`), tareas (`core-task-manager`).
- El **data grid** (`@dbeaver/react-data-grid`) es un wrapper de un fork de `react-data-grid` con cell editors,
  formatters, búsqueda, DnD de cabeceras y valores reactivos. Depende de `@dbeaver/ui-kit`, `js-helpers`, `react-dnd`
  y `react-translate`. No está publicado en npm (404 en el registry), así que reutilizarlo exige vendorizar/forkear.
- El **SQL editor** (`plugin-sql-editor`, `plugin-sql-editor-codemirror`) está acoplado a `core-di`, MobX, `core-sdk`
  (GraphQL), navegación y al servidor. No es un componente autónomo.
- El **plan de ejecución** (`plugin-sql-editor-execution-plan`) es una referencia útil para el grafo de plan.
- El **DDL viewer** (`plugin-ddl-viewer`), **SQL generator** (`plugin-sql-generator`) y **data export/import**
  (`plugin-data-export`, `plugin-data-import`) son referencias de UX y formatos.
- El **AI chat** (`plugin-ai-chat`, `plugin-connection-ai`) está acoplado al proveedor/GraphQL; se usa como referencia.
- `AGENTS.md` de CloudBeaver: buenas reglas de frontera core/plugin, licencias y pruebas; referencia de proceso.

## Matriz de reutilización

| Pieza | Licencia | Acoplamiento | Veredicto | Cómo |
|---|---|---|---|---|
| Tablas de dialecto SQL (keywords, funciones, quoting, escape, comentarios, delimitador) | Apache-2.0 | Bajo (datos) | **Portar** | Extraer a JSON/Rust en `arka-db-engines`; tests por motor; cabecera + `NOTICE` |
| Puertos y valores por defecto (5432, 3306, 6379…) | Apache-2.0 | Bajo | **Portar** | Semilla del registro de motores |
| Consultas de introspección y DDL | Apache-2.0 | Medio (Java/JDBC) | **Referencia + portar selectivamente** | Reescribir contra `pg_catalog`/`information_schema`/PRAGMA; fixtures reales |
| ERD (modelo y UI) | Apache-2.0 | Alto (Eclipse GEF/Zest) | **Solo referencia** | Construir mapa/ERD propio con React Flow + ELK + canvas |
| CloudBeaver data grid | Apache-2.0 | Medio | **Spike / vendorizar si compensa** | Comparar con `react-data-grid` (MIT) y TanStack Table/Virtual |
| CloudBeaver UI kit | Apache-2.0 | Medio (Ariakit/Tailwind) | **Opcional / referencia** | Design system propio alineado con la marca Arka |
| CloudBeaver SQL editor | Apache-2.0 | Alto (MobX/DI/GraphQL) | **Solo referencia** | Monaco + autocompletado propio desde catálogo |
| CloudBeaver execution plan | Apache-2.0 | Alto | **Solo referencia** | Grafo de plan propio normalizado |
| CloudBeaver data export/import | Apache-2.0 | Medio | **Referencia** | Formatos CSV/JSON/NDJSON/SQL; tests propios |
| CloudBeaver DDL viewer / SQL generator | Apache-2.0 | Medio | **Referencia** | DDL y SQL generado por dialecto, con tests |
| CloudBeaver AI chat | Apache-2.0 | Alto | **Solo referencia** | Puerto `AiCompletionPort` + proveedores propios |
| `plugin-d3js` | Apache-2.0 | Trivial | **No hace falta** | Usar `d3`/React Flow directamente |
| Iconos, logos y marca DBeaver | Marca registrada | — | **Prohibido** | Marca propia Arka DB |
| DBeaver PRO (Redis, MongoDB, drivers) | Propietario | — | **Prohibido** | Drivers Rust (`redis`, `mongodb`) |
| Código Java/OSGi/JDBC | Apache-2.0 | Muy alto | **No** | Rust nativo |
| Componentes EPL/LGPL (JTS, JSch, CTS…) | EPL/LGPL | — | **Evitar** | Alternativas Rust con licencia compatible |

## Plan de reutilización recomendado

1. **Dialectos**: crear `arka-db-engines/src/dialect/<engine>.json` (o Rust) con:
   - palabras clave, funciones, tipos, operadores;
   - quote de identificador y escape de cadena;
   - comentarios de línea/bloque y delimitador;
   - palabras no transaccionales;
   - test SQL (`SELECT 1`);
   - reglas de mayúsculas y `must_be_quoted`.
   Portar desde `PostgreDialect.java`, `MySQLDialect.java`, `SQLiteSQLDialect.java` y `BasicSQLDialect`, con cabecera
   Apache-2.0, aviso de cambios y entrada en `THIRD_PARTY_NOTICES.md`. **No** copiar código Java tal cual: traducir
   datos y reescribir la lógica con tests.
2. **Data grid**: spike de 1–2 días comparando:
   - vendorizar `@dbeaver/react-data-grid` (Apache-2.0) + sus dependencias;
   - `react-data-grid` (MIT) + editores propios;
   - TanStack Table + TanStack Virtual.
   Criterios: licencia, tamaño, virtualización, edición por tipo, accesibilidad, mantenimiento y esfuerzo de
   desacoplar `ui-kit`/`translate`/`dnd`. Si el vendorizado no baja de ~2 días de adaptación, se usa la alternativa MIT.
3. **ERD y plan**: construir propios. DBeaver/CloudBeaver se usan para listar features y patrones de UX, no para
   copiar código.
4. **Formatos**: implementar export/import con tests; usar DBeaver solo como lista de casos límite.
5. **IA**: puerto propio y proveedores; DBeaver como referencia de contexto y seguridad, sin copiar prompts.

## Licencias y cumplimiento

- **GPL-3.0 + Apache-2.0**: compatible. El proyecto es GPL-3.0; el código Apache-2.0 incorporado mantiene su aviso y
  el conjunto se distribuye como GPL-3.0.
- Obligaciones Apache-2.0:
  - incluir una copia de la licencia;
  - conservar avisos de copyright, patentes y atribuciones;
  - indicar los archivos modificados;
  - incluir `NOTICE` si el trabajo original lo trae;
  - no usar marcas del licenciante.
- **No** portar archivos con cabecera EPL/LGPL (JTS, JSch, CTS) sin análisis jurídico y compatibilidad.
- **No** usar logos, iconos o nombres de DBeaver/CloudBeaver como marca de Arka DB.
- Cada pieza portada se registra en [`THIRD_PARTY_NOTICES.md`](../../THIRD_PARTY_NOTICES.md) con:
  repo, archivo, commit/fecha, licencia, cambios y autor del port.
- CI: `cargo deny check` + revisión de `NOTICE` en PRs que toquen `arka-db-engines`.

## Spikes abiertos

| Spike | Pregunta | Criterio de salida |
|---|---|---|
| S-01 Data grid | ¿Vendorizar CloudBeaver o usar MIT? | Decisión en ADR con tamaño, esfuerzo y licencia |
| S-02 Dialectos | ¿Cobertura de keywords/funciones portadas? | Tests contra PG/MySQL/MariaDB/SQLite; > 95 % de los casos de autocompletado |
| S-03 Planes | ¿Normalización PG/MySQL/SQLite suficiente? | `PlanNode` común para 3 motores; tests con planes reales |
| S-04 ERD | ¿React Flow + ELK a 2k/10k? | 60 fps en la prueba de estrés |
| S-05 Redis | ¿Modelo de namespaces útil? | `SCAN` + TTL + memoria con 100k claves de prueba |

## Fuentes

- DBeaver CE: <https://github.com/dbeaver/dbeaver> (rama `devel`, 2026-12-06). Licencia: `LICENSE.md` (Apache-2.0).
- CloudBeaver: <https://github.com/dbeaver/cloudbeaver> (rama `devel`, 2026-12-06). Licencia: `LICENSE` (Apache-2.0).
- Dialectos: `plugins/org.jkiss.dbeaver.ext.postgresql/.../PostgreDialect.java`,
  `plugins/org.jkiss.dbeaver.ext.mysql/.../MySQLDialect.java`,
  `plugins/org.jkiss.dbeaver.ext.sqlite/.../SQLiteSQLDialect.java`.
- ERD: `plugins/org.jkiss.dbeaver.model.erd` y `plugins/org.jkiss.dbeaver.ui.editors.erd`.
- CloudBeaver webapp: `webapp/packages` (145 paquetes), `webapp/common-react/@dbeaver/react-data-grid`,
  `webapp/common-react/@dbeaver/ui-kit`.
- `AGENTS.md` de ambos repos (referencia de proceso).

> Esta auditoría es técnica, no asesoría legal. Antes de distribuir código portado, revisar la licencia final y el
> `NOTICE` con el mantenedor.
