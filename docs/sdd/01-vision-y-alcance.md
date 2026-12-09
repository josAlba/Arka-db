# 01 · Visión y alcance

## Visión
**Arka DB** es el gestor de bases de datos que **se ve**. Al abrirlo no hay un árbol gris ni una lista de conexiones:
hay un **mapa vivo de servidores y bases de datos** donde el estado (en línea, consultando, solo lectura, con errores,
producción) se lee de un vistazo. La columna izquierda tiene todos los servidores; el centro es el mapa; el inspector
cuenta el detalle. Cuando entras en un esquema, el mapa se convierte en un **grafo ER** de tablas, vistas y relaciones.

Hereda de Arka la calma visual, el color con significado y el movimiento que informa; de DBeaver y DataGrip, la
profundidad de herramientas (SQL, datos, DDL, planes, migraciones), pero sin su peso ni su laberinto de menús.

## Problema
- Los gestores actuales son potentes pero **opacos**: el esquema está escondido en árboles, las relaciones no se ven y
  el impacto de un cambio se descubre tarde.
- Son **pesados**: JVM, cientos de plugins, arranque lento y consumo alto.
- Las acciones destructivas dan miedo y no muestran su efecto antes de ejecutarse.
- El contexto se pierde entre pestañas: conexión, esquema, consulta, resultado, plan y migración viven en sitios distintos.
- Los equipos pequeños no necesitan un servidor ni colaboración en la nube: necesitan una app local, rápida y segura.

## Usuarios objetivo
| Persona | Necesidad |
|---|---|
| **Backend / full-stack** | Ver el esquema, consultar, editar datos y entender relaciones sin cambiar de herramienta |
| **Data engineer / analista** | Explorar catálogos, lanzar SQL, explicar planes y exportar resultados |
| **DBA / SRE** | Ver salud de servidores, conexiones activas, bloqueos, consultas lentas y aplicar cambios con red de seguridad |
| **Estudiante / junior** | Aprender viendo el esquema, el SQL generado y el plan de ejecución |
| **Equipo pequeño** | Una app local, sin servidor, con credenciales en el llavero y sin telemetría |

## Objetivos (v1.0)
- **O1. Mapa de inicio**: lienzo central con servidores y bases de datos como nodos, **sin aristas**, con estado,
  agrupación, zoom semántico y disposición persistente. Columna izquierda con todos los servidores, búsqueda y filtros.
- **O2. Multi-motor**: PostgreSQL, MySQL, MariaDB, SQLite y Redis en v1; SQL Server y MongoDB en v1.x.
- **O3. Catálogo e introspección**: bases, esquemas, tablas, vistas, columnas, índices, claves, rutinas, triggers y tipos,
  con detalle, DDL y búsqueda global.
- **O4. Grafo ER**: tablas y vistas como nodos; claves foráneas, vistas y dependencias como aristas; layouts, foco,
  filtros, zoom semántico y exportación.
- **O5. SQL editor**: editor propio en Rust con resaltado (`syntect`), dialecto, autocompletado, formato, snippets,
  multi-sentencia, parámetros y ejecución con streaming, cancelación y límite de filas.
- **O6. Resultados**: grid virtualizado, múltiples result sets, mensajes, tiempos, exportación y plan de ejecución visual.
- **O7. Datos**: explorar, filtrar, ordenar, editar en línea con transacción, vista previa del SQL y concurrencia optimista.
- **O8. Esquema y migraciones**: DDL, comparación entre conexiones/instantáneas, plan de migración con impacto y aplicación segura.
- **O9. Redis**: keyspace con `SCAN`, inspector de claves, TTL, memoria, consola y mapa de namespaces.
- **O10. Seguridad**: llavero, solo lectura, guardia de producción, detección de SQL destructivo y auditoría redactada.
- **O11. Productividad**: paleta de comandos `Ctrl/Cmd+K`, atajos, historial, consultas guardadas, i18n es/en y accesibilidad AA.
- **O12. IA opcional**: NL→SQL, explicar y optimizar con el plan, y preguntas sobre el esquema, con clave propia y sin ejecutar nada.

## Fuera de alcance (v1.0)
- Servidor, nube, cuentas, colaboración en tiempo real y sincronización de ajustes.
- JDBC/ODBC universal o los 350+ drivers de DBeaver. Se usan drivers nativos Rust por motor (ADR-0002).
- Oracle, DB2, Cassandra, Snowflake y el largo etcétera. La arquitectura de adaptadores lo permite; no está en v1.
- IDE de código, debugger de procedimientos almacenados, ETL/ELT y modelado dimensional completo.
- Edición visual de procedimientos, triggers y eventos complejos (se muestra su DDL y se edita como SQL).
- Telemetría, publicidad o cualquier llamada a la red que el usuario no haya configurado.

## Métricas de éxito
- Un usuario nuevo conecta su primera base de datos y ve el mapa en **< 60 s**.
- El mapa se mantiene a **60 fps** con 200 servidores y 2 000 bases de datos; el esquema con 2 000 tablas y 10 000 aristas.
- **0** acciones destructivas sin previsualización y confirmación.
- **0** credenciales en logs, exportaciones o UI.
- Cancelar una consulta en **< 500 ms** y poder seguir usando la conexión.
- Un usuario encuentra una tabla por búsqueda global en **< 2 s** en un esquema de 5 000 objetos.

## Requisitos no funcionales
| ID | Requisito |
|---|---|
| NFR-1 | Arranque < 1,5 s en hardware medio; primera ventana útil sin esperar a todas las conexiones |
| NFR-2 | Mapa a 60 fps con 200 servidores / 2 000 bases; virtualización y zoom semántico |
| NFR-3 | Esquema a 60 fps con 2 000 tablas / 10 000 aristas; aristas en canvas y nodos virtualizados |
| NFR-4 | Primeras 200 filas < 300 ms tras el primer `RowBatch`; grid virtualizado para 1 000 000 de filas |
| NFR-5 | Cancelación < 500 ms; timeout configurable por conexión |
| NFR-6 | Memoria < 300 MB con 10 conexiones y una consulta de 100 000 filas paginada |
| NFR-7 | Offline salvo las conexiones que el usuario abra y la IA si la configura |
| NFR-8 | i18n español/inglés desde v1.0; español por defecto |
| NFR-9 | WCAG 2.1 AA: foco visible, roles ARIA, teclado completo, movimiento reducido |
| NFR-10 | Windows 10+, macOS 13+ y Linux x64 (AppImage y .deb) |
| NFR-11 | Sin telemetría por defecto; sin red no solicitada |
| NFR-12 | Actualización firmada y verificable a partir de 1.0 |
| NFR-13 | SQL de hasta 1 MB se envía completo y se ejecuta; el resaltado se degrada por encima de 20 000 caracteres sin bloquear |
| NFR-14 | 10 000 filas por sentencia por defecto; primer lote < 300 ms; la UI no re-renderiza todo el grid por cada batch |
| NFR-15 | Consultas repetidas reutilizan sesión/pool cuando el motor lo permite; overhead de apertura < 50 ms en local |

## Identidad y marca
- **Logo**: arca blanca con una base de datos naranja sobre fondo cálido (ámbar → naranja → rojo).
  Ver [`docs/brand/`](../brand/README.md).
- **Color**: acento naranja `#FF7A18`; neutros cálidos; el naranja intenso se reserva para acción, foco y consulta en curso.
- **Tono**: español claro y directo, sin jerga innecesaria. Los errores dicen qué pasó, por qué y cómo arreglarlo.
- **Sensación**: sala de control cálida, no fría; densa en información pero en calma cuando todo está bien.

## Restricciones de arquitectura (obligatorias)

Estas restricciones **no son opcionales** y se verifican en CI (ver [00](00-constitucion.md) XI y
[03](03-arquitectura.md#reglas-de-arquitectura-obligatorias-y-verificación)):

- **DDD**: dominio Rust puro, sin E/S/async/Tauri/drivers/reloj/serde; invariantes en agregados y VOs.
- **CQRS**: commands mutan y devuelven `()`/id; queries no mutan; un handler por mensaje.
- **SOLID + Hexagonal**: puertos pequeños, dependencias hacia dentro, composition root único, adaptadores sustituibles.
- **TDD**: sin código de producción sin test rojo; cobertura dominio+aplicación ≥ 90 %.
- **Prohibiciones**: `panic!`/`unwrap()`/`expect()` fuera de tests, shell, secretos fuera del llavero, SQL concatenado.
- **Verificación**: `architecture.rs` y `cqrs.rs` bloquean el PR; el checklist de [AGENTS.md](../../AGENTS.md) lo repite.

## Supuestos y decisiones abiertas
- **Stack**: Tauri 2 + Rust (DDD/CQRS) + UI Leptos CSR/WASM + Trunk (ADR-0010).
- **Drivers**: nativos Rust por motor, sin JVM ni JDBC (ADR-0002).
- **Reutilización**: se portan metadatos de dialectos de DBeaver CE (Apache-2.0) con atribución; no se adopta su
  arquitectura ni su UI. CloudBeaver se usa como referencia y, si el spike lo valida, se vendoriza su data grid
  (ADR-0006 y [auditoría](../research/dbeaver-audit.md)).
- **IA**: opcional, multi-proveedor, clave del usuario (ADR-0008).
- **Nombre**: «Arka DB»; binario `arka-db`; paquete `arka-db`.
