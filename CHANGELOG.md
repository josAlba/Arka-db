# Changelog

Todos los cambios relevantes de Arka DB se documentan aquí. Formato basado en
[Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y versionado [SemVer](https://semver.org/lang/es/).

> **Fase actual: definición.** No hay código de producto. Este changelog registra la documentación y las decisiones.

## [Unreleased]

### Added
- SDD completo en `docs/sdd/` (constitución, visión, especificación funcional, arquitectura, dominio, UX, motores,
  seguridad, testing, CI/CD, roadmap e IA).
- Reglas de arquitectura **obligatorias y bloqueantes**: DDD + CQRS + SOLID + Hexagonal (ADR-0003).
- Mapa de inicio **sin aristas** con columna izquierda de todos los servidores (ADR-0004, F-03).
- Grafo ER con columna izquierda de tablas y selección **naranja intenso / naranja suave / gris**, aristas con
  cardinalidad `1:1`, `1:N`, `N:M` (F-04, ADR-0004).
- Marca: logo vectorial, paleta cálida derivada y tokens CSS (`docs/brand/`), ADR-0009.
- Auditoría de reutilización de DBeaver CE / CloudBeaver (Apache-2.0), ADR-0006.
- 10 agentes especializados en `.opencode/agents/` y espejo en `.claude/agents/`.
- Guías `AGENTS.md`, `CLAUDE.md`, plantilla de PR y `THIRD_PARTY_NOTICES.md`.

### Changed
- El mapa de inicio no dibuja relaciones; el ERD es una vista secundaria con relaciones y cardinalidades.

### Security
- Credenciales solo en el llavero; producción en solo lectura; SQL destructivo con wizard (ADR-0007).

## [0.0.0] - 2026-12-06

### Added
- Definición inicial del proyecto Arka DB.
