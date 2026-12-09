# ADR-0013 · Catálogo de motores y adaptadores nativos

- **Estado**: aceptada
- **Fecha**: 2026-12-08
- **Decisores**: mantenedor
- **Relacionado**: [02 · Especificación](../sdd/02-especificacion-funcional.md) F-19, [06 · Motores](../sdd/06-motores-y-adaptadores.md), [ADR-0002](0002-motores-nativos-rust.md), [ADR-0003](0003-cqrs-ddd-solid-obligatorios.md)

## Contexto
DBeaver muestra una rejilla con más de 350 motores porque se apoya en JDBC/JVM y en drivers de terceros. Arka DB es
una app Rust local, sin JVM ni JDBC ([ADR-0002](0002-motores-nativos-rust.md)), con puertos y adaptadores estrictos.
Se quiere una experiencia de catálogo equivalente (buscar, ver estado, elegir motor, ver capacidades) sin prometer
350 integraciones que no existen ni copiar recursos de DBeaver.

## Decisión
- **Registro estático** de motores en `arka-db-engines`: `DriverDescriptor` con id, nombre, familia, protocolo, estado
  (`disponible`, `beta`, `previsto`, `comunidad`), versión mínima, puerto, transportes, autenticación, icono y
  `EngineCapabilities`.
- **Un adaptador por protocolo**, no por marca cuando el protocolo es compatible:
  - PostgreSQL wire: PostgreSQL, CockroachDB, TimescaleDB, YugabyteDB, Redshift, Greenplum, QuestDB.
  - MySQL wire: MySQL, MariaDB, TiDB, OceanBase, SingleStore, PlanetScale.
  - SQLite/libSQL; DuckDB con adaptador propio.
  - HTTP/nativo: ClickHouse, InfluxDB, Couchbase, Cassandra/Scylla, MongoDB, Elasticsearch, Neo4j.
- La UI muestra el catálogo completo con estados; solo los adaptadores existentes y probados son seleccionables.
- **Sin JDBC/ODBC ni plugins arbitrarios de terceros en v1.** Un puente JDBC requeriría un ADR nuevo que sustituya
  ADR-0002, con análisis de seguridad (JVM, ejecución de código, actualizaciones, licencias) y empaquetado.
- **Objetivo 1.x: 20–30 motores nativos** con contract tests y documentación, no 350. La amplitud se gana por
  protocolo y por contribuciones revisadas, no por cantidad anunciada.
- **Marca y licencias**: se pueden usar los **logos oficiales de los motores** para identificarlos, con estas
  condiciones: fuente con licencia compatible (Simple Icons, CC0), aviso en `THIRD_PARTY_NOTICES.md`, sin sugerir
  afiliación ni endoso y con fallback a iniciales si falta el logo. Nunca se copian logos, iconos, capturas ni textos
  de DBeaver ni de la competencia.

## Consecuencias
- **Positivas**: experiencia de catálogo clara; una base sólida para crecer; menos código repetido por marca; el
  usuario sabe qué funciona de verdad; sin dependencia de JVM.
- **Negativas**: no se alcanza la lista de 350 a corto plazo; cada protocolo nuevo exige adaptador y tests; algunos
  motores propietarios solo ofrecen drivers JDBC/ODBC y quedarán fuera o en un puente futuro.
- **Neutrales**: el catálogo puede listar motores previstos como hoja de ruta, sin botón de conexión.

## Alternativas consideradas
| Alternativa | Por qué no |
|---|---|
| Adoptar JDBC/JVM ahora | Contradice ADR-0002; seguridad, tamaño y empaquetado; otro runtime |
| Un adaptador por marca aunque comparta protocolo | Duplica código y diverge; mejor dialecto + capacidades |
| Copiar la lista y los iconos de DBeaver | Marcas y licencias; además anunciaría motores no soportados |
| Plugins de terceros sin revisión | Rompe la seguridad, la licencia y la regla de dependencias |
| Prometer 350 motores en el README | Incumple la regla de no prometer features no implementadas |

## Verificación
- Test de que el catálogo no anuncia como `disponible` un motor sin adaptador registrado.
- Test de que cada `disponible`/`beta` tiene contract test de catálogo y, si aplica, de ejecución.
- Test de búsqueda/filtros y navegación por teclado del catálogo.
- Revisión de licencias de iconos y nombres de terceros.
- Si se propone JDBC: ADR nuevo, no una excepción en el código.
