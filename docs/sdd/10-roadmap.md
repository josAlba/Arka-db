# 10 · Roadmap por oleadas

Cada oleada es un *milestone* y termina en una release. Se empieza por un **MVP** pequeño y usable; las siguientes
añaden capacidad sin romper lo anterior. Cada feature debe cumplir las reglas obligatorias de
[00 · Constitución](00-constitucion.md) XI.

| Oleada | Versión | Objetivo | Specs |
|---|---|---|---|
| **0 · Fundaciones** | 0.0.x | SDD, agentes, scaffold, contrato IPC, shared kernel, test de arquitectura, CI y pipeline de release | — |
| **1 · MVP “Ver y consultar”** | 0.1.0 | Conexiones, columna izquierda, **mapa de inicio sin aristas**, catálogo, grafo ER básico, editor SQL y resultados con streaming/cancelación, línea de tiempo por fases, PostgreSQL + SQLite, solo lectura | F-01.1–01.5, F-02.1–02.4, F-03, F-04.1–04.4, F-06.1–06.4, F-07.1–07.4, F-07.7–07.8, F-11.1, F-12, F-13, F-15.1, F-17 |
| **2 · Multi-motor** | 0.2.0 | MySQL/MariaDB, Redis, SSH/TLS, pool, planes PostgreSQL/MySQL, salud y diagnóstico con conexiones, tamaño, sesiones y bloqueos | F-01.6, F-02.5, F-06.5, F-07.5–07.6, F-10.1–10.3, F-15.1–15.4 |
| **3 · Datos y esquema** | 0.3.0 | Explorador/edición de datos, DDL, diff de esquemas, migraciones con impacto, dumps/restauración y auditoría | F-08, F-09, F-11.2–11.3, F-18 |
| **4 · Grafo inteligente** | 0.4.0 | Impacto, linaje de vistas, mapa de uso, plan visual completo, namespace Redis, rendimiento 2k/10k | F-04.5–04.6, F-05, F-07.5, F-10.4 |
| **5 · IA y productividad** | 0.5.0 | Asistente opcional, edición inline del SQL con diff, pestaña Optimizar con reglas e IA, import/export, ERD export, doctor, i18n y accesibilidad completa | F-14, F-20, F-21, F-16, F-15.4, F-17 |
| **6 · Catálogo de motores** | 0.6.0 | Catálogo visual estilo DBeaver, registro de adaptadores, motores por protocolo y matriz de capacidades (20–30 nativos) | F-19 |
| **7 · 1.0** | 1.0.0 | Firma/notarización, auto-update firmado, SQL Server/MongoDB, documentación de usuario y estabilidad | NFR-*, F-01.6, F-02.5, F-06.5, F-07.6 |

## Criterio de salida del MVP (0.1.0)
Un usuario nuevo:
1. Instala Arka DB en Windows, macOS o Linux.
2. Crea una conexión PostgreSQL o abre un SQLite.
3. Ve la columna izquierda con su servidor y el **mapa central sin aristas** con el estado.
4. Abre el esquema y ve el grafo ER de tablas y claves foráneas.
5. Escribe y ejecuta una consulta con autocompletado; ve las filas llegar en streaming.
6. Cancela una consulta larga y la conexión sigue usable.
7. Todo sin abrir una terminal y sin credenciales fuera del llavero.

## Hitos de calidad por oleada
- **0**: `architecture.rs` y `cqrs.rs` existen y fallan si se rompe la regla.
- **1**: cobertura dominio+aplicación ≥ 90 %; mapa y grid a 60 fps con 50 servidores/1 000 filas.
- **2**: contract tests de los 5 motores v1 en CI; cancelación < 500 ms en todos.
- **3**: toda migración destructiva probada con wizard y auditoría; 0 escrituras accidentales en prod.
- **4**: 2 000 tablas / 10 000 aristas a 60 fps; impacto y linaje con tests de fixtures.
- **5**: auditoría a11y sin violaciones; i18n completo; IA opt-in y redactada.
- **6**: instaladores firmados, auto-update verificado, crash-free ≥ 99,5 % en beta.

## Riesgos y mitigaciones
| Riesgo | Mitigación |
|---|---|
| Drivers nativos tienen menos cobertura que JDBC | Empezar por PG/SQLite/MySQL/Redis; contract tests; matriz de capacidades explícita |
| Introspección heterogénea | Modelo normalizado + `None` para lo no soportado; fixtures reales |
| Rendimiento del grafo | Canvas para aristas, virtualización, layout en worker, presupuestos medidos |
| Edición de datos peligrosa | Solo lectura por defecto en prod, PK obligatoria, transacción, preview |
| Reutilización con licencias | Auditoría, `NOTICE`, CI de licencias, nada de PRO |
| Complejidad de la UI | Design system propio y pequeño; una pantalla principal clara; wizards |

## Fuera de roadmap (por ahora)
- Colaboración en tiempo real, servidor, cuentas y nube.
- JDBC/ODBC universal y catálogo de 350+ drivers.
- ETL, modelado dimensional, BI y dashboards.
- Edición visual de procedimientos/triggers complejos.
- Plugins de terceros.
