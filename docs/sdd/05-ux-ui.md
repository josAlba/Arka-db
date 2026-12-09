# 05 · UX / UI y grafo

## Principios
1. **El mapa es la app.** Al abrir, ves todos tus servidores y bases en un lienzo central, sin aristas, con la
   columna izquierda siempre presente. El estado se lee de un vistazo.
2. **Calma por defecto.** Con todo en orden, la pantalla es cálida y casi monocroma; el naranja vivo y el movimiento
   rápido se reservan para lo que está pasando ahora o necesita atención.
3. **Color con significado.** El color de identidad dice *quién* es el servidor (motor/grupo); el estado se expresa
   con insignia, texto, patrón, grosor y movimiento. El rojo/ámbar de estado solo aparece en insignias.
4. **Ver antes de hacer.** Toda acción destructiva muestra su efecto, el SQL exacto y un resumen; las acciones
   irreversibles piden confirmación tipada.
5. **Un paso, una decisión.** Los wizards tienen 2–5 pasos, barra de progreso, «Atrás» siempre y resumen final.
6. **Errores que enseñan.** Cada error dice qué pasó, por qué y cómo arreglarlo, con una acción si es posible.
7. **Teclado primero.** Paleta `Ctrl/Cmd+K`, atajos centralizados y navegación completa sin ratón.

## Estructura de la ventana

```
╭──────────────────────────────────────────────────────────────────────────────────────────────╮
│  ◈ Arka DB    Inicio   Esquema   Consultas   Datos   Historial        ⌘K   ⚙   — □ ✕        │
├───────────────┬───────────────────────────────────────────────────────────────┬──────────────┤
│  SERVIDORES   │                     MAPA DE INICIO                            │  INSPECTOR   │
│  [Buscar…]    │                                                               │  shop        │
│  ▾ Producción │   ╭──────────────╮   ╭──────────────╮   ╭──────────────╮       │  PostgreSQL  │
│   ● shop      │   │ ● shop       │   │ ● crm        │   │ ○ legacy     │       │  ● En línea  │
│   ● crm       │   │ PostgreSQL   │   │ MySQL        │       │ SQLite       │       │  12 ms       │
│  ▾ Local      │   │ ▣ 4 bases    │   │ ▣ 2 bases    │       │ ▣ 1 base     │       │  3 consultas │
│   ○ dev       │   │ 3 consultas  │       │ 0 consultas  │       │ sin conexión │       │  4 bases     │
│   ○ lab       │   ╰──────────────╯   ╰──────────────╯   ╰──────────────╯       │  [Abrir]     │
│  + Añadir     │                                                               │              │
│               │   (sin líneas entre nodos: la pertenencia va dentro)          │              │
├───────────────┴───────────────────────────────────────────────────────────────┴──────────────┤
│  ⟳ shop · consulta en curso  ▓▓▓▓▓▓░░░░ 42 %  ·  filas 12 400 · 0:03   │  ⌘K  ·  sin telemetría │
╰──────────────────────────────────────────────────────────────────────────────────────────────╯
```

- **Barra superior**: marca, navegación (Inicio, Esquema, Consultas, Datos, Historial), paleta, ajustes.
- **Columna izquierda**: todos los servidores, agrupados, con búsqueda, filtros y `+ Añadir`. Se puede **ocultar/mostrar**
  con un botón en la barra superior y `Ctrl/Cmd+B`; al ocultarla, el centro ocupa todo el ancho y conserva selección,
  scroll y estado. En móvil/estrecho se abre como panel superpuesto.
- **Centro**: el mapa (sin aristas) o, al entrar en un esquema, el grafo ER (con aristas).
- **Inspector derecho**: detalle del servidor/base/objeto seleccionado; se pliega en anchos pequeños.
- **Dock inferior**: ejecuciones activas, progreso, cancelar; solo aparece si hay algo en curso o si se abre.
- Tamaño mínimo: 1100×720. En < 900 px, el inspector pasa a panel superpuesto y la columna izquierda se colapsa.

## Pantalla de inicio: el mapa

### Lienzo central (sin aristas)
- Nodos de **servidor** (tarjeta grande) y de **base** (chip/tarjeta dentro del servidor o satélite).
- **Nunca se dibujan líneas, cables ni aristas** entre servidores, bases o grupos. La relación se expresa por
  contención (la base vive dentro de la tarjeta) o por agrupación visual (contenedor con etiqueta).
- Fondo `--bg-0` con rejilla de puntos `--grid-dot`; pan, zoom, minimapa y «ajustar».
- Cada tarjeta de servidor muestra:
  - Punto de salud + nombre + host.
  - Icono del motor + versión.
  - Insignia de entorno (`DEV` verde, `STAGE` ámbar, `PROD` rojo) y candado si es solo lectura.
  - Latencia, consultas activas, bases, consultas lentas, último error.
  - Anillo/barra de pool de conexiones.
- Cada base muestra: nombre, tamaño, tablas, consultas activas, bloqueos y estado.
- El nodo seleccionado se eleva (`translateY(-2px)` + sombra); el resto se atenúa al 70 %. No se mueve nada más.

### Estados y animación
| Estado | Tarjeta | Animación / insignia |
|---|---|---|
| **En línea** | Borde de identidad, punto verde | Latido lento cada 6 s en el punto; sin movimiento si todo está en calma |
| **Conectando** | Borde punteado | Puntos que recorren el borde de la tarjeta |
| **Consultando** | Borde acento vivo, halo | Flujo de partículas **dentro** de la tarjeta; barra de progreso si hay % |
| **Lenta** | Borde ámbar tenue | Insignia ⚠ ámbar que late cada 2 s |
| **Solo lectura** | Candado ámbar | Sin animación; texto «Solo lectura» |
| **Error** | Borde rojo, tarjeta atenuada | Insignia ✕ roja; una sacudida única al entrar |
| **Sin conexión** | `saturate(.35)` + opacidad .72 | Insignia ⦸ + «sin conexión desde 10:42» |
| **Desactivada** | Gris punteado | Sin animación; opacidad 50 % |

- El estado **nunca** cambia el color de identidad. Un PostgreSQL caído sigue siendo azul; la ✕ roja lo explica.
- Con movimiento reducido no hay partículas ni latidos; el estado sigue con icono, texto y patrón.

### Transición al grafo
- Cada base es un orbe animado dentro del contenedor de su servidor. **No hay nodo central** ni aristas.
- Al pulsar una base, el mapa hace zoom hacia ese punto y aparece su grafo de tablas; «← Mapa» o `Esc` invierten
  el zoom. Con movimiento reducido solo hay fundido.

### Columna izquierda
- Es un **árbol**: entorno → conexión (`host:puerto`) → Bases de datos → base → Tablas/Vistas (con tamaño) →
  columnas. Las conexiones de producción se tiñen de rojo.
- Seleccionar una tabla en el grafo la selecciona y la expande en el árbol, y viceversa.
- **Siempre visible**; se colapsa a iconos con un botón o `Ctrl/Cmd+B`.
- Secciones por grupo (favoritos primero, luego grupos, luego «Sin grupo»).
- Cada fila: punto de estado, icono del motor, nombre, host, entorno, latencia y acciones rápidas (conectar,
  consultar, refrescar). El servidor seleccionado se resalta con el acento.
- Búsqueda instantánea por nombre/host/motor; filtros por entorno, estado, grupo y favoritos.
- `+ Añadir servidor` siempre al final; abre el wizard F-01.1.
- Seleccionar una fila enfoca el nodo en el mapa; seleccionar un nodo enfoca la fila. Nunca se desincronizan.

### Disposición
- Modos: **Rejilla** (por defecto), **Constelación** (fuerza sin aristas), **Radial** (grupos en anillos),
  **Columnas** (por entorno/grupo).
- Agrupación visual por grupo/entorno/motor: contenedores redondeados con etiqueta; **sin líneas**.
- Arrastrar nodos; la posición se guarda por usuario y modo. «Restablecer» con `spring.soft` y «Deshacer» 10 s.
- Los nodos nuevos se colocan en el primer hueco razonable y no desordenan lo guardado.

### Zoom semántico
- **Lejos** (< 0,42): nombre, punto de estado y motor.
- **Medio**: host, latencia, bases y contadores.
- **Cerca**: métricas, últimas consultas y acciones.
- El detalle aparece al acercarse; no se recorta texto de forma abrupta (crossfade).

### Salud en el inspector

```
┌ Salud · shop ─────────────────────────────────────────────┐
│ ● En línea · 12 ms · PostgreSQL 16.3 · uptime 4d 12h      │
│                                                           │
│ Conexiones   18 / 100   ▓▓▓░░░░░░░   activas 4 · idle 14  │
│ Consultas    3 activas · 2 lentas · 1 bloqueo             │
│ Tamaño       2,4 GB     tablas 36 · índices 84            │
│ Cache hit    98,7 %     commits 1,2 M · rollbacks 3       │
│                                                           │
│ Latencia (5 min)   ▁▂▂▃▂▁▂▃▄▃▂▁▂▃▂                        │
│ Conexiones (5 min) ▃▄▄▅▅▄▃▄▅▅▄▄▅▅▄                        │
│                                                           │
│ Tablas más grandes: orders 1,1 GB · events 640 MB · …     │
│ Bloqueos: pid 8421 espera a pid 8310 (orders, RowExclusive)│
│ [Refrescar] [Ver sesiones] [Cancelar sesión…]             │
└───────────────────────────────────────────────────────────┘
```

- Tarjetas compactas con valor, umbral y tendencia; el color solo refuerza la insignia y el texto.
- `↑/↓` recorre métricas; `Enter` abre el detalle; las acciones destructivas piden confirmación.
- Si una métrica no está disponible, se muestra `—` con el motivo en un tooltip, no un cero engañoso.
- El inspector se actualiza en segundo plano sin bloquear; durante el refresco conserva el último valor y lo marca
  como «actualizando».

### Consultas del motor

```
┌ Consultas · shop ─────────────────────────────────────────────────────────────┐
│ [Recientes] [Más lentas] [Más frecuentes] [Más filas]     Ventana: 1 h ▾      │
│ ┌───────────────────────────────────────────────────────────────────────────┐ │
│ │ SQL (redactado)                    Llam.  Medio  Máx.   Filas  Última      │ │
│ │ SELECT … FROM orders WHERE …        128   240ms  1,2s   12k    hace 2 min  │ │
│ │ UPDATE customers SET … WHERE id=$1   42    80ms  300ms  42     hace 5 min  │ │
│ └───────────────────────────────────────────────────────────────────────────┘ │
│ [Abrir en el editor] [Copiar] [Ver plan]                         [Refrescar] │
└───────────────────────────────────────────────────────────────────────────────┘
```

- Pestañas por criterio; filtros por usuario, base, tipo y texto; la tabla se ordena localmente si el motor no lo hace.
- El SQL va redactado y truncado; el detalle abre el texto completo redactado y el plan si existe.
- «Abrir en el editor» solo rellena el editor; nunca ejecuta.
- Si la fuente no está disponible, una franja explica el motivo y cómo habilitarla; no se muestra una tabla vacía
  como si no hubiera consultas.
- En SQLite se muestra el historial local con una nota de que no hay estadísticas del servidor.

### Accesibilidad del mapa
- La columna izquierda es una lista (`role="listbox"`) con `aria-activedescendant`; `↑/↓` recorren servidores.
- El mapa expone una lista accesible equivalente con nombre, motor, entorno y estado.
- `←/→` navegan entre servidores en el mapa; `Enter` abre el inspector; `Ctrl/Cmd+Enter` abre el espacio de trabajo.
- Cada nodo tiene `aria-label` completo; el estado siempre tiene texto, no solo color.

## Vista Esquema: el grafo ER (con aristas)

> Es una vista **secundaria**. Se abre al entrar en una base de datos o esquema, o desde el inspector.
> Aquí sí hay líneas: son las relaciones entre tablas. El mapa de inicio nunca las tiene.

```
╭────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ← shop / public    [Jerárquico ▾]  [Filtros]  [Aislar]  [Ajustar]  [Exportar ▾]               │
├────────────────┬───────────────────────────────────────────────────────────────────────────────┤
│ TABLAS (12)    │                                                                               │
│ [Buscar…]      │    customers              orders               order_items                    │
│                │   ╭──────────────╮      ╭──────────────╮      ╭──────────────╮               │
│ ▸ customers    │   │ customers    │─1:N─▶│ orders       │─1:N─▶│ order_items  │               │
│ ▸ orders     ◉ │   │ id      PK   │      │ id      PK   │      │ id      PK   │               │
│ ▸ order_items  │   │ email        │      │ customer_id  │      │ order_id FK  │               │
│ ▸ payments     │   ╰──────────────╯      ╰──────────────╯      ╰──────────────╯               │
│ ▸ products     │      naranja suave       naranja intenso        naranja suave                 │
│ ▸ audit_log    │                                                                               │
│ …              │    payments (gris)       products (gris)       audit_log (gris)               │
├────────────────┴───────────────────────────────────────────────────────────────────────────────┤
│  Seleccionada: orders · customers 1:N · order_items 1:N · 12 tablas · 18 relaciones            │
╰────────────────────────────────────────────────────────────────────────────────────────────────╯
```

### Columna izquierda «Tablas»
- Todas las tablas y vistas del esquema; búsqueda, agrupación por esquema y tipo (tabla/vista/materializada).
- Muestra filas aproximadas y un punto si tiene relaciones.
- La fila seleccionada se marca con el acento; `↑/↓` recorren la lista; `Enter` selecciona; doble `Enter` abre.
- La columna y el grafo comparten selección; nunca se desincronizan.

### Selección con foco visual (comportamiento central)
| Estado | Color | Opacidad | Aristas | Accesibilidad |
|---|---|---|---|---|
| **Seleccionada** | `--brand-500` (naranja intenso) + borde/insignia | 100 % | Sus aristas, resaltadas | `aria-selected="true"`, «Seleccionada» |
| **Relacionada directa** (1 salto) | `--brand-300` / tinte naranja suave | 100 % | Arista con la seleccionada, resaltada con cardinalidad | «Relacionada» |
| **No relacionada** | Gris (`filter: grayscale(1)`) | ~35 % | Ocultas o muy atenuadas | «Sin relación con la selección» |
| **Hover relacionada** | `--brand-400` | 100 % | Arista más gruesa + tooltip | `aria-describedby` |
| **Hover no relacionada** | Gris claro | ~55 % | — | — |
| **Selección múltiple** | Primaria `--brand-500`; secundarias borde naranja | 100 % | Unión de vecindarios | «Seleccionada» / «Relacionada» |
| **Sin selección** | Color de identidad de cada tabla | 100 % | Todas, con cardinalidad | — |

- Al seleccionar, el resto se vuelve gris **sin moverse**; solo cambia color/opacidad y se eleva la seleccionada.
- Limpiar la selección (`Esc` o clic en el fondo) restaura todos los colores con `stateCrossfade` de 400 ms.
- El foco **no depende solo del color**: insignia, texto en el inspector y `aria-selected`.
- Si la tabla no tiene relaciones, se muestra en naranja y el inspector dice «Sin relaciones».

### Aristas y cardinalidad
- Cada arista lleva una píldora con `1:1`, `1:N` o `N:M` (en la UI también `1:m` y `m:m`), con dirección y columnas.
- Al pasar el ratón: `orders.customer_id → customers.id · 1:N · FK`.
- FK: línea sólida; dependencia de vista: discontinua; `N:M` puede mostrarse con doble línea o píldora `N:M`.
- Si hay varias FK entre las mismas tablas, se dibujan como aristas paralelas o se agrupan con un contador `×2`.
- Las aristas de tablas no relacionadas con la selección se ocultan (rendimiento) o se atenúan al 15 %.

### Layouts e interacción
- Layouts: jerárquico (ELK), fuerza, radial, rejilla, manual. Cambio animado con `spring.soft`.
- Filtros: esquema, solo tablas/vistas, con/sin relaciones, texto, profundidad de vecinos.
- «Aislar» oculta el resto; «Enfocar» encuadra el vecindario; «Ocultar aislados» para esquemas grandes.
- Selección múltiple, arrastrar, fijar, colapsar columnas, menú contextual.
- Doble clic en una tabla abre su panel de detalle; arrastrar al editor inserta el nombre cualificado.
- Exportar PNG/SVG/Mermaid/DBML.

### Rendimiento
- Sin selección: se renderizan todas las aristas visibles (canvas) con virtualización.
- Con selección: solo se dibujan las aristas del vecindario; el resto se descarta antes de pintar.
- 2 000 tablas / 10 000 aristas a 60 fps; el layout no se recalcula al hacer pan/zoom.

## Sistema de diseño

### Marca
- Logo original: [`docs/brand/logo.png`](../brand/logo.png).
- Acento: `--brand-500 #FF7A18`; hover `#FF9A3D`; pulsado `#F25C05`.
- Neutros cálidos: fondo `#0F0B09`, paneles `#17110D`, tarjetas `#211812`, texto `#F7EEE6`.
- Motores: PostgreSQL `#4C8DFF`, MySQL `#F29111`, MariaDB `#B57EDC`, SQLite `#4DB6AC`, Redis `#E5484D`.
- Paleta completa y reglas en [`docs/brand/README.md`](../brand/README.md) y
  [`tokens.css`](../brand/tokens.css).

### Tokens clave
| Token | Oscuro | Claro | Uso |
|---|---|---|---|
| `--bg-0` | `#0F0B09` | `#FFF8F1` | lienzo |
| `--bg-1` | `#17110D` | `#FFFFFF` | paneles |
| `--bg-2` | `#211812` | `#FFF1E4` | nodos |
| `--fg-1` | `#F7EEE6` | `#1B120D` | texto |
| `--accent` | `#FF7A18` | `#E85D00` | acción/foco |
| `--ok` | `#2FBF71` | `#128A4B` | conectado |
| `--warn` | `#F5A524` | `#A15C00` | aviso |
| `--danger` | `#E5484D` | `#C0232B` | error/prod |
| `--info` | `#4C8DFF` | `#1F5FD0` | selección |

- Tipografía: Inter Variable (UI), JetBrains Mono (SQL, cifras, planes), `tabular-nums`.
- Escala 12/13/14/16/20/28/40; radios 8/12/16/20; espaciado base 4.
- Nodos = tarjetas de cristal mate: fondo `--bg-2`, borde 1 px, sombra suave; el estado va en el borde/insignia,
  nunca rellenando toda la tarjeta de color.

### Componentes base
`Button` (primary/secondary/ghost/danger) · `Wizard` + `WizardStep` · `Field` · `TextInput` · `Select` · `Toggle` ·
`Chip` · `Badge` · `Tabs` · `Dialog` · `Toast` · `EmptyState` · `Spinner` · `Kbd` · `DataGrid` · `SqlEditor` ·
`MapCanvas` · `ServerCard` · `DatabaseChip` · `SchemaGraph` · `PlanGraph` · `KeyInspector` · `CommandPalette` ·
`Inspector` · `StatusBadge` · `EnvironmentBadge`.

## Onboarding de primera ejecución

```
┌ Bienvenido a Arka DB ─────────────────────────────────────────────── 1/4 ┐
│  Tu mapa de datos, tus consultas y tu esquema. Configuremos lo básico.   │
│                                                                          │
│  Nombre: [Ada Lovelace________]   Correo (opcional): [____________]     │
│  [ ] Usar Gravatar                                                        │
│                                                                          │
│                                              [Saltar todo]  [Siguiente]  │
└──────────────────────────────────────────────────────────────────────────┘
```

- Cuatro pasos con «Atrás»/«Siguiente»; el paso de IA y el de primera conexión tienen **Saltar**.
- Al terminar (o saltar todo) se guarda `onboarded=true`; no vuelve a mostrarse.
- «Volver a mostrar el asistente» en Ajustes › General.
- Sin red salvo que se configure IA y se pulse probar; sin telemetría.

## Patrón Wizard
```
┌ Nueva conexión ─────────────────────────────────────────── ① Motor ─ ② Servidor ─ ③ Contexto ─ ④ Resumen ┐
│  ¿A qué motor te vas a conectar?                                                                        │
│  (•) PostgreSQL   ( ) MySQL   ( ) MariaDB   ( ) SQLite   ( ) Redis                                      │
│  Entorno: (•) Development  ( ) Test  ( ) Staging  ( ) Production  ( ) Personalizado: [________]          │
│  [x] Solo lectura   ·   Producción nace bloqueada; desbloquear requiere confirmación tipada             │
│                                                                                                         │
│  Puerto por defecto: 5432 · TLS: prefer · Túnel SSH: opcional                                           │
│                                                                                                         │
│  Vista previa:  postgresql://usuario@host:5432/base                                                     │
│                                                    [Cancelar]   [Atrás]   [Siguiente →]                  │
└─────────────────────────────────────────────────────────────────────────────────────────────────────────┘
```
- Validación en vivo con el mismo VO de dominio (vía query `validate.*`); una sola fuente de verdad.
- Paso «Resumen» con lista de efectos y el SQL/comando equivalente cuando aplique.
- Acciones destructivas: botón rojo, resumen y escribir el nombre para confirmar cuando la pérdida es irreversible.
- Con movimiento reducido, los pasos cambian con un fade de 120 ms.

## Editor SQL

```
┌ Consulta SQL ─────────────────────────────── PostgreSQL ▾ ─────────────────────┐
│  1 │ SELECT o.id, o.total, c.name                                              │
│  2 │ FROM orders o                                                             │
│  3 │ JOIN customers c ON c.id = o.customer_id                                  │
│  4 │ WHERE o.total > 100                                                       │
│    │                                                                           │
│    │ ┌─────────────────────────────┐                                           │
│    │ │ ▦ orders        tabla        │                                           │
│    │ │ ▦ order_items   tabla        │                                           │
│    │ │ ƒ COUNT         función      │                                           │
│    │ │ K WHERE         palabra clave│                                           │
│    │ └─────────────────────────────┘                                           │
├────┴───────────────────────────────────────────────────────────────────────────┤
│ Ejecutar  Cancelar  Limpiar      Ctrl/Cmd+Intro ejecuta · Ctrl+Space autocompleta│
└────────────────────────────────────────────────────────────────────────────────┘
```

- **Capa de resaltado + textarea transparente**: el texto real vive en un `<textarea>` (accesible, selección, IME) y
  debajo se pinta el mismo texto tokenizado. El cursor y la selección se ven; el scroll se sincroniza.
- **Estilos**: palabras clave semibold, funciones en color de acento suave, tipos en otro tono, cadenas/números/
  comentarios con sus colores. El estilo no depende solo del color: peso y subrayado en funciones.
- **Selector de dialecto** en la cabecera; por defecto el motor de la conexión. Cambiarlo solo cambia resaltado y
  autocompletado. En Redis se resaltan comandos y se avisa de que la consola Redis es otra vista.
- **Autocompletado**: popup bajo el cursor (o anclado al editor), icono por tipo, detalle, `↑/↓`, `Enter`/`Tab`,
  `Esc`, `Ctrl/Cmd+Space`. Al insertar, respeta el prefijo ya escrito y no duplica comillas.
- **Estados**: vacío con ejemplo, cargando catálogo (solo keywords/funciones), error de tokenización (texto plano, sin
  bloquear), consulta en curso (borde de acento y barra de estado).
- **Ubicación**: en la cabecera del panel hay tres iconos — acoplar a la derecha, acoplar arriba y abrir en ventana
  independiente. El elegido se recuerda por sesión. En «arriba», el editor ocupa el ancho completo y el mapa/esquema
  queda debajo; en ventana, la UI muestra solo la consulta con su conexión/base.
- **Teclado**: `Tab` inserta dos espacios si no hay popup; `Ctrl/Cmd+Enter` ejecuta la selección si hay texto
  seleccionado (si no, todo); `Ctrl/Cmd+Shift+Enter` ejecuta todo; `Esc` cierra el popup o cancela.
- **Ejecutar selección**: el botón principal y la barra de estado cambian a «Ejecutar selección» cuando hay una
  selección no vacía. La selección se resalta con el color de selección normal del editor y se ejecuta con las mismas
  guardias que una consulta completa.
- **Sentencias en vivo (F-07.8)**: al ejecutar, el editor se bloquea para escritura y cada sentencia se colorea según
  su estado: pendiente gris, ejecutando acento, correcta verde, error rojo y omitida atenuada. La barra de estado dice
  «Sentencia 2 de 3» y, si falla, muestra su rango y el error. El estado lleva icono/texto, no solo color. Al editar o
  limpiar, los colores desaparecen.
- **Continuar en error**: interruptor en la barra del editor; por defecto parar en el primer error. Las sentencias
  posteriores se marcan «omitida».
- **Rendimiento**: tokenizar en cada tecla está permitido hasta 20 000 caracteres; por encima, se degrada a resaltado
  por líneas y se avisa. No se bloquea la UI.

## Línea de tiempo de la consulta (F-07.7)

```
┌ Progreso ─────────────────────────────────────────────── 298 ms total ┐
│ ✓ Conectar            12 ms   PostgreSQL 16.3                          │
│ ✓ Preparar             1 ms                                           │
│ ✓ Enviar sentencia     1 ms   SELECT * FROM orders                     │
│ ✓ Ejecutar           240 ms                                           │
│ ✓ Primera fila         8 ms                                           │
│ ✓ Recibir filas       35 ms   3 lotes · 768 filas                      │
│ ✓ Cerrar               2 ms                                           │
│ ─────────────────────────────────────────────────────────────────────  │
│ Total                298 ms                                           │
└────────────────────────────────────────────────────────────────────────┘
```

- Se muestra debajo del editor; se puede colapsar y conserva el último resultado.
- Cada línea: icono de estado, nombre de fase, tiempo y detalle. La fase en curso tiene un indicador animado; con
  movimiento reducido, solo texto «en curso».
- Error: la fase exacta en rojo con el mensaje; las posteriores como «omitida».
- `aria-live="polite"` anuncia la fase actual y el total; nada depende solo del color.
- El detalle no incluye literales sensibles; el SQL de la fase «Enviar» se muestra redactado.

## Pestaña Optimizar (F-21)

```
┌ Optimizar ──────────────────────────────────────────────── 24 h ▾  [Refrescar] ┐
│ Fuentes: ● Estadísticas del motor  ● Esquema  ● Historial local   IA: [○]     │
│                                                                                │
│ ┌ Consultas lentas ─────┐ ┌ Seq scans ──────────┐ ┌ Índices sin uso ────────┐ │
│ │ 12 consultas · 4,2 s  │ │ orders     18 241   │ │ idx_orders_status  0    │ │
│ │ de media 350 ms       │ │ events      9 884   │ │ idx_users_email    0    │ │
│ └───────────────────────┘ └─────────────────────┘ └─────────────────────────┘ │
│                                                                                │
│ ● Crítico  Falta índice en orders(customer_id)          confianza alta         │
│   Evidencia: 18 241 seq scans · 42 consultas filtran por customer_id           │
│   CREATE INDEX CONCURRENTLY idx_orders_customer_id ON orders (customer_id);    │
│   [Abrir en el editor] [Crear migración…]                                      │
│                                                                                │
│ ● Aviso    Consulta repetida: SELECT … FROM events WHERE created_at …          │
│   Evidencia: 128 ejecuciones · 240 ms de media · historial local               │
│   [Ver consulta] [Proponer reescritura]                                        │
└────────────────────────────────────────────────────────────────────────────────┘
```

- Solo lectura: no hay botón «Ejecutar» en las sugerencias; «Crear migración» abre F-09 con el SQL propuesto.
- Cada hallazgo muestra severidad, confianza, evidencia y, si existe, `suggested_sql`.
- La IA es un interruptor opt-in: explica y prioriza; el informe de reglas se ve igual sin ella.
- Sin estadísticas del motor, la pestaña sigue mostrando el historial local y lo indica; sin datos, un estado vacío
  honesto.
- Teclado: `↑/↓` por hallazgos, `Enter` abre detalle, `Esc` cierra; nada depende solo del color.

## Catálogo de motores (estilo DBeaver)

```
┌ Nueva conexión ───────────────────────────────────────────────────────────────────────────────┐
│  [Buscar motor…]   (Todas) (Relacional) (Documental) (Clave-valor) (Analítica) (Archivo)     │
│                                                                                               │
│  ┌──────────┐ ┌──────────┐ ┌──────────┐ ┌──────────┐ ┌──────────┐ ┌──────────┐              │
│  │PostgreSQL│ │  MySQL   │ │ MariaDB  │ │  SQLite  │ │  Redis   │ │Cockroach │              │
│  │● disponible│ │● disponible│ │● disponible│ │● disponible│ │● disponible│ │◐ beta     │              │
│  └──────────┘ └──────────┘ └──────────┘ └──────────┘ └──────────┘ └──────────┘              │
│  ┌──────────┐ ┌──────────┐ ┌──────────┐ ┌──────────┐ ┌──────────┐ ┌──────────┐              │
│  │ ClickHouse│ │ MongoDB  │ │ DuckDB   │ │ TiDB     │ │ Cassandra│ │  + 20 más │              │
│  │○ previsto │ │○ previsto │ │○ previsto │ │○ previsto │ │○ previsto │ │  ver todos│              │
│  └──────────┘ └──────────┘ └──────────┘ └──────────┘ └──────────┘ └──────────┘              │
│                                                                                               │
│  PostgreSQL · relacional · PostgreSQL wire · TCP/TLS/SSH · mínimo 13                          │
│  Capacidades: esquemas · múltiples bases · rutinas · triggers · EXPLAIN · cancelación · DDL    │
│                                                                         [Cancelar] [Siguiente]│
└───────────────────────────────────────────────────────────────────────────────────────────────┘
```

- **Todas las tarjetas se ven**, pero solo las disponibles/beta son seleccionables; las previstas muestran su estado
  y un enlace al roadmap. Nunca se anuncia como disponible un motor sin adaptador probado.
- Cada tarjeta: icono propio o iniciales, nombre, familia, estado, transporte y versión mínima. La ficha inferior
  muestra protocolo y matriz de capacidades.
- Búsqueda difusa por nombre/protocolo; filtros por familia y estado; `↑/↓/←/→` recorren la rejilla y `Enter` elige.
- El icono y el color de identidad del motor se usan en el mapa y el árbol; el estado se muestra con insignia, no
  cambiando el color de identidad.
- No se copian logos, iconos ni capturas de DBeaver. Los logos de terceros requieren licencia o permiso expreso.

## Catálogo de animaciones
| Preset | Valores | Uso |
|---|---|---|
| `instant` | 90 ms ease-out | hover, foco |
| `quick` | 160 ms cubic-bezier(.2,0,0,1) | menús, chips, tooltips |
| `smooth` | 280 ms cubic-bezier(.2,0,0,1) | paneles, cambio de vista |
| `spring.snappy` | stiffness 500 · damping 35 | reordenar, navegación |
| `spring.soft` | stiffness 180 · damping 22 | expansión de nodos, inspector, cambio de layout |
| `draw` | 500 ms ease-in-out sobre `pathLength` | aparición de aristas del ERD |
| `flow` | partículas; velocidad = filas/s | consulta en curso, filas llegando |
| `pulse` | 2.4 s bucle | salud del servidor en línea |
| `celebrate` | 600 ms | consulta correcta, migración aplicada |
| `alarm` | 300 ms, 3 sacudidas ±4 px | error, conexión caída (una vez) |
| `stateCrossfade` | 400 ms | cambio de estado |
| `progressSpring` / `countUp` | spring / 600 ms | progreso y cifras vivas |
| `stagger` | 30–40 ms | entrada de listas y nodos |
| `reduced` | fade 120 ms | sustituto con movimiento reducido |

- Solo se animan `transform`, `opacity`, `stroke-dashoffset` y `pathLength`; el `filter`/glow solo en consulta activa.
- Las partículas del mapa y del grafo van en **una sola capa `<canvas>`** con un `requestAnimationFrame` compartido.
- Se pausan con la ventana oculta/minimizada y con `prefers-reduced-motion`.
- El estado siempre tiene icono y texto, además de color.

## Accesibilidad
- WCAG 2.1 AA: contraste, foco visible, roles ARIA, `aria-live` para resultados y errores.
- Enlace «Saltar al contenido» como primer foco; los diálogos atrapan `Tab`/`Shift+Tab` y devuelven el foco.
- Mapa: lista accesible equivalente; `↑/↓` en la columna, `←/→` en el lienzo, `Enter` inspector.
- ERD: `listbox` virtualizado con `aria-activedescendant`; flechas entre vecinos; `Enter` detalle; `Space` fijar.
- Grid: navegación por celdas, `Enter` edita, `Esc` cancela, `Ctrl/Cmd+C` copia; encabezados con `aria-sort`.
- Movimiento reducido respetado en mapa, ERD, partículas y transiciones.
- Auditoría a11y automatizada con WebDriver en Rust y revisión manual sin violaciones `critical`/`serious`.

## Rendimiento
- Mapa: 200 servidores / 2 000 bases a 60 fps; virtualización por viewport; nodos fuera de pantalla no se montan.
- ERD: 2 000 tablas / 10 000 aristas a 60 fps; aristas en canvas; layout en worker; sin recalcular al hacer pan.
- Grid: 1 000 000 de filas virtualizadas; solo se renderizan las visibles; los `RowBatch` se añaden sin re-render completo.
- Presupuesto de frame < 16 ms; pruebas con WebDriver en Rust + trazas de rendimiento.

## i18n
- Diccionarios `es` y `en`; español por defecto y fallback.
- Claves semánticas (`map.empty`, `query.cancel`, `settings.theme`); nada de literales duplicados.
- No se traducen datos técnicos: nombres de tablas/columnas, SQL, rutas, motores, comandos.
- `aria-label`, `title` y placeholders visibles también pasan por el diccionario.
- Test de completitud: ninguna clave vacía; no hay literales comunes fuera del diccionario.
