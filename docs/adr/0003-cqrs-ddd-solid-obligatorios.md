# ADR-0003 · CQRS, DDD y SOLID obligatorios y verificados

- **Estado**: aceptada (bloqueante)
- **Fecha**: 2026-12-06
- **Decisores**: mantenedor
- **Relacionado**: [00 · Constitución](../sdd/00-constitucion.md), [03 · Arquitectura](../sdd/03-arquitectura.md), [08 · Testing](../sdd/08-estrategia-testing.md)

## Contexto
El proyecto exige **CQRS, SOLID y DDD**. Si se dejan como recomendaciones, la presión de entrega los diluye: la UI
empieza a componer SQL, los handlers devuelven DTOs, el dominio importa drivers y el grafo se llena de lógica de
negocio. Eso ya ha pasado en proyectos grandes y es difícil de revertir.

## Decisión
Hacer de **DDD + CQRS + SOLID + Hexagonal** **requisitos de aceptación bloqueantes**, verificados automáticamente:

1. **Regla de dependencias** impuesta por Cargo y por `crates/arka-db-core/tests/architecture.rs`.
2. **Dominio puro**: sin E/S, async, Tauri, drivers, reloj del sistema ni `serde`.
3. **CQRS**: commands mutan y devuelven `()`/id; queries no mutan; un handler por mensaje.
4. **SOLID**: puertos pequeños, adaptadores sustituibles, un caso de uso por handler, composition root único.
5. **TDD**: sin código de producción sin test rojo; cobertura dominio+aplicación ≥ 90 %.
6. **PR bloqueado** si falla `architecture.rs`, `cqrs.rs`, `clippy`, cobertura o el checklist.

## Consecuencias
- **Positivas**: el núcleo se mantiene testeable y portátil; añadir motores/UI no rompe reglas; menos deuda; el
  grafo y el mapa son read models, no lógica dispersa.
- **Negativas**: más ceremony (mensajes, handlers, puertos) y curva de aprendizaje; requiere disciplina en cada PR.
- **Neutrales**: para cambios triviales de UI no se inventan commands; se usan queries/acciones existentes.

## Alternativas consideradas
| Alternativa | Por qué no |
|---|---|
| “Arquitectura recomendada” sin test | Se erosiona con la primera prisa |
| MVC clásico con lógica en servicios | Acopla UI, datos y negocio; difícil de testear sin DB |
| CQRS solo en algunos módulos | Inconsistencia y dos formas de hacer lo mismo |
| Microservicios | Innecesario para una app local; añade red y despliegue |

## Verificación
- `cargo test -p arka-db-core --test architecture`
- `cargo test -p arka-db-core --test cqrs`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo llvm-cov --fail-under-lines 80`
- Checklist de PR (AGENTS.md y plantilla).
- Si una regla impide algo legítimo, se crea un **puerto nuevo**; no se relaja el test.
