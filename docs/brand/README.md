# Marca · Arka DB

> **Arka DB** hereda el arca de Arka. La carga es una base de datos. El color es cálido: del ámbar al rojo, con el blanco del casco como único color de descanso.

## Assets

| Archivo | Uso |
|---|---|
| [`logo.svg`](logo.svg) | Logo principal sobre fondo cálido redondeado. Para README, web, lanzador e instaladores. |
| [`logo.png`](logo.png) | La misma pieza en PNG 1024 × 1024, para visores que no renderizan SVG. |
| [`logo-mark.svg`](logo-mark.svg) | Símbolo sin fondo. Para favicon, icono de bandeja, cabeceras y estados de carga. |
| [`tokens.css`](tokens.css) | Tokens de color, tipografía, radios, sombras y movimiento. Fuente de verdad para la UI. |

El logo de referencia lo aportó el autor del proyecto. `logo.svg` es una **vectorización de trabajo** fiel a esa pieza; si el máster definitivo cambia, se sustituyen los SVG manteniendo los mismos tokens.

## Reglas de uso

- **Espacio de respeto**: deja libre el equivalente a un cuarto del ancho del símbolo por cada lado. No pegues texto ni bordes al arca.
- **Tamaño mínimo**: 24 px para el símbolo; 96 px para el logo completo.
- **Fondo**: el logo principal ya lleva su fondo cálido redondeado. Sobre fondos oscuros usa `logo.svg`; sobre fondos claros, el mismo logo o `logo-mark.svg` con el wordmark en tinta.
- **No hacer**: deformar, rotar, cambiar la relación arca/base de datos, aplicar sombras duras, usar el logo como patrón, recolorear las olas o el casco con colores de estado.
- **Wordmark**: «Arka DB» en Inter Variable, peso 700, tracking ligeramente negativo. «Arka» en tinta y «DB» en `--brand-500` o en tinta con una barra fina de acento.

## Paleta

### Marca

| Token | Hex | Uso |
|---|---|---|
| `--brand-50` | `#FFF7EF` | fondo de tarjetas seleccionadas, texto sobre naranja |
| `--brand-100` | `#FFE9D2` | rellenos suaves, hover de chips |
| `--brand-200` | `#FFD3A6` | bordes de foco suaves |
| `--brand-300` | `#FFB870` | gráficos, series |
| `--brand-400` | `#FF9A3D` | iconos activos |
| `--brand-500` | `#FF7A18` | **acento principal**, botones primarios, foco |
| `--brand-600` | `#F25C05` | hover del acento, base de datos del logo |
| `--brand-700` | `#D93A00` | pulsado, texto de acento sobre claro |
| `--brand-800` | `#B21E1E` | profundidad del degradado |
| `--brand-900` | `#7A1010` | sombras cálidas, fondo de marca |

### Neutros cálidos

| Token | Oscuro | Claro | Uso |
|---|---|---|---|
| `--bg-0` | `#0F0B09` | `#FFF8F1` | lienzo |
| `--bg-1` | `#17110D` | `#FFFFFF` | paneles |
| `--bg-2` | `#211812` | `#FFF1E4` | tarjetas, nodos |
| `--bg-3` | `#2B1F17` | `#FFE7D3` | hover, campos |
| `--fg-1` | `#F7EEE6` | `#1B120D` | texto principal |
| `--fg-2` | `#CBB8A8` | `#5A463B` | texto secundario |
| `--fg-3` | `#948071` | `#8A7466` | texto terciario, metadatos |
| `--line` | `#3A2A21` | `#E9D5C4` | bordes |
| `--line-strong` | `#5A4032` | `#D4B8A3` | bordes activos |

### Estado

El estado **nunca** cambia el color de identidad del motor ni del servidor: se expresa con insignia, texto, patrón y movimiento. El rojo y el ámbar de estado solo aparecen en insignias y bordes de alerta.

| Token | Hex | Uso |
|---|---|---|
| `--ok` | `#2FBF71` | conectado, consulta correcta |
| `--warn` | `#F5A524` | latencia alta, aviso, solo lectura |
| `--danger` | `#E5484D` | error, conexión caída, producción |
| `--info` | `#4C8DFF` | selección, enlaces |
| `--muted` | `#8A7466` | desactivado, sin conexión |
| `--running` | `#FF8A3D` | consulta en curso (acento vivo) |

### Motores (identidad)

| Motor | Token | Hex |
|---|---|---|
| PostgreSQL | `--engine-postgres` | `#4C8DFF` |
| MySQL | `--engine-mysql` | `#F29111` |
| MariaDB | `--engine-mariadb` | `#B57EDC` |
| SQLite | `--engine-sqlite` | `#4DB6AC` |
| Redis | `--engine-redis` | `#E5484D` |
| SQL Server | `--engine-sqlserver` | `#D94A4A` |
| MongoDB | `--engine-mongodb` | `#2FBF71` |

Los motores son **identidad**, no estado. Un servidor PostgreSQL caído sigue siendo azul; la insignia ✕ roja dice que está caído.

### Grafo

Paleta de 12 tonos para nodos y grupos, armónica con el fondo cálido y sin confundirse con los estados:

`#FF8A3D #FFB020 #F25C05 #E5484D #D96B9B #A66BFF #6B8AFD #2FBFD1 #2FBF71 #8FBF3F #C08A5A #8A7466`

### Selección en el ERD

| Estado | Token | Hex | Uso |
|---|---|---|---|
| Seleccionada | `--brand-500` | `#FF7A18` | Nodo primario, borde, insignia |
| Relacionada | `--brand-300` | `#FFB870` | Vecinos directos, arista resaltada |
| Hover relacionada | `--brand-400` | `#FF9A3D` | Realce al pasar el ratón |
| No relacionada | `--muted` + grayscale | `#8A7466` | Resto, opacidad ~35 % |
| Arista activa | `--brand-500` | `#FF7A18` | Línea del vecindario |
| Arista atenuada | `--line` | `#3A2A21` | Sin selección o fuera del foco |

La cardinalidad (`1:1`, `1:N`, `N:M`) va en una píldora con fondo `--bg-1` y borde; en el vecindario, borde naranja.
El color nunca es el único indicador: hay insignia, texto y `aria-selected`.

## Tema

- **Oscuro por defecto**, cálido, no neutro: el fondo es casi negro con un punto de ámbar. Se siente «sala de control» sin ser frío.
- **Claro** completo, con el mismo acento naranja y neutros cálidos.
- El naranja saturado se reserva para **acción, foco y consulta en curso**. Las superficies grandes usan neutros cálidos; el color intenso no llena la pantalla.
- El blanco del casco del logo es el mismo `--brand-50`; úsalo para texto sobre naranja y para el punto de descanso visual.

## Tipografía

- **Inter Variable** para la interfaz. **JetBrains Mono** para SQL, cifras, rutas, hashes y planes.
- Escala: 12 / 13 / 14 / 16 / 20 / 28 / 40. Radios: 8 / 12 / 20. Espaciado base 4.
- Cifras con `tabular-nums`; el SQL siempre en monoespaciada.

## Movimiento

El movimiento comunica estado, no decora. Presets en [`tokens.css`](tokens.css):

| Preset | Valores | Uso |
|---|---|---|
| `instant` | 90 ms `easeOut` | hover, foco |
| `quick` | 160 ms `cubic-bezier(.2,0,0,1)` | menús, chips |
| `smooth` | 280 ms `cubic-bezier(.2,0,0,1)` | paneles, cambio de vista |
| `spring.snappy` | stiffness 500 · damping 35 | reordenar, navegación |
| `spring.soft` | stiffness 180 · damping 22 | expansión de nodos, inspector |
| `draw` | 500 ms `easeInOut` | aristas del esquema |
| `flow` | partículas, bucle | filas llegando, consulta en curso |
| `pulse` | 2.4 s bucle | salud del servidor |
| `celebrate` | 600 ms | consulta correcta, migración aplicada |
| `alarm` | 300 ms, 3 sacudidas | error, conexión caída |
| `reduced` | fade 120 ms | sustituto con movimiento reducido |

Con `prefers-reduced-motion` o el ajuste «Movimiento reducido» no hay partículas ni latidos; el estado siempre tiene icono y texto.
