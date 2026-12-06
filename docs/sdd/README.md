# Arka DB — Software Design Document (SDD)

> **Spec-Driven Development: la especificación manda.** Ninguna línea de código de producción se escribe sin un
> criterio de aceptación aprobado y un test que falle primero (TDD).

> ## ⛔ Reglas de arquitectura obligatorias (bloqueantes)
>
> **DDD + CQRS + SOLID + Hexagonal son requisitos de aceptación, no sugerencias.** Un PR que los viole se rechaza
> aunque funcione, aunque pase los tests funcionales y aunque el usuario lo pida.
>
> - **DDD**: el dominio (`arka-db-core`) es Rust puro, sin E/S, sin async, sin Tauri, sin drivers. Invariantes en
>   agregados y value objects. Un bounded context no importa el dominio de otro.
> - **CQRS**: commands mutan y devuelven `()`/id; queries no mutan y devuelven read models. Un handler por mensaje.
>   Ninguna query escribe; ningún command devuelve un DTO de lectura.
> - **SOLID**: un handler = un caso de uso; puertos pequeños y específicos; adaptadores sustituibles; dependencias
>   hacia dentro; el *composition root* es el único que conoce implementaciones concretas.
> - **Hexagonal**: la aplicación depende de traits (puertos), nunca de infraestructura. Los adaptadores se conectan
>   solo en `arka-db-app`.
> - **Verificación automática**: `cargo test -p arka-db-core --test architecture` falla si se rompe la regla de
>   dependencias, si el dominio hace E/S/async/reloj/serde, si la aplicación salta un puerto o si una query escribe.
>   La CI lo ejecuta en cada PR y es **obligatorio** para fusionar.
> - **Revisión humana**: el checklist de [AGENTS.md](../../AGENTS.md) y de la plantilla de PR repite estas reglas.
>
> Detalle completo en [00 · Constitución](00-constitucion.md) (secciones III–V y XI) y
> [03 · Arquitectura](03-arquitectura.md#reglas-de-arquitectura-obligatorias-y-verificación).

Este directorio es la fuente de verdad del producto. Se lee en orden.

| # | Documento | Contenido |
|---|-----------|-----------|
| 00 | [Constitución](00-constitucion.md) | Principios no negociables: DDD, CQRS, SOLID, TDD, grafo, seguridad, marca |
| 01 | [Visión y alcance](01-vision-y-alcance.md) | Problema, usuarios, objetivos, fuera de alcance, métricas |
| 02 | [Especificación funcional](02-especificacion-funcional.md) | Features `F-XX`, historias de usuario y criterios de aceptación (Gherkin) |
| 03 | [Arquitectura](03-arquitectura.md) | Capas, bounded contexts, buses CQRS, puertos y adaptadores, IPC |
| 04 | [Modelo de dominio](04-modelo-de-dominio.md) | Agregados, entidades, value objects, eventos y lenguaje ubicuo |
| 05 | [UX / UI y grafo](05-ux-ui.md) | Mapa de servidores, grafo del esquema, sistema de diseño, animaciones, accesibilidad |
| 06 | [Motores y adaptadores](06-motores-y-adaptadores.md) | PostgreSQL, MySQL/MariaDB, SQLite, Redis, SQL Server, MongoDB; drivers, introspección, tipos |
| 07 | [Seguridad y credenciales](07-seguridad-y-credenciales.md) | Llavero, solo lectura, producción, SQL destructivo, redacción, cadena de suministro |
| 08 | [Estrategia de testing](08-estrategia-testing.md) | TDD, pirámide, contract tests, testcontainers, E2E, rendimiento |
| 09 | [CI/CD y releases](09-ci-cd-releases.md) | GitFlow, pipelines, empaquetado Windows/macOS/Linux, versionado |
| 10 | [Roadmap](10-roadmap.md) | Oleadas, versiones y correspondencia con las specs |
| 11 | [Asistente IA](11-asistente-ia.md) | IA opcional, multi-proveedor, contexto del esquema, seguridad |

## Documentos de apoyo

| Documento | Contenido |
|-----------|-----------|
| [Auditoría DBeaver/CloudBeaver](../research/dbeaver-audit.md) | Qué se puede reutilizar, licencias, acoplamiento y plan de reutilización |
| [Marca](../brand/README.md) | Logo, paleta, tipografía, movimiento y reglas de uso |
| [Tokens CSS](../brand/tokens.css) | Tokens de color, forma y movimiento listos para la UI |
| [ADRs](../adr/) | Decisiones de arquitectura registradas |

## Flujo SDD

```
Idea ─▶ Spec (02) ─▶ Diseño (03/04/05) ─▶ ADR si hay decisión ─▶ Issue ─▶ Test rojo ─▶ Verde ─▶ Refactor ─▶ PR ─▶ develop
```

1. Toda feature nueva entra como sección en `02-especificacion-funcional.md` con ID (`F-XX`) y criterios de aceptación.
2. Si implica una decisión técnica relevante se crea un ADR en `docs/adr/`.
3. Se crea el issue referenciando el ID de la spec.
4. La implementación sigue TDD estricto (ver [08](08-estrategia-testing.md)).
5. El PR enlaza spec + issue y debe pasar CI.

## Principio rector

**Arka DB se ve.** El arranque no es un árbol de carpetas ni una lista de conexiones: es un **mapa de servidores y
bases de datos** en el que el estado se lee de un vistazo, sin aristas que ensucien el lienzo. La columna izquierda
tiene todos los servidores; el centro es el mapa; el inspector cuenta el resto. El grafo con relaciones (ERD) se abre
cuando el usuario entra en un esquema, no en el inicio.
