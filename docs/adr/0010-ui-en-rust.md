# ADR-0010 · UI en Rust con Tauri 2 + Leptos

- **Estado**: aceptada
- **Fecha**: 2026-12-06
- **Decisores**: mantenedor
- **Sustituye parcialmente**: [ADR-0001](0001-tauri-rust-react.md) (solo la capa de UI)
- **Relacionado**: [ADR-0002](0002-motores-nativos-rust.md), [ADR-0004](0004-mapa-y-grafo.md), [ADR-0009](0009-marca-y-tema-calido.md)

## Contexto

El mantenedor fija un requisito nuevo: **toda la aplicación se escribe en Rust**, incluida la UI. Se mantiene el
objetivo de una app de escritorio multiplataforma, liviana y visual, con motor de datos Rust (DDD + CQRS + SOLID +
Hexagonal + TDD).

ADR-0001 había elegido React 19 + TypeScript + Vite para la UI por el ecosistema de Monaco, React Flow y animaciones.
Ese ecosistema queda fuera de alcance con el nuevo requisito. Hay que decidir cómo se construye la UI sin introducir
JavaScript, TypeScript ni Node en el repositorio.

## Decisión

Usar **Tauri 2** como shell y **Leptos 0.8 en modo CSR** (Rust compilado a WebAssembly) para la UI, empaquetada con
**Trunk**:

- **Rust de extremo a extremo**: dominio, aplicación, adaptadores, drivers, IPC y UI.
- **Sin Node, pnpm, npm, TypeScript ni JSX**. No hay JavaScript escrito a mano: `wasm-bindgen`/Trunk generan el
  glue de carga del WASM y Tauri inyecta su puente IPC.
- La UI depende **solo** de `arka-db-contract`; no conoce drivers, disco, red ni el núcleo.
- **Editor SQL**: editor propio sobre `contenteditable`/`textarea` con resaltado y análisis en Rust
  (`syntect` para resaltado, `sqlparser` para sentencias y detección de SQL destructivo).
- **Grafos**: nodos DOM/canvas y aristas en `<canvas>` mediante `web-sys`; layout determinista en Rust
  (`petgraph` + algoritmos propios), fuera del hilo de render cuando sea necesario.
- **Streaming**: canales IPC de Tauri creados con `wasm-bindgen`/`js-sys`; el contrato y los DTOs no cambian.
- **Animación**: transiciones CSS y utilidades de Leptos; se respeta `prefers-reduced-motion`.

## Consecuencias

### Positivas

- Un solo lenguaje y un solo toolchain (Rust + Trunk), sin Node ni `node_modules`.
- El contrato IPC se comparte de verdad: la UI usa los mismos tipos Rust que el motor.
- Menos superficie de dependencias y de cadena de suministro en el frontend.
- Rendimiento y control del canvas sin capas de framework JavaScript.

### Negativas

- Hay que construir editor SQL, grid virtualizado y grafo; no se heredan Monaco ni React Flow.
- Menos ecosistema de componentes y de pruebas E2E basadas en DOM.
- La accesibilidad (WCAG 2.1 AA) exige trabajo explícito: roles ARIA, foco, teclado y anuncios.
- El binario WASM y su compilación añaden tiempo de build y un target más (`wasm32-unknown-unknown`).
- El puente IPC desde WASM se implementa con `wasm-bindgen`; hay que probarlo en las tres plataformas.

## Alternativas consideradas

| Alternativa | Por qué no |
|---|---|
| React 19 + TypeScript (ADR-0001) | Incumple el requisito de «todo en Rust» |
| egui / iced (GUI nativa) | Sin webview, pero accesibilidad, edición de texto enriquecida y grafos requieren mucho más trabajo y riesgo para el MVP |
| Dioxus | Válido, pero su modo de escritorio diverge de Tauri; se prefiere conservar Tauri, su IPC y su packaging |
| Yew | Válido, pero Leptos ofrece granularidad fina, mejor integración CSR y una curva más directa desde Rust |
| Tauri + UI en JS mínimo | Sigue introduciendo JavaScript; descartado |

## Verificación

- `ui/Cargo.toml` solo depende de `arka-db-contract` (además de Leptos y utilidades WASM).
- `architecture.rs` comprueba que la UI no importa `arka-db-core`, `arka-db-infra`, `arka-db-engines` ni `tauri`.
- No existe `package.json`, `pnpm-lock.yaml`, `tsconfig.json` ni código `.ts`/`.tsx` en `ui/`.
- CI compila la UI con `trunk build --release` para `wasm32-unknown-unknown`.
- La app arranca con `trunk serve` + `cargo run -p arka-db-app` y responde a `system.ping`.
