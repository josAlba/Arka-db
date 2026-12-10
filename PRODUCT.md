# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

(Aplicación de escritorio Tauri 2 con UI Leptos/WASM servida en WebKitGTK/WebView2/WKWebView. El lenguaje de diseño es
web y propio; no adapta el diseño nativo de cada SO.)

## Users

Desarrolladores y DBAs que trabajan en escritorio a diario y de forma intensiva: gestionan muchas conexiones (de unas
pocas a cientos), entran en una base para explorar su esquema, escriben y ejecutan SQL, editan datos y hacen operaciones
de mantenimiento (migraciones, salud, backups). Usuarios de teclado frecuentes; algunos con lector de pantalla.

## Product Purpose

Arka DB es un gestor de bases de datos local, escrito en Rust, que hace visible la infraestructura de datos: los
servidores como un mapa y las tablas como un grafo. Existe para que entender, consultar y operar bases de datos sea
rápido y seguro sin perder el contexto. Éxito: llegar de «qué tengo» a «qué hay dentro» y «qué devuelve» en segundos,
sin errores destructivos.

## Positioning

«El gestor de bases de datos que se ve.» Inicio como mapa de servidores y bases sin aristas (contención, no líneas) y
esquema como grafo ER con foco por vecindario. Ningún gestor genérico de árbol + pestañas ofrece esa lectura espacial.

## Operating Context

- Desktop Windows, macOS y Linux. Sesiones largas, a menudo con varias bases abiertas y producción incluida.
- Motores: PostgreSQL, MySQL/MariaDB, SQLite, Redis, SQL Server, MongoDB (y catálogo Beta sin consultas, p. ej.
  InfluxDB).
- Flujos: conectar (wizard, SSH/TLS) → mapa → base → ERD/árbol → consulta con streaming → datos/edición → DDL, diff y
  migraciones → salud/optimizador → backups → historial y auditoría. Asistente IA opcional.

## Capabilities and Constraints

- Arquitectura obligatoria DDD + CQRS + SOLID + Hexagonal (ADR-0003) y TDD; la SDD en `docs/sdd/` es la fuente de
  verdad funcional.
- Inicio: mapa de servidores/bases **sin aristas** + columna izquierda con todos los servidores.
- Esquema: columna izquierda con todas las tablas; tabla seleccionada naranja intenso, relacionadas naranja suave,
  resto gris; aristas con cardinalidad `1:1`, `1:N`, `N:M`.
- Seguridad: credenciales en el llavero del SO; producción en solo lectura; acciones destructivas con wizard y
  confirmación; SQL parametrizado.
- Escala: el mapa y el ERD deben funcionar con cientos de servidores y miles de tablas (2k/10k).
- i18n español/inglés; tema claro y oscuro; movimiento reducido respetado.

## Brand Commitments

- Nombre «Arka DB» y logo actual (`docs/brand/logo.png`).
- El naranja es el color de marca, de acción y de foco.
- Tipografía de texto «normal»: una sans de UI legible para todo, nombres incluidos. Nada de serif ni itálica
  decorativa (decisión del usuario, 2026-12-10).
- Licencia GPL-3.0; nada de DBeaver PRO ni marcas de terceros salvo logos oficiales de motores con atribución.
- Todo lo demás del aspecto visual es libre: el rediseño de diciembre de 2026 reemplaza el mundo visual anterior.

## Evidence on Hand

- Capturas reales con datos de ejemplo en `docs/screenshots/`.
- Logos oficiales de motores en la UI (`ui/assets`).
- Crítica de diseño previa: `.impeccable/critique/2026-12-09T15-41-07Z__ui-src.md` (17/40).
- No hay testimonios, clientes ni benchmarks publicados: no inventarlos.

## Product Principles

1. Ver antes que leer: la estructura de los datos se entiende de un vistazo.
2. Nunca perder el contexto: consultas, resultados y selección sobreviven a la navegación.
3. Seguro por defecto: producción en solo lectura, lo destructivo siempre explícito.
4. Rápido a escala: cientos de servidores y miles de tablas sin degradarse.
5. Teclado primero, accesible siempre.

## Accessibility & Inclusion

WCAG 2.2 AA: navegación completa por teclado (árbol, ERD, grid, modales con focus trap), estados no solo por color
(producción), contraste AA en ambos temas y `prefers-reduced-motion` respetado.
