# ADRs — Decisiones de arquitectura

Registro de decisiones de Arka DB. Cada ADR explica el contexto, la decisión, las consecuencias y las alternativas.
Si una decisión cambia, se crea una enmienda o un ADR nuevo; no se reescribe la historia.

| ADR | Título | Estado |
|---|---|---|
| [0000](0000-plantilla.md) | Plantilla | — |
| [0001](0001-tauri-rust-react.md) | Tauri 2 + Rust + React 19 | Sustituida parcialmente por 0010 |
| [0002](0002-motores-nativos-rust.md) | Motores nativos Rust, sin JVM/JDBC | Aceptada |
| [0003](0003-cqrs-ddd-solid-obligatorios.md) | CQRS, DDD y SOLID obligatorios y verificados | Aceptada (bloqueante) |
| [0004](0004-mapa-y-grafo.md) | Mapa de inicio sin aristas + grafo ER secundario | Aceptada |
| [0005](0005-ejecucion-streaming-cancelacion.md) | Streaming, backpressure y cancelación | Aceptada |
| [0006](0006-reutilizacion-dbeaver-cloudbeaver.md) | Reutilización Apache-2.0 de DBeaver/CloudBeaver | Aceptada |
| [0007](0007-seguridad-credenciales-modo-lectura.md) | Llavero, solo lectura y guardia de producción | Aceptada |
| [0008](0008-asistente-ia-opcional.md) | Asistente IA opcional multi-proveedor | Aceptada |
| [0009](0009-marca-y-tema-calido.md) | Marca y tema cálido derivados del logo | Aceptada |
| [0010](0010-ui-en-rust.md) | UI en Rust con Tauri 2 + Leptos | Aceptada |
| [0011](0011-tunel-ssh-con-openssh.md) | Túnel SSH con OpenSSH del sistema | Aceptada |
| [0012](0012-dumps-y-restauracion.md) | Dumps, restauración y copias de seguridad | Aceptada |
| [0013](0013-catalogo-de-motores.md) | Catálogo de motores y adaptadores nativos | Aceptada |
| [0014](0014-salud-y-consultas-del-motor.md) | Salud y consultas del motor (puertos separados) | Aceptada |
| [0015](0015-asesor-de-optimizacion.md) | Asesor de optimización con reglas e IA opcional | Aceptada |
| [0016](0016-mapa-de-contextos.md) | Mapa de contextos: connections/catalog upstream | Aceptada |
| [0017](0017-ejecucion-por-sentencias-y-confirmacion.md) | Ejecución por sentencias y confirmación firmada | Aceptada |
| [0018](0018-recibos-de-comando.md) | Recibos de comando (`CommandOutput`) | Aceptada |
| [0019](0019-sesion-de-editor-y-limites.md) | Una sesión del motor por base abierta | Aceptada |

## Convención

- `NNNN-titulo-corto.md`, numeración secuencial.
- Estado: `propuesta`, `aceptada`, `rechazada`, `sustituida por NNNN`.
- Una decisión que cambia no se borra: se marca como sustituida y se enlaza la nueva.
