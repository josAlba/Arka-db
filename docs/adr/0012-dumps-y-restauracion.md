# ADR-0012 · Dumps, restauración y copias de seguridad

- **Estado**: aceptada
- **Fecha**: 2026-12-08
- **Decisores**: mantenedor
- **Relacionado**: [02 · Especificación](../sdd/02-especificacion-funcional.md) F-18, [06 · Motores](../sdd/06-motores-y-adaptadores.md), [07 · Seguridad](../sdd/07-seguridad-y-credenciales.md), [ADR-0002](0002-motores-nativos-rust.md), [ADR-0007](0007-seguridad-credenciales-modo-lectura.md)

## Contexto
Un gestor de bases de datos tiene que permitir sacar una copia antes de un cambio y restaurarla si algo sale mal.
Reimplementar en Rust un dump completo de PostgreSQL o MySQL (tipos, secuencias, funciones, triggers, permisos,
`COPY`, `DELIMITER`, codificaciones, versiones) es un proyecto enorme y frágil. Al mismo tiempo, el proyecto prohíbe
usar shell, guardar credenciales fuera del llavero y añadir dependencias o binarios sin revisar licencias.

## Decisión
- **PostgreSQL y MySQL/MariaDB** usan los clientes oficiales instalados en el equipo (`pg_dump`, `pg_restore`, `psql`,
  `mysqldump`/`mariadb-dump`, `mysql`/`mariadb`) a través de `tokio::process::Command` con **argumentos en array**.
  Arka DB **no los empaqueta ni redistribuye**: los detecta, permite configurar su ruta y, si faltan, explica cómo
  instalarlos.
- **SQLite** usa la API de backup de `rusqlite` (copia consistente sin binario externo); el dump SQL se genera en Rust.
- Las credenciales viajan por un archivo temporal con permisos `0600` (`PGPASSFILE` o `--defaults-extra-file`), se
  borra al terminar y nunca aparecen en `argv`, logs, auditoría ni UI.
- Todo dump/restore es un **trabajo en segundo plano** (`BackupJob`): progreso, cancelación, escritura atómica
  (temporal + `rename`) y checksum SHA-256.
- La restauración se **planifica** antes de ejecutar (`RestorePlan`): objetos, riesgo y si el motor permite transacción.
  En producción exige confirmación tipada y copia previa por defecto.
- Un puerto `BackupRunner`/`RestoreRunner` aísla los adaptadores; el dominio no conoce procesos ni drivers.

## Consecuencias
- **Positivas**: dumps compatibles con las herramientas oficiales; menos código frágil; restauración realista;
  el usuario conserva el control de qué binarios instala; sin problemas de licencias por redistribución.
- **Negativas**: hace falta un diagnóstico de herramientas y una ruta manual; los formatos y mensajes de error varían
  por versión; los tests de integración dependen de Docker y de los clientes instalados.
- **Neutrales**: la UI debe gestionar archivos y trabajos largos; el resultado se audita como cualquier otra mutación.

## Alternativas consideradas
| Alternativa | Por qué no |
|---|---|
| Reimplementar `pg_dump`/`mysqldump` en Rust | Enorme, frágil y difícil de mantener al día por versión |
| Empaquetar los binarios oficiales | Tamaño, actualizaciones y licencias de redistribución |
| Ejecutar un shell (`sh -c`) | Prohibido por seguridad y por inyección de argumentos |
| Solo exportar datos a CSV/JSON | No conserva DDL, secuencias, triggers ni tipos; no sirve para restaurar |
| Depender de un servicio en la nube | Contradice la app local y la privacidad |

## Verificación
- Tests unitarios del constructor de argumentos: sin secretos, sin shell, rutas y formatos correctos.
- Test de archivo temporal `0600` y borrado garantizado incluso si falla el proceso.
- Test de dump/restore SQLite sin binarios externos.
- Tests de integración (ignorados sin Docker/clientes) con PostgreSQL y MySQL: dump → restaurar en una base vacía →
  comparar esquema y filas.
- Test de cancelación: no queda archivo temporal ni proceso hijo.
- Auditoría sin secretos y con checksum.
