---
name: Arka DB
description: "El gestor de bases de datos que se ve: cada servidor una carta celeste, cada tabla un astro."
colors:
  brand-orange: "#ff7a18"
  brand-orange-hover: "#ff9a3d"
  brand-orange-pressed: "#f25c05"
  accent-ink: "#1a0d02"
  glow-amber: "#ffb36b"
  fog: "#5a6477"
  night: "#0a1021"
  plate: "#0e1629"
  surface: "#131e35"
  surface-raised: "#1b2a47"
  elevated: "#15213a"
  indigo-rail: "#16233d"
  chart-blue: "#24374f"
  stardust: "#f2f2e9"
  text-secondary: "#bfc5d0"
  text-tertiary: "#8d97a9"
  line: "#22334d"
  line-strong: "#34496a"
  grid-dot: "#1a2640"
  ok: "#5fd3a5"
  warn: "#f2c14e"
  danger: "#ff6b5e"
  info: "#8ab8ff"
  day-accent: "#c44a00"
  day-accent-hover: "#a83f00"
  day-related: "#b07d1e"
  day-related-ink: "#85620f"
  day-rest: "#8b93a3"
  day-paper: "#f3f2ea"
  day-plate: "#fbfaf5"
  day-rail: "#e8e7dc"
  day-ink: "#0f1b33"
  day-ink-secondary: "#35425b"
  day-ink-tertiary: "#56627a"
  day-line: "#d4d5cb"
  day-hairline: "#c9ccc4"
typography:
  display:
    fontFamily: "Hanken Grotesk, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "40px"
    fontWeight: 600
    lineHeight: 1.1
  headline:
    fontFamily: "Hanken Grotesk, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "28px"
    fontWeight: 600
    lineHeight: 1.1
    letterSpacing: "0"
  title:
    fontFamily: "Hanken Grotesk, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "16px"
    fontWeight: 600
    letterSpacing: "-0.005em"
  body:
    fontFamily: "Hanken Grotesk, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.45
    fontFeature: "\"ss01\", \"cv11\""
  body-dense:
    fontFamily: "Hanken Grotesk, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "13px"
    fontWeight: 400
  label:
    fontFamily: "Hanken Grotesk, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "11px"
    fontWeight: 600
    letterSpacing: "0.14em"
  mono:
    fontFamily: "JetBrains Mono, ui-monospace, SFMono-Regular, Menlo, monospace"
    fontSize: "12px"
    fontWeight: 400
    fontFeature: "\"tnum\""
rounded:
  r8: "4px"
  r12: "6px"
  r16: "8px"
  r20: "10px"
spacing:
  space-1: "4px"
  space-2: "8px"
  space-3: "12px"
  space-4: "16px"
  space-5: "24px"
  space-6: "32px"
  space-7: "48px"
components:
  button:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.stardust}"
    typography: "{typography.body-dense}"
    rounded: "{rounded.r8}"
    padding: "6px 14px"
    height: "32px"
  button-hover:
    backgroundColor: "{colors.surface-raised}"
  button-primary:
    backgroundColor: "{colors.brand-orange}"
    textColor: "{colors.accent-ink}"
    rounded: "{rounded.r8}"
    padding: "6px 14px"
    height: "32px"
  button-primary-hover:
    backgroundColor: "{colors.brand-orange-hover}"
  button-primary-active:
    backgroundColor: "{colors.brand-orange-pressed}"
  button-ghost:
    textColor: "{colors.text-secondary}"
    rounded: "{rounded.r8}"
    padding: "6px 14px"
  button-danger:
    textColor: "{colors.danger}"
    rounded: "{rounded.r8}"
    padding: "6px 14px"
  field:
    backgroundColor: "{colors.night}"
    textColor: "{colors.stardust}"
    rounded: "{rounded.r8}"
    padding: "7px 11px"
  tree-row:
    textColor: "{colors.text-secondary}"
    typography: "{typography.body-dense}"
    rounded: "{rounded.r8}"
    height: "24px"
  tree-row-active-path:
    textColor: "{colors.stardust}"
    rounded: "{rounded.r8}"
    height: "24px"
  tree-row-server:
    textColor: "{colors.stardust}"
    typography: "{typography.title}"
    height: "28px"
  dialog:
    backgroundColor: "{colors.plate}"
    textColor: "{colors.stardust}"
    rounded: "{rounded.r16}"
    padding: "24px"
    width: "620px"
  button-primary-topbar:
    backgroundColor: "{colors.brand-orange}"
    textColor: "{colors.accent-ink}"
    rounded: "{rounded.r8}"
    padding: "6px 14px 6px 10px"
    height: "34px"
  health-row:
    textColor: "{colors.stardust}"
    typography: "{typography.title}"
    padding: "12px 0"
  server-column:
    backgroundColor: "{colors.indigo-rail}"
    width: "320px"
---

# Design System: Arka DB

## Overview

**Creative North Star: "El atlas estelar"**

Arka DB es un atlas. Cada servidor es una carta celeste impresa sobre noche azul; cada base y cada tabla, un astro cuya
magnitud (su diámetro) dice su volumen de datos. La interfaz no es un gestor gris de árbol + pestañas ni un dashboard
neón: es una carta de navegación densa, legible en sesiones largas con luz baja, donde la jerarquía se lee por escala y
el color se reserva para decir qué está en foco. El tema claro es la misma carta de día: papel tiza, tinta índigo y el
mismo naranja de marca, oscurecido para contraste.

La densidad es alta y de teclado: filas de 24 px en el árbol, controles de 32 px, tipografía de trabajo a 13–14 px. La
profundidad viene de hairlines de carta y de una retícula de coordenadas tenue, no de tarjetas flotantes. Lo único que
brilla es lo que el usuario ha elegido (naranja) y su vecindario (ámbar); todo lo demás se imprime en niebla, y lo caído
también, pero nunca desaparece.

El movimiento es de salida exponencial y sin rebote. La animación firma es el «amanecer»: al abrir la app (o una base)
los astros aparecen por magnitud, brillantes primero, una sola vez. Con movimiento reducido toda duración colapsa a
120 ms.

**Key Characteristics:**
- Fondo noche con retícula de coordenadas de 96 px; placas con hairline de 1 px en lugar de sombras.
- Naranja de marca solo para acción, selección y foco; ámbar para lo relacionado; niebla para el resto.
- Magnitud = volumen: seis diámetros de astro escalados con el zoom; rampa contrastada en el cielo de inicio
  (30 → 3 px, con halo en los mayores) y rampa contenida en el ERD (14 → 3 px).
- Una sola familia sans (Hanken Grotesk) para UI y nombres; JetBrains Mono tabular para datos, cifras, códigos y SQL.
- Etiquetas de carta en versalitas espaciadas (11 px, 0.14em).
- Tema claro «carta diurna» y oscuro «carta nocturna» con los mismos roles; los lienzos canvas leen los tokens en vivo.

## Colors

Noche azul profunda con tiza cálida encima y un único acento naranja; el color es semántica de foco, no decoración.

### Primary
- **Naranja Arka** (`brand-orange`): el color del logo. Acción primaria («Nueva conexión», ejecutar, guardar), fila
  seleccionada (tinte `--selection` al 28 % más borde interior de 1 px), astro seleccionado en el ERD y caret. Hover
  sube a **Naranja Brasa Clara** (`brand-orange-hover`), pulsado baja a **Naranja Forja** (`brand-orange-pressed`). El
  texto sobre naranja es **Tinta Ascua** (`accent-ink`), casi negra. En la carta diurna el acento es **Naranja
  Tostado** (`day-accent`) con texto blanco.
- La rampa completa `--brand-50…900` existe en `tokens.css`; en producto se usan 300 (estrella de favorito), 400, 500
  y 600.

### Secondary
- **Ámbar Resplandor** (`glow-amber`): lo relacionado. Vecinos de la tabla elegida en el ERD, sus aristas y las
  insignias de cardinalidad; también el estado «en ejecución» (`--running`, con un halo de 1 px). En claro, **Ámbar
  Dorado** (`day-related`), más claro y menos saturado que el naranja tostado de la selección (3,2:1 sobre el papel)
  para astros, líneas y chips; el texto relacionado usa **Ámbar Tinta** (`day-related-ink`, 5:1). En oscuro
  `--related-ink` es el mismo ámbar. Tinte suave: `--related-soft` (ámbar al 16 % en oscuro, 18 % en claro).

### Tertiary
- **Colores de motor** (`--engine-postgres`, `mysql`, `mariadb`, `sqlite`, `redis`, `sqlserver`, `mongodb`): identidad
  del motor en el mapa y la columna, nunca estado. Doce tonos `--graph-1…12` para identidad de grupos y resaltado SQL.
- **Estados** (`ok`, `warn`, `danger`, `info`, cada uno con su variante `-soft` al ~13 %): siempre acompañados de
  icono o texto, nunca solo color.

### Neutral
- **Noche** (`night`): fondo de lienzo y de campos de texto.
- **Placa** (`plate`), **Superficie** (`surface`), **Superficie Alzada** (`surface-raised`), **Elevada**
  (`elevated`): capas tonales de paneles, hover y menús.
- **Índigo Carril** (`indigo-rail`): la columna izquierda de servidores y el pie.
- **Azul Carta** (`chart-blue`): base de la hairline (`--hairline` = azul carta 80 % + tiza 8 %).
- **Tiza Estelar** (`stardust`): texto principal y astros neutros. **Gris Plata** (`text-secondary`) y **Gris Polvo**
  (`text-tertiary`) para texto secundario, etiquetas y cifras.
- **Niebla** (`fog`): `--rest` y `--muted`; tablas no relacionadas, servidores caídos, regiones del mapa. En claro,
  **Niebla de Día** (`day-rest`).
- **Línea** (`line`), **Línea Fuerte** (`line-strong`), **Punto de Retícula** (`grid-dot`): bordes, separadores y la
  retícula de coordenadas.
- Carta diurna: **Papel Tiza** (`day-paper`), **Placa de Día** (`day-plate`), **Carril de Día** (`day-rail`), **Tinta
  Índigo** (`day-ink`, `day-ink-secondary`, `day-ink-tertiary`), `day-line`, `day-hairline`.

### Named Rules
**The Tres Luces Rule.** Hay exactamente tres niveles de foco: naranja intenso para lo seleccionado/accionable, ámbar
para lo relacionado y niebla para el resto. El naranja nunca indica «relacionado» ni decora; el ámbar nunca es botón.

**The Niebla No Oculta Rule.** Lo no relacionado y lo caído se pintan en niebla (alfa 0.35 en el ERD; `grayscale(1)` y
opacidad 0.62 en placas offline), pero siguen visibles, legibles y seleccionables.

**The Tokens Únicos Rule.** Ningún hex fuera de `docs/brand/tokens.css`; los renderers canvas leen las custom
properties del tema activo (`starmap::palette::Palette::read`) y no escriben colores en Rust.

## Typography

**Display Font:** Hanken Grotesk (con system-ui, -apple-system, Segoe UI, sans-serif)
**Body Font:** Hanken Grotesk (misma familia; `--font-display` es alias de `--font-ui`)
**Label/Mono Font:** JetBrains Mono (con ui-monospace, SFMono-Regular, Menlo, monospace), siempre con `tabular-nums`

**Character:** una grotesca de trabajo, recta y semibold para los nombres, que no compite con los datos; y una mono
tabular para todo lo que se compara en columna (cifras, coordenadas, códigos S-04·2, SQL). Fuentes servidas en local
(woff2 latin + latin-ext, eje de peso variable).

### Hierarchy
- **Display** (600, 40 px, 1.1): cifras protagonistas en salud y onboarding; escaso.
- **Headline** (600, 28 px, 1.1, `text-wrap: balance`): título de cada diálogo/wizard.
- **Title** (600, 16 px, −0.005em): nombre de objeto (servidor en la columna, cabeceras de placa); clase `.arka-name`.
  Escalones intermedios de 20 px para encabezados de sección.
- **Body** (400, 14 px, 1.45, `ss01` + `cv11`): texto base de la app. **Body denso** (13 px): botones, filas de árbol,
  opciones. 12 px para ayudas y subtítulos de diálogo.
- **Label** (600, 11 px, 0.14em, MAYÚSCULAS, `fg-3`): etiquetas de carta: grupos del árbol, rótulos de fila de
  salud, pills de motor, leyendas.
- **Mono** (JetBrains Mono, 11–13 px, tabular): volúmenes, tipos de columna, celdas de resultados, editor SQL,
  versión en el pie.

### Named Rules
**The Sin Serif Ni Itálica Rule.** Decisión del usuario (2026-12-10): ninguna serif ni itálica en la interfaz. Los
nombres de servidores, bases y tablas van en Hanken Grotesk semibold, estilo normal. El énfasis se hace con peso, color
o mono, nunca con cursiva. Los vacíos se dicen igual: NULL y el nil de Redis van en niebla (`--rest`), peso 500,
tracking 0.06em (NULL a 0.92em); los comentarios SQL, en `fg-3` a peso 400.

**The Cifra en Columna Rule.** Toda cifra, código o dato que se compare verticalmente va en JetBrains Mono con
`tabular-nums`; las tablas HTML heredan `tabular-nums` globalmente.

## Layout

Escritorio primero, mínimo 600 px de alto. La app es una rejilla de dos filas (contenido + pie de 26 px) y dos columnas:
la **columna izquierda** índigo (`--sidebar-width`, 320 px por defecto, redimensionable con asa y recordada; nunca más
de media ventana) y el **lienzo** a la derecha. La columna se oculta sin desmontarse (conserva scroll, expansión y
selección) y bajo 900 px pasa a superponerse con backdrop.

El lienzo es una carta de verdad: fondo `night` con retícula de 1 px cada 96 px (en canvas el paso se adapta para quedar
entre 80 y 160 px en pantalla), cifras de coordenada en los bordes, ticks en las reglas superior e izquierda, una
escuadra en la esquina y una cruz diminuta (brazo de 2,5 px) en cada intersección. En el **inicio**, la carta empieza
bajo la regla, con un campo estelar de fondo determinista (como mucho un punto tenue por celda de 56–112 px, sin
animación, apartado de los cúmulos), cada servidor es una placa con hairline y coordenadas, los mayores en la primera
fila; sus bases son astros escalados por magnitud, y entre placas no hay aristas: la pertenencia se expresa por
contención. La barra de herramientas del cielo va abajo a la derecha. En el
**esquema**, la columna izquierda lista todas las tablas y el ERD es una placa estelar.

El **panel SQL** tiene tres ubicaciones: acoplado a la derecha (por defecto), arriba como franja horizontal, o
maximizado en el centro (stage completo con la columna visible); además puede abrirse en una ventana independiente. El
panel no se remonta al moverse.

**Todo separador es redimensionable**: columna izquierda, paneles (asas de 8 px, horizontal y vertical) y columnas de la
rejilla de resultados (asa de 7 px en el borde de la cabecera). Mientras se arrastra se desactivan transiciones y
selección de texto.

Ritmo de espaciado en múltiplos de 4: 4 / 8 / 12 / 16 / 24 / 32 / 48 px. Puntos de corte observados: 640, 720, 760,
900, 960, 1100, 1280, 1400 px y `max-height: 700px`.

## Elevation & Depth

Híbrido sobrio: la profundidad en reposo es tonal (capas `night` → `plate` → `surface` → `surface-raised`) y por
hairlines de 1 px; la sombra se reserva para lo que de verdad flota sobre la carta (menús, popovers, diálogos). Las
sombras son azul noche, con desplazamiento vertical y desenfoque amplio; en claro, tinta índigo a baja opacidad.

### Shadow Vocabulary
- **Apoyo** (`--shadow-1`: `0 1px 2px #02050d66`): separación mínima de controles sobre la placa.
- **Flotante** (`--shadow-2`: `0 10px 28px #02050d80, 0 2px 6px #02050d59`): menús, popovers, tarjetas del ERD.
- **Diálogo** (`--shadow-3`: `0 28px 72px #02050d99, 0 8px 20px #02050d66`): todos los modales y la paleta de comandos.
- **Halo de ejecución** (`--glow-running`: anillo de 1 px ámbar al 45 %): placa o nodo en ejecución.
- **Halo primario** (hover del botón primario: `0 6px 18px` naranja al 28 %).

### Named Rules
**The Hairline Antes Que Sombra Rule.** Placas, columnas, filas de salud y cabeceras se separan con hairline de 1 px
y cambio tonal; una placa de carta nunca es una tarjeta flotante con sombra.

## Shapes

Cartas nítidas: radios cortos y discretos. 4 px (`r8`) para botones, campos, filas y chips; 6 px (`r12`) para placas y
tarjetas; 8 px (`r16`) para diálogos; 10 px (`r20`) como máximo. Bordes siempre de 1 px. Las formas propias del mundo
son circulares: astros (ERD `--mag-0…5` = 14/11/9/7/5/3 px; cielo de inicio `--sky-mag-0…5` = 30/21/14/9/5,5/3 px,
con resplandor de tiza al triple de radio en las magnitudes 0–2; ambos crecen con √zoom entre ×0.75 y ×2.4), puntos de
estado de 6 px y la retícula de selección. Los iconos son de trazo: SVG 24 × 24, `currentColor`, trazo 1.75 con
extremos y uniones redondeados (2 en el botón primario de la barra superior), alineados a −0.15em; nunca emoji ni
glifos Unicode haciendo de icono. Las aristas del ERD usan trazo discontinuo según cardinalidad: `6 4` para
`1:1`/`1:N`, punteado `1.5 5` para `N:M`. Las selecciones de fila se marcan con borde interior completo, nunca con
barra lateral.

## Components

### Buttons
Compactos y firmes; el naranja solo en el primario.
- **Shape:** esquinas suaves (4 px), alto mínimo 32 px, padding 6 × 14 px, 13 px semibold, `letter-spacing: 0.01em`.
- **Default:** fondo `surface` al 70 %, borde `line-strong`, texto tiza. Hover: `surface-raised` con el borde virando
  a naranja (70 %).
- **Primary:** fondo y borde naranja, texto `accent-ink`, peso 700. Hover: naranja claro + halo primario. Activo:
  naranja forja. La instancia canónica es «Nueva conexión» en la barra superior, a la derecha: icono + de trazo a
  16 px, alto 34 px, padding 6 × 14 × 6 × 10 px. La acción equivalente de la columna queda secundaria.
- **Ghost:** sin fondo ni borde, texto `text-secondary`; hover muestra borde `line`.
- **Danger:** borde peligro al 60 % y texto peligro; hover con `danger-soft`.
- **Disabled:** transparente, borde `line`, texto `fg-3`, sin sombra.
- **Focus:** contorno global de 2 px `--focus-ring` (naranja 400 al 80 %) con offset 2 px.
- Transiciones de 160 ms con `--ease-out`.

### Chips / Segmented choice
- **Style:** grupo con borde `line`, fondo `night`, radio 4 px, padding interior 2 px; opciones de 13 px en `fg-2`.
- **State:** la opción activa toma `--selection` con borde naranja al 60 % y texto tiza.
- **Pill de motor:** etiqueta de carta (11 px versalitas) con punto de 6 px; listo = `ok` con halo, comprobando =
  `warn` pulsando, error = `danger`.

### Cards / Containers
- **Placa de carta (`.arka-node`):** fondo `plate` al 88 %, hairline 1 px, radio 6 px. Estados: en ejecución (borde
  ámbar + halo), error (borde peligro), offline (escala de grises, opacidad 0.62).
- **Salud como lectura operativa:** no hay tarjetas. Panel acoplado abajo (redimensionable, `plate`, hairline
  superior, `--shadow-2`, cuerpo con scroll interno y sombras de desplazamiento). Una fila por fuente separada por
  reglas finas de hairline (padding 12 px vertical) en una rejilla de tres columnas con subgrid: rótulo como etiqueta
  de carta, cifra clave en 16 px semibold y pares etiqueta/cifra secundarios (12 px `fg-3` / 13 px `fg-1`). Cifras en
  mono tabular peso 500. Estado con icono + texto + color.

### Inputs / Fields
- **Style:** borde `line` de 1 px, fondo `night` al 55 %, radio 4 px, padding 7 × 11 px, caret naranja; placeholder en
  `fg-3`. Rótulo encima en 12 px semibold `fg-2`.
- **Hover:** borde `line-strong`.
- **Focus:** borde naranja con anillo de 3 px naranja al 22 % (sin outline).
- **Checkbox/toggle y radio:** dibujados a mano con los mismos tokens; marcado en naranja.

### Navigation
- **Columna izquierda:** fondo `indigo-rail`, hairline derecha. Árbol ARIA con roving tabindex: filas de 24 px (28 px
  para servidores), sangría de 12 px por nivel, chevron que rota 90°. Servidores en 16 px semibold tiza; grupos como
  etiqueta de carta; carpetas en 12 px `fg-3`; detalles (volumen, tipo) en mono 11 px. Hover con `surface-raised` al
  70 %. Un solo lenguaje de selección: el **camino activo** (servidor y base que contienen la selección o el foco del
  mapa) lleva un tinte naranja suave al 9 % sin borde (14 % en hover); la **hoja seleccionada**, tinte `--selection`
  + borde interior naranja completo de 1 px. Nunca barra lateral ni contorno discontinuo. El tamaño relativo de una
  tabla frente a la mayor de su carpeta se dice con la intensidad de un tinte ámbar detrás de la cifra (hasta 32 %),
  sin barras sueltas. Hosts largos terminan en «…». Acciones de fila superpuestas, visibles en hover,
  foco o selección (siempre visibles en táctil).
- **Barra superior:** breadcrumb y paleta de comandos; botón primario «Nueva conexión» (icono +) a la derecha.
- **Pie:** 26 px, `indigo-rail`, hairline superior, 11 px; build y motor en mono tabular.

### Diálogos y wizard
Una sola gramática para todos los modales. Backdrop noche al 62 % (en claro, tinta al 28 %); panel `plate` con
hairline, radio 8 px, `--shadow-3`, ancho máx. 620 px y alto máx. 880 px. Cabecera con título de 28 px semibold y
subtítulo de 12 px `fg-3`; cuerpo con scroll interno y padding de 24 px; pie con la acción primaria a la derecha.
Entrada con fundido y `translateY(6px) scale(0.985)` en 320 ms; con movimiento reducido, solo fundido. Las acciones
destructivas siempre pasan por el wizard con confirmación.

### Mapa de inicio (firma, canvas)
Carta celeste en canvas: placas de servidor con hairline y coordenadas, cabecera con logo del motor (color de
identidad), nombre en la sans a 14 px y código mono `S-xx` siempre presente (el estado aguanta más que el entorno al
estrecharse). Bases como astros por la rampa `--sky-mag` en tiza, con resplandor en los mayores; servidores caídos y sus
astros en niebla. Fondo con campo estelar determinista y marcas de retícula (cruces, ticks, escuadra). **Sin aristas entre placas.** Amanecer de 1100 ms: la magnitud 0 aparece primero, la 5 a mitad.

### ERD · placa estelar (firma, canvas)
Cada tabla es un astro de magnitud = filas. La seleccionada en naranja de marca con retícula; las relacionadas en ámbar
con su constelación de aristas y la cardinalidad (`1:1`, `1:N`, `N:M`) rotulada sobre cada línea; el resto en niebla
al 35 %. Las aristas del vecindario son obstáculos para chips y nombres (se deslizan a lo largo, se desplazan en
perpendicular o en diagonal). El cambio de foco se funde entre estados; los rótulos comparten una rejilla anticolisión (primero el foco,
luego el resto). La lista de tablas de la columna repite los tres estados: fila seleccionada con tinte naranja y astro
naranja, relacionada con astro en `--related-ink` e insignia de cardinalidad con borde ámbar, resto en `fg-3` con astro niebla.

### Rejilla de resultados y editor SQL
Celdas en JetBrains Mono tabular; números alineados a la derecha. Cabeceras con orden y asa de ancho: hairline de 1 px
que se vuelve naranja en hover/arrastre. Celda activa con `--selection` y borde interior naranja; celdas modificadas
con `--selection`. NULL en niebla, peso 500 y tracking (sin itálica). Resaltado SQL con los tonos `--graph-*` y
comentarios en `fg-3` a peso 400.

## Do's and Don'ts

### Do:
- **Do** usar el naranja de marca solo para acción primaria, selección y foco; un único botón primario por vista.
- **Do** pintar lo relacionado en ámbar (`--related`) y todo lo demás en niebla (`--rest`), manteniéndolo visible.
- **Do** mostrar en el inicio todos los servidores en la columna izquierda y en el mapa, sin aristas entre placas.
- **Do** rotular cada arista del vecindario en el ERD con `1:1`, `1:N` o `N:M`.
- **Do** escribir nombres de objetos en Hanken Grotesk semibold y datos, cifras, códigos y SQL en JetBrains Mono tabular.
- **Do** separar superficies con hairline de 1 px y cambio tonal; reservar `--shadow-2/3` para lo que flota.
- **Do** hacer redimensionables la columna izquierda, los paneles y las columnas de la rejilla, y recordar el tamaño.
- **Do** ofrecer el panel SQL a la derecha, arriba, en el centro o en ventana propia sin perder su estado.
- **Do** leer los colores del canvas desde las custom properties del tema activo y respetar `prefers-reduced-motion` y
  `data-motion="reduced"`.
- **Do** acompañar cada color de estado con icono o texto.
- **Do** dibujar iconos como SVG de trazo (1.75, `currentColor`, extremos redondeados).
- **Do** usar `--related-ink` para texto relacionado y `--related` para astros, líneas y chips.

### Don't:
- **Don't** usar serif ni itálica en ningún texto de la interfaz (decisión del usuario).
- **Don't** usar el naranja para «relacionado», para decorar ni para estados de error.
- **Don't** ocultar servidores caídos ni tablas no relacionadas: van en niebla.
- **Don't** dibujar líneas entre servidores o bases en el mapa de inicio.
- **Don't** marcar la selección con barra lateral de color; usa tinte más borde interior completo.
- **Don't** introducir hex fuera de `docs/brand/tokens.css` ni colores escritos en Rust.
- **Don't** usar animaciones con rebote; solo `--ease-out` (cubic-bezier(0.16, 1, 0.3, 1)).
- **Don't** usar colores de motor para expresar estado.
- **Don't** usar emoji ni glifos Unicode (✓, ✕, ✦, →, +…) como iconos.
- **Don't** usar la rampa `--sky-mag` en el ERD ni `--mag` en el cielo de inicio.
