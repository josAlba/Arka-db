# ADR-0001 · Tauri 2 + Rust + React 19

> **Sustituida parcialmente por [ADR-0010](0010-ui-en-rust.md)** (2026-12-06): la UI pasa a Rust con Leptos. El resto
> —Tauri 2 como shell y Rust para el motor— sigue vigente.

- **Estado**: sustituida parcialmente por [ADR-0010](0010-ui-en-rust.md)
- **Fecha**: 2026-12-06
- **Decisores**: mantenedor
- **Relacionado**: [ADR-0002](0002-motores-nativos-rust.md), [ADR-0004](0004-mapa-y-grafo.md)

## Contexto
Arka DB necesita ser una app de escritorio multiplataforma, liviana, visual y con un motor de datos de alto
rendimiento. El lenguaje del motor debe ser Rust (requisito del proyecto: CQRS, DDD, SOLID, TDD). La UI necesita
grafos, animaciones, un editor SQL y un grid de datos con ecosistema maduro.

## Decisión
Usar **Tauri 2** como shell, **Rust** para todo el backend (dominio, aplicación, adaptadores y drivers) y
**React 19 + TypeScript + Vite** para la UI, con **Motion** para animaciones y **React Flow + ELK** para los grafos.
La UI es un cliente tipado sobre IPC; no contiene reglas de negocio.

## Consecuencias
- **Positivas**: binarios pequeños frente a Electron; backend Rust rápido y seguro; ecosistema React para Monaco,
  React Flow, TanStack y accesibilidad; multiplataforma; buena separación UI/backend.
- **Negativas**: dos lenguajes y un contrato IPC que mantener; el puente Tauri añade disciplina de serialización.
- **Neutrales**: se puede evaluar Leptos/WASM en el futuro para reducir el frontend a Rust, pero no en v1.

## Alternativas consideradas
| Alternativa | Por qué no |
|---|---|
| Electron + Node | Pesado, mucha memoria, arranque lento; el motor no sería Rust puro |
| Tauri + Leptos (todo Rust) | Atractivo, pero Monaco/React Flow/ecosistema de grid y la velocidad de entrega favorecen React en v1 |
| egui / iced | Excelente rendimiento, pero UI de datos/grafos y accesibilidad menos maduras para este producto |
| App nativa por SO | Coste triplicado; descartado |

## Verificación
- `arka-db-ui` solo importa `arka-db-contract`.
- La regla de dependencias se comprueba en `architecture.rs`.
- Build en Windows, macOS y Linux en CI.
