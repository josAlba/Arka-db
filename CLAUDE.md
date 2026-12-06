# Arka DB — guía para agentes

La fuente de verdad es el SDD: [`docs/sdd/`](docs/sdd/README.md). Empieza por
[`AGENTS.md`](AGENTS.md) y por [`00 · Constitución`](docs/sdd/00-constitucion.md).

## Reglas que no se negocian
1. **DDD + CQRS + SOLID + Hexagonal obligatorios** (ADR-0003). El dominio no hace E/S; la aplicación no importa
   infraestructura; commands mutan y devuelven `()`/id; queries no mutan.
2. **TDD**: sin código de producción sin test rojo. `architecture.rs` y `cqrs.rs` son bloqueantes.
3. **Inicio**: mapa de servidores/bases **sin aristas** + columna izquierda con todos los servidores.
4. **Esquema**: columna izquierda con todas las tablas; selección naranja intenso / relacionadas naranja suave /
   resto gris; aristas con `1:1`, `1:N`, `N:M`.
5. **Seguridad**: credenciales en el llavero; producción en solo lectura; destructivo con wizard; SQL parametrizado.
6. **Licencias**: GPL-3.0; Apache-2.0 compatible con atribución; nada de DBeaver PRO ni marcas.
7. **No push ni release** sin confirmación explícita.

## Fase actual
**Solo definición.** No se crea código, scaffold, `Cargo.toml`, workflows ni componentes hasta que la spec y el ADR
estén aprobados.

## Agentes
Los 10 agentes están en [`.opencode/agents/`](.opencode/agents/). Para Claude Code, el espejo está en
`.claude/agents/` (mismo contenido, frontmatter de Claude).
