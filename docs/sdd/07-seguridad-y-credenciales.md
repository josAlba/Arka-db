# 07 · Seguridad y credenciales

## Modelo de amenazas

| Amenaza | Vector | Mitigación |
|---|---|---|
| Robo de credenciales | SQLite, logs, exportaciones, portapapeles, IA | Llavero del sistema; referencias opacas; redacción; nunca exportar secretos por defecto |
| Inyección SQL | Nombres de objetos, filtros, SQL generado | Identificadores citados por dialecto; valores parametrizados; sin concatenación |
| Acción destructiva accidental | `DROP`, `TRUNCATE`, `DELETE` sin `WHERE`, migración | Wizard, previsualización, SQL exacto, confirmación tipada, transacción/backup |
| Escritura en producción | Entorno `prod` | Solo lectura por defecto; desbloqueo explícito; confirmación |
| Ejecución de comandos | Shell, drivers, extensiones | Sin shell; `tokio::process::Command` con args en array; sin plugins arbitrarios |
| Fuga por IA | Prompt con datos sensibles | Opt-in, redacción, clave propia, proveedor local opcional |
| MITM en túnel/TLS | SSH/TLS mal validado | TOFU de huella; `verify-full`; certificados de cliente |
| Cadena de suministro | Dependencias Rust (motor y UI WASM) | `cargo deny`, `cargo audit`, versiones fijadas, revisión de licencias |
| Licencias | Código copiado sin aviso | Auditoría, `NOTICE`, cabeceras, CI de licencias |

## Credenciales

- **Solo** en el llavero del sistema (`keyring`):
  - `connection.<id>.password`
  - `connection.<id>.ssh.password`
  - `connection.<id>.ssh.passphrase`
  - `ai.<provider>.apiKey`
- El perfil guarda `SecretRef` (opaco), usuario y método; **nunca** la contraseña.
- La UI solo recibe `hasPassword: bool` / `hasApiKey: bool`; jamás el valor.
- Al probar una conexión, el secreto se resuelve en el backend y se pasa al driver en memoria; no se serializa.
- Al exportar conexiones, los secretos se excluyen por defecto. La opción «cifrar con contraseña» usa `age` o
  AES-GCM con clave derivada (Argon2id) y lo indica claramente.
- Los logs, la auditoría y los mensajes de error redactan: contraseñas, cadenas de conexión, tokens, cabeceras
  `Authorization`, literales de `INSERT`/`UPDATE` sensibles (configurable).

## Solo lectura y producción

### `ReadOnlyPolicy`
```rust
pub enum ReadOnlyPolicy {
    Writable, // dev/staging: escritura permitida
    Locked,   // prod: solo lectura hasta desbloqueo explícito de sesión
}
```

- Una conexión `prod` nace en `Locked`.
- Para escribir: botón «Desbloquear escritura» → explica el riesgo → pide escribir el nombre del servidor →
  desbloquea **solo la sesión actual** (no persiste) y muestra un banner rojo mientras dure.
- Al cerrar la pestaña o reiniciar, vuelve a `Locked`.
- El adaptador comprueba la política **antes** de enviar la sentencia; no confía en la UI.
- `SELECT`, `EXPLAIN` sin `ANALYZE` y metadatos están permitidos en solo lectura.
- En Redis, los comandos de escritura (`SET`, `DEL`, `FLUSHALL`, `CONFIG SET`…) se bloquean.

## SQL destructivo

- Detección conservadora en el dominio (`SqlStatement::is_destructive`):
  - `DROP`, `TRUNCATE`, `ALTER` destructivo, `DELETE`/`UPDATE` sin `WHERE`, `FLUSHALL`, `FLUSHDB`,
    `CONFIG SET` peligroso, `GRANT`/`REVOKE` masivo.
  - Si el parser no está seguro, **pide confirmación** (falso positivo aceptable; falso negativo no).
- Wizard de ejecución:
  1. **SQL exacto** que se va a ejecutar.
  2. **Impacto** (tablas, filas estimadas, dependencias, riesgo).
  3. **Estrategia** (transacción, backup/instantánea, ventana).
  4. **Confirmación** (checkbox + nombre del objeto para `breaking` en prod).
- Si el motor no soporta transacciones DDL, se avisa y se ofrece backup/instantánea previa.
- La auditoría registra la sentencia, el usuario, la hora, la duración y el resultado.

## Salud y diagnóstico

- Las consultas de salud son de solo lectura y usan catálogos/vistas del sistema; nunca leen filas de usuario.
- Se ejecutan con el usuario de la conexión: si no tiene permiso, la métrica se marca «No disponible»; no se eleva
  privilegio ni se pide la contraseña de superusuario.
- Las consultas activas y de bloqueo se redactan (sin literales sensibles) antes de mostrarse o auditarse.
- Sin telemetría: el histórico de 5 minutos es local y se descarta al cerrar la sesión.
- Cancelar una sesión desde el inspector exige confirmación y respeta `ReadOnlyPolicy` (cancelar no es escribir datos,
  pero se audita).
- Las consultas del motor (`pg_stat_statements`, `performance_schema`, `SLOWLOG`) se muestran **redactadas**: sin
  literales, valores ni datos de usuario. Abrir una en el editor no la ejecuta.
- Nunca se instala una extensión ni se cambia la configuración del servidor para obtener métricas; si falta, se
  explica cómo hacerlo y se marca «No disponible».

## Optimización asistida

- El asesor es de **solo lectura**: recopila estadísticas, esquema e historial; nunca crea índices ni ejecuta DDL.
- Las propuestas `CREATE INDEX`/`DROP INDEX` se abren en el editor o en el wizard de migración; aplicar exige F-09.4.
- El historial local y las muestras se redactan: sin literales, valores ni filas.
- La IA es opt-in; el informe de reglas funciona sin red. Si se activa, se muestra qué se envía y se puede usar Ollama
  local.
- El muestreo periódico tiene intervalo, retención y cancelación; no se ejecuta en bucle sin consentimiento.
- Si no hay permisos, no se eleva privilegio ni se instala una extensión: se marca «No disponible» con instrucciones.

## Dumps y restauración

- Las credenciales **nunca** van en la línea de comandos, en el nombre del archivo ni en logs.
- Se pasan por un archivo temporal con permisos `0600` (`PGPASSFILE`, `--defaults-extra-file`), se borra al terminar y
  se redacta cualquier error que lo mencione.
- El destino se escribe en un temporal del mismo directorio y se renombra al completar; un dump cancelado no deja un
  archivo válido a medias.
- Restaurar es una operación destructiva: en producción exige confirmación tipada del nombre de la base y una copia
  de seguridad previa por defecto.
- El dump avisa si contiene datos sensibles; nunca incluye credenciales ni el contenido del llavero.
- Cada dump/restore se audita con conexión, archivo, hash, tamaño, duración y resultado, sin secretos.

## SQL generado

- Identificadores: `"..."` en PostgreSQL/SQLite, `` `...` `` en MySQL/MariaDB, `[...]` en SQL Server; escape interno
  correcto y rechazo de `\0`.
- Valores: siempre parámetros (`$1`, `?`); el SQL de previsualización puede mostrar literales, pero la ejecución
  usa parámetros.
- `WHERE` de edición/borrado construido con la PK original; si no hay PK, edición deshabilitada.
- Límite de filas afectadas; por encima, confirmación extra.
- Nombres de esquema/tabla/columna validados contra el catálogo antes de citar; nunca se confía en el texto del usuario.

## Túneles y TLS

- SSH con el OpenSSH del sistema ([ADR-0011](../adr/0011-tunel-ssh-con-openssh.md)); clave privada, contraseña o
  agente; passphrase en llavero.
- Huella del host (TOFU): se muestra y se guarda; si cambia, se bloquea y se avisa.
- El host del destino y el del servidor SSH se validan en el dominio (`connections.invalid-host` /
  `connections.invalid-ssh`): nombre de máquina (letras, dígitos, `-`, `_`, `.`), IPv4 o literal IPv6. Se rechazan
  `@`, `#`, `?`, `/`, `:` de puerto, espacios y caracteres de control, porque el host se interpola en URLs
  (`redis://host:puerto`, InfluxDB) y en `ssh -L`; un `attacker@evil` cambiaría el destino real. Los literales IPv6
  se escriben entre corchetes al construir URLs y reenvíos (#59).
- TLS:
  - `disable` (solo local), `prefer`, `require`, `verify-ca`, `verify-full`.
  - Certificados de cliente y CA configurables; se guardan como archivos referenciados, no como secretos en SQLite.
- Timeouts de conexión y de handshake; errores claros.

## IA y privacidad

- La IA es **opt-in**. Sin configurar, no hay llamadas de red.
- Proveedores: OpenRouter, Anthropic, OpenAI y Ollama local.
- Antes de enviar: se redactan secretos, cadenas de conexión y, si el usuario lo pide, PII/literales.
- El contexto se limita al esquema/consulta/plan necesarios; se muestra un resumen de lo que se envía.
- La respuesta es una **sugerencia**; nunca se ejecuta automáticamente.
- La clave vive en el llavero; la UI solo ve `hasApiKey`.
- Sin telemetría. Si algún día se añade, será opt-in y documentada.
- Gravatar es opt-in: solo si el usuario escribe su correo en el perfil, la UI pide la foto a
  `www.gravatar.com` con el hash SHA-256 del correo (único origen externo permitido en `img-src`).

## Auditoría y logs

- Auditoría local en SQLite: `audit_entries` con `connection`, `action`, `sql_redacted`, `risk`, `started_at`,
  `duration_ms`, `rows`, `outcome`, `origin`.
- Retención configurable (por defecto 90 días); exportación CSV/JSON.
- Logs de aplicación con niveles; nunca secretos. `tracing` con campos redactados.
- El usuario puede borrar la auditoría y los datos locales desde Ajustes.

## Cadena de suministro y licencias

- `cargo deny check` en CI: licencias permitidas (MIT, Apache-2.0, BSD, ISC, MPL-2.0; GPL-3.0 para el proyecto),
  vulnerabilidades y duplicados.
- `cargo audit`/`cargo deny` para el motor y para el workspace de la UI.
- Dependencias fijadas (`Cargo.lock` raíz y `ui/Cargo.lock`); actualizaciones revisadas.
- Toda reutilización de DBeaver/CloudBeaver (Apache-2.0) se registra en `THIRD_PARTY_NOTICES.md`, con cabeceras y
  aviso de cambios. Prohibido DBeaver PRO, marcas/logos y componentes EPL/LGPL incompatibles sin análisis.
- El proyecto es GPL-3.0; Apache-2.0 es compatible con GPLv3. El conjunto distribuido sigue siendo GPL-3.0.

## Respuesta a incidentes

1. Revocar credenciales en el motor y rotarlas.
2. Borrar la caché local de la conexión afectada.
3. Revisar la auditoría y los logs redactados.
4. Publicar un aviso si afecta a una release.
5. Añadir un test de regresión y actualizar el SDD/ADR.

## Checklist de seguridad por PR
- [ ] Sin secretos en código, tests, fixtures, logs ni SQLite.
- [ ] Sin `Command::new("sh")` ni interpolación de strings en procesos.
- [ ] Identificadores citados y valores parametrizados.
- [ ] `ReadOnlyPolicy` comprobada en el adaptador, no solo en la UI.
- [ ] Destructivo con wizard y confirmación.
- [ ] Redacción en auditoría/logs.
- [ ] Dependencias y licencias revisadas.
