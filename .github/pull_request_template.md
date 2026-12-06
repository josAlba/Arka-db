# Pull Request

## Qué cambia
<!-- Resume el cambio en 2-3 frases. -->

## Spec
- [ ] Feature `F-XX.Y` en `docs/sdd/02-especificacion-funcional.md`
- [ ] Test que cita el ID (`it("F-XX.Y ...")`)
- [ ] Si hay decisión técnica: ADR en `docs/adr/`

## Tipo
- [ ] `feat` · [ ] `fix` · [ ] `refactor` · [ ] `docs` · [ ] `test` · [ ] `ci` · [ ] `perf` · [ ] `chore`

## Arquitectura (obligatorio)
- [ ] **DDD**: el dominio no hace E/S/async/Tauri/drivers/reloj/serde; invariantes en agregados/VOs.
- [ ] **CQRS**: commands mutan y devuelven `()`/id; queries no mutan; un handler por mensaje.
- [ ] **SOLID/Hexagonal**: puertos pequeños; la aplicación no importa infraestructura; adaptadores solo en el
      composition root.
- [ ] `cargo test -p arka-db-core --test architecture` en verde.
- [ ] `cargo test -p arka-db-core --test cqrs` en verde.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` y `cargo fmt --all --check` en verde.
- [ ] Cobertura dominio+aplicación ≥ 90 % (total ≥ 80 %).

## TDD
- [ ] Vi el test fallar por la razón correcta antes de implementar.
- [ ] El test pasa ahora.
- [ ] Refactoricé con los tests en verde.

## Seguridad
- [ ] Sin secretos en código, tests, fixtures, logs ni SQLite.
- [ ] Sin shell ni interpolación de strings en procesos.
- [ ] SQL parametrizado; identificadores citados por dialecto.
- [ ] `ReadOnlyPolicy` comprobada en el adaptador, no solo en la UI.
- [ ] Acción destructiva con wizard, impacto y confirmación.
- [ ] Logs/auditoría redactados.

## UI / UX (si aplica)
- [ ] Mapa de inicio **sin aristas**; columna izquierda con todos los servidores.
- [ ] ERD con columna izquierda de tablas; selección naranja intenso / relacionadas naranja suave / resto gris;
      aristas con `1:1`, `1:N`, `N:M`.
- [ ] Accesibilidad AA: foco, teclado, ARIA, `prefers-reduced-motion`.
- [ ] Capturas o vídeo del antes/después.

## Rendimiento (si aplica)
- [ ] Mapa 200 servidores/2 000 bases a 60 fps.
- [ ] ERD 2 000 tablas/10 000 aristas a 60 fps.
- [ ] Grid 1 M filas virtualizado; primeras 200 filas < 300 ms.
- [ ] Cancelación < 500 ms.

## Documentación y licencias
- [ ] README/SDD/CHANGELOG sincronizados.
- [ ] `THIRD_PARTY_NOTICES.md` actualizado si se reutilizó Apache-2.0.
- [ ] Sin marcas/logos de DBeaver/CloudBeaver.
- [ ] `cargo deny check` limpio.

## Riesgos y rollback
<!-- ¿Qué puede romper? ¿Cómo se revierte? -->

## Notas para el reviewer
<!-- Señala lo que quieres que se revise con más cuidado. -->
