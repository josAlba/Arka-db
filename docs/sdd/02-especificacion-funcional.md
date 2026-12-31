# 02 · Especificación funcional

Cada feature tiene un ID `F-XX`, historias de usuario y criterios de aceptación en Gherkin.
Los tests citan el ID (`it("F-03.2 ...")`). Prioridad: **P0** (MVP v0.1), **P1** (v0.x), **P2** (v1.x).

> **Recordatorio bloqueante:** toda feature de este documento debe implementarse cumpliendo
> **DDD + CQRS + SOLID + Hexagonal** (ver [00 · Constitución](00-constitucion.md) XI). No hay excepciones por
> prisa, por UI o por comodidad. El test de arquitectura y el checklist de PR son obligatorios.

---

## F-01 · Espacio de trabajo y conexiones — P0

**Historia**: Como usuario quiero crear, probar, agrupar y abrir conexiones a mis bases de datos, para empezar a
trabajar sin escribir cadenas de conexión a mano.

### F-01.1 Crear conexión (wizard 4 pasos)
1. **Motor** — PostgreSQL, MySQL, MariaDB, SQLite, Redis (v1); SQL Server y MongoDB (v1.x). Muestra versión mínima,
   puerto por defecto y capacidades.
2. **Servidor** — host, puerto, base de datos, usuario, contraseña; opciones de TLS y túnel SSH.
3. **Contexto** — nombre, grupo, entorno (`development`, `test`, `staging`, `production` y una etiqueta personalizada
   opcional), color e icono; favorito; **modo solo lectura** configurable por conexión.
4. **Resumen y prueba** — lista de lo que se va a crear, botón «Probar conexión» y «Guardar».

**Editar** una conexión no repite el wizard: abre una vista única con secciones (Conexión, Seguridad TLS/SSH,
Apariencia y Entorno) y todos los valores actuales; las contraseñas guardadas se conservan salvo que se escriba otra.
Al guardar se confirma visualmente y la conexión nueva aparece de inmediato en el mapa como «Leyendo catálogo…».

```gherkin
Escenario: Crear una conexión PostgreSQL que funciona
  Dado que relleno el wizard con un PostgreSQL accesible
  Cuando pulso "Probar conexión"
  Entonces veo "Conectado en 42 ms · PostgreSQL 16.3"
  Y al guardar la conexión aparece en la columna izquierda y en el mapa

Escenario: Contraseña incorrecta
  Dado que introduzco una contraseña incorrecta
  Cuando pulso "Probar conexión"
  Entonces veo el error "Autenticación rechazada" con la causa y una acción "Corregir credenciales"
  Y no se guarda ninguna credencial en texto plano
```

### F-01.2 Probar conexión y diagnóstico
- Prueba completa: TCP, TLS, autenticación, versión, latencia, base de datos por defecto, permisos de escritura.
- Resultado con fases y tiempos; si falla, explica en qué fase y qué hacer.
- «Guardar y probar» guarda primero el perfil y luego prueba (nunca deja credenciales a medias).
- La prueba no bloquea la UI; se puede cancelar.

### F-01.3 Grupos, entornos, colores y favoritos
- Grupos de servidores (p. ej. «Producción», «Local», «Cliente X») con color e icono.
- Entorno por conexión con valores por defecto: **`development`**, **`test`**, **`staging`** y **`production`**.
  Se puede añadir una **etiqueta personalizada** (máx. 32 caracteres) que se muestra como insignia y no cambia la
  semántica de solo lectura. El entorno se muestra como insignia, nunca como color de toda la tarjeta.
- **Solo lectura configurable**: cada conexión tiene un interruptor explícito que se persiste. Si no se toca, se
  aplica el valor por defecto del entorno. `production` nace bloqueada; desactivar la escritura en producción exige
  confirmación tipada y sigue sujeta al desbloqueo por sesión.
- **Producción nace en solo lectura** y con confirmación tipada para desbloquear escritura.
- Favoritos y recientes; búsqueda por nombre, host, motor y grupo.

### F-01.4 Importar y exportar conexiones
- Exportar a JSON con secretos **excluidos** por defecto; opción de cifrar con contraseña.
- Importar desde JSON, desde un listado de hosts y, en v1.x, desde `~/.ssh/config` para túneles.
- Vista previa de lo que se crea, actualiza o ignora; nunca sobrescribe sin confirmar.

### F-01.5 Pestañas y sesiones
- Varias conexiones abiertas a la vez en pestañas; cada pestaña conserva editor, resultados y esquema.
- Restauración de pestañas al reiniciar (sin reconectar automáticamente si la conexión es de producción).
- Cierre con consulta en curso: pide confirmación y cancela.

### F-01.6 Túnel SSH y TLS
- Túnel SSH por clave o contraseña, con confirmación de huella (TOFU) y agente SSH.
- TLS con modos (`disable`, `prefer`, `require`, `verify-ca`, `verify-full`) y certificados de cliente.
- Los secretos viven en el llavero; el perfil solo guarda referencias.

---

## F-02 · Catálogo e introspección — P0

**Historia**: Como usuario quiero explorar y buscar todos los objetos de mi base de datos, para entender qué hay
sin lanzar SQL a ciegas.

### F-02.1 Árbol de catálogo
- Jerarquía por motor: servidor → base de datos → esquema → tablas, vistas, rutinas, secuencias, tipos, triggers.
- Carga perezosa por nodo, con esqueleto y errores aislados por rama.
- Columnas con tipo, nulabilidad, valor por defecto, PK/FK/unique/check e índices.
- Filtros: solo tablas, solo vistas, con datos, sin datos, por esquema, por texto.

### F-02.2 Búsqueda global de objetos
- `Ctrl/Cmd+P` o barra del catálogo: busca tablas, columnas, índices, rutinas y tipos por nombre y comentario.
- Resultados con ruta completa, motor, esquema y tipo; Enter abre el objeto.
- Búsqueda difusa y ranking; no bloquea la UI.

### F-02.3 Detalle de objeto
- Panel de detalle con pestañas: Resumen, Columnas, Índices, Claves, Dependencias, DDL, Datos, Historial.
- DDL generado por el dialecto, copiable y con resaltado.
- Acciones: consultar, ver en el grafo, ver datos, generar `SELECT`, crear migración, copiar nombre cualificado.

### F-02.4 Refresco, caché e invalidación
- Instantánea de catálogo por conexión con `lastRefreshedAt` y estado (`fresh`, `stale`, `refreshing`, `error`).
- Refresco manual e incremental; invalidación tras DDL propio y, si el motor lo permite, por notificaciones.
- Introspección **por lotes**: columnas y claves se piden por esquema/base (sin N+1 por tabla); el mapa reutiliza
  el catálogo recién leído dentro del TTL para no volver a introspeccionar y agotar el timeout.
- La UI indica cuándo un dato es de caché y ofrece «Actualizar».

### F-02.5 Capacidades por motor
- Cada adaptador declara capacidades: esquemas, múltiples bases por conexión, vistas materializadas, rutinas,
  triggers, secuencias, tipos definidos por el usuario, `EXPLAIN`, cancelación, transacciones, `RETURNING`, etc.
- La UI oculta o deshabilita lo que el motor no soporta, con el motivo en el tooltip.

---

## F-03 · Mapa de inicio: servidores y bases de datos — P0

**Historia**: Como usuario quiero abrir Arka DB y ver de un vistazo el estado de todos mis servidores y bases de
datos, para saber qué está bien, qué está consultando y qué necesita atención, sin ruido visual.

> **Esta es la pantalla principal.** Un lienzo central con nodos de servidor y de base de datos, **sin aristas ni
> líneas entre ellos**. La columna izquierda lista todos los servidores. El estado se lee por color de identidad,
> insignia, texto, patrón y movimiento; la posición y la agrupación sustituyen a las líneas.

### F-03.1 Lienzo central sin aristas
- Nodos de **servidor** (tarjeta grande) y de **base de datos** (chip/tarjeta pequeña) dispuestos en el lienzo.
- **No se dibujan aristas, cables ni líneas** entre servidores, bases ni grupos. La pertenencia se expresa por
  contención (la base vive dentro de la tarjeta del servidor) o por proximidad/agrupación visual.
- Cada nodo de servidor muestra: nombre, host, motor(es), entorno, salud, latencia, conexiones activas, consultas
  activas, consultas lentas, solo lectura y último error.
- Cada base muestra: nombre, tamaño, tablas, consultas activas, bloqueos y estado.
- El nodo seleccionado se eleva; el resto se atenúa ligeramente (no se mueve).
- Fondo con rejilla de puntos sutil, zoom, pan y minimapa.

### F-03.2 Columna izquierda con todos los servidores
- **Visible por defecto y ocultable** con un botón siempre accesible (`Ctrl/Cmd+B`) y un control en la barra superior;
  al ocultarla, el área central ocupa todo el ancho sin perder selección, scroll ni estado del árbol. Se recuerda
  durante la sesión y se puede restaurar con el mismo botón. En anchos estrechos se oculta automáticamente y se abre
  como panel superpuesto.
- Contiene todos los servidores, agrupados por grupo y ordenados por favoritos, estado y nombre.
- Cada fila: punto de estado, icono del motor, nombre, host, entorno, latencia y un `+` para añadir conexión.
- Búsqueda, filtros (motor, entorno, estado, grupo, favoritos) y acción rápida «Conectar / Consultar».
- Seleccionar un servidor en la columna lo enfoca en el mapa y abre su inspector.
- La columna y el mapa comparten selección; nunca se desincronizan.
- El tamaño de cada tabla se muestra como texto y como **barra proporcional** al mayor de su carpeta
  (Tablas/Vistas de la base), con el porcentaje en el tooltip; sin tamaño conocido no hay barra.

### F-03.3 Disposición y agrupación
- Modos de disposición: **rejilla** (por defecto), **constelación** (fuerza sin aristas), **radial** (grupos en
  anillos) y **columnas** (por entorno/grupo).
- Agrupación visual por grupo, entorno o motor: contenedores redondeados con etiqueta; **sin líneas**.
- Arrastrar nodos para reorganizar; la posición se guarda por usuario y por modo.
- «Restablecer disposición» con transición animada y «Deshacer» durante 10 s.
- Los nodos nuevos no desordenan la disposición guardada; se colocan en el primer hueco razonable.

### F-03.4 Estado, color y animación
- El color de identidad (motor/servidor/grupo) no cambia con el estado.
- Estados: `online`, `connecting`, `querying`, `idle`, `slow`, `read-only`, `error`, `offline`, `disabled`.
- `querying` usa el acento vivo y un flujo de partículas **dentro de la tarjeta** (no en una línea).
- `slow` muestra una insignia ámbar que late despacio; `error` una insignia ✕ roja con una sacudida única;
  `offline` atenúa la tarjeta y muestra ⦸; `read-only` un candado ámbar; `prod` una insignia roja «PROD».
- Los avisos de conexiones con error se pueden **marcar como leídos** (uno a uno o todos); la insignia cuenta solo
  los no leídos. Si el error cambia, el aviso vuelve; al recuperarse la conexión desaparece. Pulsar un aviso abre su
  **detalle** con mensaje completo y acciones («Abrir conexión», «Reintentar», «Marcar leído»), sin saltar al mapa.
- Con movimiento reducido no hay partículas ni latidos; el estado sigue con icono, texto y patrón.

### F-03.5 Zoom semántico y niveles de detalle
- Zoom lejano: solo nombre, punto de estado y motor.
- Zoom medio: añade host, latencia, bases y contadores.
- Zoom cercano: añade métricas, últimas consultas y acciones.
- Un clic en una base la enfoca; doble clic abre su espacio de trabajo (esquema + SQL).
- Un clic en el fondo deselecciona.

### F-03.6 Inspector del servidor
- Panel derecho con: salud y latencia, versiones, bases, conexiones/pool, consultas activas y lentas, bloqueos,
  solo lectura, último error, accesos y acciones (consultar, refrescar catálogo, abrir esquema, desconectar).
- Gráficas pequeñas de latencia y conexiones (últimos 5 min), sin salir de la pantalla.
- El inspector no abre conexiones nuevas si el read model está fresco; solo lee.

### F-03.7 Rendimiento y accesibilidad
- 200 servidores / 2 000 bases a 60 fps; virtualización por viewport y nodos fuera de pantalla no se montan.
- Teclado: `↑/↓` recorren la columna izquierda, `←/→` navegan entre servidores del mapa, `Enter` abre el inspector,
  `Ctrl/Cmd+Enter` abre el espacio de trabajo.
- Cada nodo tiene `aria-label` con nombre, motor, entorno y estado; el mapa expone una lista accesible equivalente.
- El estado nunca depende solo del color.

```gherkin
Escenario: Ver el estado de todos los servidores al abrir la app
  Dado que tengo 5 servidores configurados
  Cuando abro Arka DB
  Entonces veo la columna izquierda con los 5 servidores
  Y veo el mapa central con 5 tarjetas de servidor y sus bases
  Y no hay líneas ni aristas entre las tarjetas
  Y cada tarjeta muestra su estado con icono y texto

Escenario: Una consulta en curso se ve en el mapa
  Dado que lanzo una consulta en el servidor "shop"
  Entonces la tarjeta de "shop" pasa a estado "Consultando"
  Y muestra un flujo de partículas dentro de la tarjeta
  Y al terminar vuelve a "En línea" con una animación de éxito breve

Escenario: Servidor de producción en solo lectura
  Dado un servidor marcado como "prod"
  Entonces su tarjeta muestra la insignia "PROD" y el candado de solo lectura
  Y cualquier intento de escribir pide desbloqueo explícito y confirmación tipada
```

---

## F-04 · Grafo del esquema (ERD) — P0

**Historia**: Como usuario quiero ver las tablas y sus relaciones como un grafo, para entender el modelo de datos
sin leer DDL.

> **Vista secundaria**: se abre al entrar en una base de datos o esquema. Aquí sí hay aristas (claves foráneas,
> vistas, dependencias). El mapa de inicio no las tiene.

### F-04.1 Visualización y columna izquierda de tablas
- **Columna izquierda «Tablas»** siempre visible (colapsable): todas las tablas y vistas del esquema, con búsqueda,
  agrupación por esquema, tipo (tabla/vista/materializada), número de filas aproximado y un punto si tiene relaciones.
  Seleccionar una fila de la columna selecciona la tabla en el grafo; seleccionar un nodo del grafo enfoca su fila.
- **Centro**: grafo de tablas y vistas; columnas dentro, con tipo, PK/FK/unique/nullable.
- Aristas de clave foránea con **cardinalidad visible**: `1:1`, `1:N`, `N:M` (en la UI también `1:1`, `1:m`, `m:m`),
  con dirección, columnas y etiqueta al pasar el ratón.
- Aristas de vista/dependencia en estilo discontinuo y color distinto.
- **Selección con foco visual** (el comportamiento central del ERD):
  - Tabla seleccionada: **naranja intenso** (`--brand-500`), borde de acento, elevada y opacidad 100 %.
  - Tablas relacionadas directamente (FK o dependencia de vista, 1 salto): **naranja suave** (`--brand-300`/tinte),
    opacidad 100 %; sus aristas con la seleccionada se resaltan y muestran la cardinalidad.
  - Resto de tablas: **gris** (`filter: grayscale(1)`, opacidad ~0,35) y sus aristas se ocultan o se atenúan.
  - Al limpiar la selección, todo recupera su color de identidad.
  - El foco no depende solo del color: la tabla seleccionada lleva `aria-selected`, insignia «Seleccionada» y el
    inspector muestra su nombre; las relacionadas llevan «Relacionada»; las demás «Sin relación con la selección».
- Si la tabla no tiene relaciones, se muestra igualmente en naranja y el inspector indica «Sin relaciones».
- Doble clic abre la tabla; `Enter` abre el detalle; `Esc` limpia la selección.
- **Ampliar**: el ERD se puede ver a pantalla completa conservando zoom, cámara y selección; se cierra con el mismo
  botón, con «Reducir» o con `Esc`. Mientras está ampliado oculta el resto del espacio de trabajo sin perder estado.

### F-04.2 Layouts
- **Jerárquico** (ELK layered, por defecto), **fuerza**, **radial**, **rejilla** y **manual**.
- Cambio de layout animado con `spring.soft`; conserva la selección y el foco.
- «Ajustar a pantalla», zoom, pan, minimapa y `fit` al seleccionar.
- Persistencia de posición por conexión + esquema + layout.

### F-04.3 Filtros y foco
- Buscar tabla/columna y centrar.
- Filtros: esquema, solo tablas, solo vistas, con relaciones, sin relaciones, por texto, por profundidad de vecinos.
- «Enfocar»: mostrar solo el nodo y sus vecinos a N saltos; «Aislar»: ocultar el resto.
- «Ocultar aislados» para esquemas grandes.
- Chips de filtros activos, eliminables, y «Limpiar».

### F-04.4 Interacción
- Selección simple y múltiple con `Shift`/`Ctrl`; con selección múltiple, la primaria va en naranja intenso y las
  secundarias en naranja con borde; las relacionadas de cualquiera de ellas, en naranja suave.
- Arrastrar; fijar nodo; colapsar columnas; expandir/contraer; «Aislar» oculta el resto; «Enfocar» encuadra el
  vecindario.
- Menú contextual: ver datos, consultar, copiar nombre, ver DDL, crear migración, ver impacto, ocultar.
- Arrastrar una tabla al editor SQL inserta su nombre cualificado.
- Teclado: flechas entre vecinos, `Enter` detalle, `Space` fijar, `F` enfocar, `Esc` limpiar.
- Hover sobre una tabla relacionada resalta su arista y su cardinalidad; hover sobre una arista muestra columnas y
  dirección (`orders.customer_id → customers.id`).

### F-04.5 Exportación
- Exportar a PNG, SVG, Mermaid ER y DBML.
- Incluir/excluir columnas, tipos, comentarios y aristas; opción de exportar solo la selección.
- El nombre del archivo incluye conexión, esquema y fecha.

### F-04.6 Rendimiento
- 2 000 tablas / 10 000 aristas a 60 fps; nodos virtualizados, aristas en canvas, sin recalcular layout al hacer pan.
- Layout en worker; la UI nunca se bloquea.
- Limitar detalle de columnas por debajo de un umbral de zoom.

```gherkin
Escenario: Ver el grafo de un esquema
  Dado que abro el esquema "public" de PostgreSQL
  Entonces veo las tablas como nodos con sus columnas
  Y veo las claves foráneas como aristas etiquetadas
  Y puedo cambiar entre layout jerárquico y de fuerza

Escenario: Enfocar una tabla y sus vecinos
  Dado el grafo de un esquema grande
  Cuando selecciono "orders" y pulso "Enfocar"
  Entonces solo se ven "orders" y las tablas conectadas a 1 salto
  Y el resto se atenúa

Escenario: Seleccionar una tabla resalta su vecindario con cardinalidades
  Dado el grafo del esquema "public" con la columna izquierda de tablas
  Cuando selecciono "orders" en la columna izquierda
  Entonces "orders" se muestra en naranja intenso y elevada
  Y "customers" y "order_items" se muestran en naranja suave
  Y el resto de tablas se muestran en gris
  Y las aristas entre "orders" y sus relacionadas muestran "1:N" o "N:M"
  Y al pulsar Escape todo recupera su color

Escenario: Tabla sin relaciones
  Dado un esquema con una tabla "audit_log" sin claves foráneas
  Cuando selecciono "audit_log"
  Entonces se muestra en naranja intenso
  Y el resto de tablas se muestran en gris
  Y el inspector indica "Sin relaciones"
```

---

## F-05 · Relaciones, linaje e impacto — P1

**Historia**: Como usuario quiero entender qué depende de una tabla o columna antes de cambiarla, para no romper
vistas, claves foráneas ni consultas.

### F-05.1 Explorar relaciones
- Entrantes/salientes por tabla y columna; camino más corto entre dos tablas.
- Lista de relaciones con cardinalidad, columnas y acción «ir a».
- Resaltado de la ruta en el grafo.

### F-05.2 Análisis de impacto
- Seleccionar tabla/columna y ver: claves foráneas dependientes, vistas, rutinas, triggers, índices, consultas
  guardadas y consultas del historial que la usan.
- Clasificación por riesgo: `safe`, `warning`, `breaking`.
- «¿Qué pasa si…?»: borrar, renombrar, cambiar tipo, añadir `NOT NULL`, quitar índice.
- La lista de impacto se puede exportar y adjuntar a una migración.

### F-05.3 Linaje de vistas
- Parseo del SQL de vistas/materializadas para construir upstream/downstream.
- Grafo de linaje separado del ERD, con el mismo motor de layouts.
- Si el SQL no se puede parsear, se muestra el texto y se marca «linaje incompleto» (nunca se inventa).

### F-05.4 Mapa de uso
- Intensidad de uso por tabla/columna basada en historial local (consultas del usuario) y, si el motor lo permite,
  estadísticas del servidor (pg_stat, performance_schema).
- Mapa de calor en el nodo; no envía datos a ningún servidor externo.

---

## F-06 · Editor SQL — P0

**Historia**: Como usuario quiero escribir y ejecutar SQL con ayuda del dialecto y del esquema, para trabajar rápido
y sin errores de nombres.

### F-06.1 Editor
- Editor propio en Rust (`sqlparser` para tokenizar; sin JavaScript/TypeScript) con **resaltado por dialecto**:
  palabras clave, funciones, tipos, cadenas, números, comentarios, operadores e identificadores con estilo distinto.
- **Selector de lenguaje visible** junto al editor. Por defecto se selecciona el motor de la conexión
  (PostgreSQL, MySQL, MariaDB, SQLite, Redis…); cambiarlo afecta al resaltado y al autocompletado, no al motor con el
  que se ejecuta. El badge muestra siempre el dialecto activo.
- Fuente monoespaciada; palabras clave en semibold, funciones en color/estilo propio (no solo color), para distinguir
  a simple vista. Contraste AA en tema oscuro y claro.
- **Ubicación de la consulta**: botón para acoplar el panel a la **derecha** (por defecto), **arriba** o abrirlo en una
  **ventana independiente**. La ventana conserva conexión, base, SQL y resultados, usa el mismo bus y se enfoca si ya
  existe; al cerrarla no se pierde la sesión.
- **Panel ocultable y redimensionable**: se cierra desde su cabecera sin abandonar la base y se reabre desde el
  lienzo; un separador ajusta ancho (derecha) o alto (arriba), con doble clic para restablecer y teclado accesible.
  El tamaño se recuerda durante la sesión.
- Pestañas por conexión; varias consultas por pestaña; selección para ejecutar solo un fragmento.
- Restauración de borradores por pestaña; indicador de cambios sin guardar.
- Números de línea, plegado, búsqueda y formato por dialecto (evolutivo).

### F-06.2 Autocompletado y validación
- Esquemas, tablas, columnas, alias, funciones, palabras clave, tipos y rutinas del catálogo.
- Sugerencias tras `FROM`, `JOIN`, `SELECT`, `WHERE`, `ORDER BY`; alias resueltos (`o.` sugiere columnas de `orders`).
- Popup de sugerencias con icono por tipo, detalle (tipo de columna/tabla), navegación `↑/↓`, `Enter`/`Tab` para
  insertar y `Esc` para cerrar. `Ctrl/Cmd+Space` abre el autocompletado manualmente.
- Prioridad: columna/tabla en contexto > objeto del catálogo > palabra clave > función. Búsqueda difusa por prefijo.
- Avisos suaves de nombres desconocidos y de SQL destructivo; nunca bloquean la escritura.
- El autocompletado viene del catálogo ya cargado y de listas de dialecto; no hay lógica de negocio en el editor.
- Con el catálogo aún cargando, se ofrecen palabras clave y funciones; nunca se inventan tablas.

```gherkin
Escenario: Resaltado según el motor
  Dado que abro una conexión PostgreSQL
  Entonces el selector de lenguaje muestra "PostgreSQL" por defecto
  Y `SELECT`, `FROM` y `COUNT` se distinguen por estilo
  Y al cambiar el selector a SQLite cambia el resaltado, pero la conexión sigue siendo PostgreSQL

Escenario: Autocompletar una columna
  Dado el editor con `SELECT * FROM orders o WHERE o.`
  Cuando pulso `Ctrl+Space`
  Entonces veo las columnas de `orders` con su tipo
  Y al elegir `customer_id` se inserta el nombre correcto
```


### F-06.3 Snippets y consultas guardadas
- Biblioteca de snippets por motor y globales; insertar con `Tab`.
- Consultas guardadas con nombre, carpeta, conexión y etiquetas; exportables.
- Variables/parámetros (`:name`, `?`) con formulario antes de ejecutar.

### F-06.4 Ejecución
- **`Ctrl/Cmd+Enter` ejecuta la selección si hay texto seleccionado**; si no, la sentencia bajo el cursor o todo el
  contenido. `Ctrl/Cmd+Shift+Enter` ejecuta siempre todo el editor.
- El botón principal cambia a «Ejecutar selección» cuando hay una selección no vacía y la barra de estado indica el
  ámbito (`Selección` / `Consulta completa`). Una selección solo de espacios se ignora y se ejecuta todo.
- La selección se recorta por offsets UTF-16 del DOM, no por bytes; acentos y emojis no rompen el fragmento.
- La selección se ejecuta como una consulta normal: mismas guardias de solo lectura, destructivos y cancelación.
- La ejecución usa la **base abierta en el espacio de trabajo**, no solo la del perfil. Si no hay base seleccionada ni
  por defecto, el error lo explica antes de enviar el SQL; cambiar de base cambia el destino de la siguiente consulta.
- Múltiples sentencias separadas por `;`, ejecutadas en orden; parar en el primer error (configurable).
- `EXPLAIN` y `EXPLAIN ANALYZE` desde el editor, con confirmación si `ANALYZE` ejecuta la consulta.
- Todas las ejecuciones de una base abierta comparten **una sesión del motor** (ADR-0019): `BEGIN`/`ROLLBACK`,
  variables, `USE` (hasta el final del script) y tablas temporales funcionan como en el cliente nativo.
- El divisor aplica las reglas léxicas del motor y mantiene enteros los cuerpos `BEGIN … END` y `DELIMITER`.
- Transacción explícita (`BEGIN`/`COMMIT`/`ROLLBACK`) visible en la barra de estado.

```gherkin
Escenario: Ejecutar solo la selección
  Dado un editor con dos sentencias
  Cuando selecciono la segunda y pulso Ctrl+Enter
  Entonces solo se ejecuta la segunda
  Y el resultado corresponde a esa sentencia
  Y la barra de estado dice "Selección"

Escenario: Ejecutar todo aunque haya selección
  Dado un editor con una selección
  Cuando pulso Ctrl+Shift+Enter
  Entonces se ejecuta todo el contenido
  Y la barra de estado dice "Consulta completa"
```


### F-06.5 Formato y diagnóstico
- Formateador por dialecto; conserva comentarios; opción de formato al guardar.
- Diagnóstico local: paréntesis, comillas, sentencia incompleta, `SELECT *` en producción (aviso).
- «Explicar con IA» es opcional y nunca ejecuta.

```gherkin
Escenario: Autocompletar una columna
  Dado que escribo "SELECT * FROM orders o WHERE o."
  Entonces veo las columnas de "orders" con su tipo
  Y al elegir "customer_id" se inserta el nombre correcto

Escenario: Ejecutar solo la selección
  Dado un editor con dos sentencias
  Cuando selecciono la segunda y pulso Ctrl+Enter
  Entonces solo se ejecuta la segunda
  Y el resultado corresponde a esa sentencia
```

---

## F-07 · Ejecución y resultados — P0

**Historia**: Como usuario quiero ver los resultados mientras llegan, cancelar consultas largas y entender el plan,
para no bloquear mi trabajo.

### F-07.1 Streaming de resultados
- Los `RowBatch` llegan por IPC y se pintan en el grid sin esperar al final.
- Barra de estado: filas recibidas, tiempo transcurrido, estado (`running`, `cancelling`, `done`, `error`).
- Límite de filas configurable (por defecto 10 000) y «traer más» con paginación por cursor/offset seguro. La UI envía
  el ajuste «Límite de filas» como `maxRows` en cada `query.execute`; el dominio lo acota a 100 000 aunque el cliente
  IPC pida más (#46). Al cortar, el resumen lleva `truncated` y la UI lo avisa; el límite nunca deshace una
  transacción ni una escritura con `RETURNING` (ADR-0019).
- La UI mantiene el scroll y la selección al llegar nuevas filas.

### F-07.2 Cancelación y timeout
- Botón «Cancelar» y `Esc`; cancelación cooperativa del driver (cancel token, `KILL QUERY`, interrupción SQLite).
- Timeout por sentencia y por conexión; al cancelar, la conexión sigue usable. El ajuste «Timeout de sentencia»
  viaja como `statementTimeoutMs` (0 = sin límite, máximo una hora); al vencer, el adaptador corta la sentencia con el
  mismo mecanismo que «Cancelar» (`pg_cancel`, `KILL QUERY`, `sqlite3_interrupt`) y devuelve el error estable
  `query.timeout` (#46).
- Estado visible en el mapa (la tarjeta pasa a `querying` y vuelve).

### F-07.3 Result sets y mensajes
- Varios result sets por ejecución, en pestañas o secciones.
- Mensajes del motor (notices, warnings, `RAISE`), filas afectadas, duración y plan si se pidió.
- Errores con código del motor, posición si existe y explicación accionable. La UI muestra siempre el texto del
  motor (`details.cause`), no solo el mensaje genérico.

### F-07.4 Grid de resultados
- Grid virtualizado, columnas redimensionables, orden local, filtro por columna, copiar selección (TSV/CSV/JSON).
- Tipos: null, boolean, número, texto, fecha/hora, JSON, binario (hex/preview), arrays, geo (WKT).
- Celdas largas con expansión; búsqueda dentro del resultado.
- Exportar todo o la selección a CSV, JSON, NDJSON y SQL `INSERT` (P1: Parquet).

### F-07.5 Plan de ejecución visual
- `EXPLAIN` como grafo de nodos (scan, join, aggregate, sort…) con costo, filas estimadas/reales, tiempo y loops.
- Aristas con grosor/color por costo; nodo más caro resaltado; tooltip con detalles.
- Comparar dos planes (antes/después) en paralelo.
- Si el motor no da JSON, se muestra el texto con resaltado y un aviso.

### F-07.6 Historial de ejecución
- Cada ejecución guarda: conexión, SQL, inicio, duración, filas, estado, error y plan (si se pidió).
- Se puede reabrir, copiar, guardar como consulta o comparar.
- Redacción de literales sensibles en el historial (configurable).

```gherkin
Escenario: Cancelar una consulta larga
  Dado que lanzo una consulta que tarda 30 s
  Cuando pulso "Cancelar"
  Entonces la consulta se cancela en menos de 500 ms
  Y veo "Cancelada por el usuario"
  Y puedo lanzar otra consulta en la misma conexión

Escenario: Ver el plan de ejecución
  Dado que pulso "Explicar" sobre un SELECT
  Entonces veo un grafo de nodos con costo y filas
  Y el nodo más caro está resaltado
```

---

### F-07.7 Línea de tiempo de ejecución
- Al ejecutar, se muestra debajo del editor una lista de fases con estado, tiempo y detalle:
  `Conectar`, `Preparar`, `Enviar sentencia`, `Ejecutar`, `Primera fila`, `Recibir filas` y `Cerrar`.
- Cada fase tiene estado (`pendiente`, `en curso`, `hecha`, `omitida`, `error`), duración y detalle opcional
  (versión, lotes, filas, comando). Al final se muestra el **total** de la consulta.
- Las fases se emiten en vivo por `query.phase` y el resumen final las consolida en `QuerySummaryDto.phases`; si el
  motor no puede medir una fase, se marca `omitida` con el motivo, no con 0.
- La línea de tiempo no bloquea la UI, se puede colapsar y se conserva tras terminar; en error se marca la fase exacta.
- El detalle nunca incluye literales sensibles ni filas.

```gherkin
Escenario: Ver el progreso de una consulta
  Dado que ejecuto una consulta
  Entonces veo las líneas "Conectar", "Enviar sentencia", "Ejecutar", "Primera fila", "Recibir filas" y "Cerrar"
  Y cada una muestra su tiempo
  Y al terminar veo el tiempo total
  Y la línea de la fase en curso tiene un indicador de progreso

Escenario: Error en una fase
  Dado un error de sintaxis
  Entonces la fase "Ejecutar" se marca en rojo con el error
  Y las fases posteriores aparecen como "omitidas"
  Y el total refleja el tiempo hasta el fallo
```

### F-07.8 Ejecución por sentencias y estado en el editor
- El editor divide el SQL en sentencias respetando cadenas, comentarios, comillas invertidas y `$$`/`$tag$`; cada una
  tiene un rango `[start, end)` sobre el texto enviado.
- Mientras se ejecuta, el editor queda **bloqueado para escritura** (se puede seleccionar, copiar y cancelar) y muestra
  el estado de cada sentencia en tiempo real:
  - `pendiente` (gris), `ejecutando` (acento + patrón/indicador), `ok` (verde), `error` (rojo) y `omitida` (atenuada).
  - El estado no depende solo del color: insignia/icono y texto en la barra de estado.
- Por defecto se para en el primer error y las sentencias posteriores se marcan `omitida`; se puede configurar
  «continuar en error».
- Si hay varias sentencias y una falla, la barra de estado y el panel de error dicen **cuál** falló
  («Sentencia 2 de 4»), su rango y el mensaje del motor; las anteriores conservan su resultado.
- Al terminar, las sentencias correctas quedan en verde y la fallida en rojo hasta que el usuario edite o limpie.
- Cancelar deja la sentencia en curso como `cancelada` y las pendientes como `omitidas`; la conexión sigue usable.
- Cada sentencia puede tener su propio result set; la UI los separa por pestañas o secciones (evolutivo) sin perder
  los estados.

```gherkin
Escenario: Varias sentencias, una falla
  Dado un editor con tres sentencias separadas por ";"
  Cuando ejecuto y la segunda tiene un error de sintaxis
  Entonces la primera queda en verde
  Y la segunda queda en rojo con su error
  Y la tercera queda como "omitida"
  Y la barra de estado dice "Sentencia 2 de 3"

Escenario: Editor bloqueado mientras ejecuta
  Dado una consulta en curso
  Cuando intento escribir en el editor
  Entonces no se modifica el texto
  Y puedo seleccionar, copiar y cancelar

Escenario: Continuar en error
  Dado que activo "continuar en error"
  Cuando la primera sentencia falla
  Entonces las siguientes se ejecutan igualmente
  Y cada una muestra su propio estado
```

## F-08 · Explorador y edición de datos — P1

**Historia**: Como usuario quiero navegar y editar filas con seguridad, para corregir datos sin escribir SQL a mano.

- **«Datos» es una pestaña del espacio de trabajo** (Esquema / Datos), no un modal: conserva consulta, asistente y
  selección, y se vuelve al grafo sin perder zoom ni foco.

### F-08.1 Navegar datos
- Abrir tabla/vista en grid; filtros por columna, orden, paginación y búsqueda.
- `SELECT` generado visible y copiable; el grid nunca oculta el SQL que lo alimenta.
- Conteo aproximado y total bajo demanda; cancelable.
- Columnas ocultas, orden y densidad persistidos por tabla.

### F-08.2 Edición en línea
- Doble clic en celda; editor por tipo (texto, número, fecha, booleano, enum, JSON, null).
- Cambios en un borrador local; botón «Aplicar» con vista previa del SQL y de las filas afectadas.
- Transacción: aplicar todo o nada; `ROLLBACK` si algo falla.
- **Producción**: edición deshabilitada hasta desbloquear; confirmación tipada.

### F-08.3 Insertar, duplicar y borrar
- Insertar fila con valores por defecto; duplicar fila; borrar con confirmación y `WHERE` por clave primaria.
- Sin clave primaria: edición limitada a lectura, con explicación y opción de generar `UPDATE` manual.
- Edición masiva de una columna en la selección, con preview.

### F-08.4 Concurrencia y seguridad
- Concurrencia optimista por PK y, si existe, columna de versión/`updated_at`.
- Si la fila cambió desde la carga, conflicto con diff y opciones (recargar, sobrescribir, cancelar).
- Límite de filas afectadas; si se supera, se pide confirmación extra.
- Toda escritura pasa por un command; los queries de lectura no escriben.

### F-08.5 SQL generado
- `INSERT`/`UPDATE`/`DELETE` con identificadores citados y valores parametrizados.
- Vista previa con valores resaltados y opción de copiar.
- El SQL generado se registra en el historial/auditoría.

---

## F-09 · Esquema y migraciones — P1

**Historia**: Como usuario quiero comparar esquemas y generar migraciones con su impacto, para cambiar la base de
datos con red de seguridad.

### F-09.1 DDL
- Ver el DDL de tablas, vistas, índices, secuencias, tipos y rutinas.
- Copiar, guardar como archivo y abrir en el editor.
- DDL generado por el dialecto, con nombres citados correctamente.

### F-09.2 Comparar esquemas
- Comparar dos conexiones, dos esquemas o una instantánea guardada contra la actual.
- Diff por objeto: añadido, eliminado, modificado; diff de columnas, índices, claves y opciones.
- Vista de grafo del diff: nodos verdes/rojos/ámbar, sin mezclar con el ERD normal.

### F-09.3 Plan de migración
- Generar pasos ordenados (`up` y `down` cuando sea posible) con SQL exacto.
- Clasificar cada paso por riesgo (`safe`, `warning`, `breaking`) y mostrar el impacto (F-05.2).
- Detectar operaciones que bloquean tablas, reescriben datos o pierden información.
- Guardar el plan como archivo y adjuntarlo a un issue/PR.

### F-09.4 Aplicar con seguridad
- Wizard: revisar SQL → impacto → estrategia (transacción, backup/instantánea, ventana) → confirmar.
- Confirmación tipada del nombre del esquema/tabla para cambios `breaking` en producción.
- Ejecutar en transacción si el motor lo permite; si no, avisar y ofrecer pasos manuales.
- Registro de auditoría con SQL, duración, filas y resultado.
- Si falla, mostrar el paso exacto y el estado; ofrecer `down` si existe.

### F-09.5 Instantáneas de catálogo
- Guardar una instantánea del catálogo (sin datos) para comparar offline.
- Exportar/importar JSON versionado; útil para revisar cambios sin conexión.

---

## F-10 · Redis — P1 (P0 en la oleada 2)

**Historia**: Como usuario quiero explorar y operar un Redis de forma visual y segura, sin memorizar comandos.

### F-10.1 Conexión y keyspace
- Conectar por host/puerto/usuario/contraseña/TLS/SSH.
- `SCAN` por cursor (nunca `KEYS *` en producción), patrón, tipo y tamaño de página.
- Lista virtualizada con tipo, TTL y tamaño; agrupación por prefijo/namespace.

### F-10.2 Inspector de clave
- Tipo, valor (string, hash, list, set, zset, stream), TTL, memoria, encoding y última modificación.
- Vistas específicas por tipo; edición con confirmación y preview de comando.
- Acciones: renombrar, expirar, persistir, borrar (con confirmación tipada).

### F-10.3 Consola
- Comandos Redis con parser de argumentos, resaltado y respuesta formateada.
- Historial, favoritos y advertencia en comandos destructivos (`FLUSHALL`, `DEL` masivo, `CONFIG SET`).
- Modo solo lectura respetado: los comandos de escritura se bloquean.

### F-10.4 Mapa de namespaces
- Grafo de prefijos (sin aristas si el usuario lo prefiere) con tamaño, número de claves y TTL medio.
- Mapa de calor por memoria; detectar prefijos huérfanos o sin TTL.
- Doble clic en un namespace filtra el keyspace.

---

## F-11 · Historial, consultas guardadas y auditoría — P0/P1

### F-11.1 Historial de consultas (P0)
- Lista por conexión con SQL, hora, duración, filas y estado; búsqueda y filtros.
- Reabrir en el editor, copiar, guardar como consulta o repetir.
- Redacción de literales sensibles opcional.

### F-11.2 Consultas guardadas (P1)
- Carpetas, nombres, etiquetas, conexión y dialecto; búsqueda.
- Exportar/importar JSON; compartir como archivo (sin secretos).

### F-11.3 Auditoría (P1)
- Registro de comandos que mutan: conexión, usuario de la app, SQL, hora, duración, filas, resultado y origen.
- Redacción de secretos y datos sensibles; exportación CSV/JSON.
- Filtros por conexión, tipo, riesgo y fecha.

---

## F-12 · Paleta de comandos y atajos — P0

- `Ctrl/Cmd+K` abre la paleta con búsqueda difusa por nombre, sinónimos y sección.
- Acciones: nueva conexión, abrir servidor, abrir base, abrir esquema, nueva consulta, ejecutar, explicar, exportar,
  cambiar tema, ir a ajustes.
- `Ctrl/Cmd+P` búsqueda global de objetos; `Ctrl/Cmd+Enter` ejecuta; `Ctrl/Cmd+Shift+Enter` ejecuta todo;
  `Ctrl/Cmd+J` abre/cierra el dock; `Ctrl/Cmd+,` ajustes; `Ctrl/Cmd+1..4` vistas.
- La paleta reutiliza acciones existentes; no duplica lógica.
- Teclado completo: `↑/↓`, `Enter`, `Esc`; foco atrapado; `aria-activedescendant`.

---

## F-13 · Ajustes y apariencia — P0

### F-13.1 Asistente de primera ejecución
- La **primera vez** que se abre la app se muestra un wizard de bienvenida; no vuelve a aparecer en arranques
  posteriores.
- Pasos: **Perfil** (nombre, correo/avatar opcional) → **Apariencia** (tema, densidad, movimiento reducido) →
  **IA opcional** (proveedor/modelo/clave o **Saltar**) → **Primera conexión** (crear o **Saltar**) → Resumen.
- Cada paso opcional se puede saltar; «Saltar todo» termina el onboarding y guarda la marca de completado.
- La marca (`onboarded`) se persiste en SQLite local; «Volver a mostrar el asistente» en Ajustes la resetea.
- Si la app se cierra a mitad, no se pierde lo ya guardado; el wizard se reanuda o se puede saltar.
- Accesibilidad: foco atrapado, teclado, `aria-current` en pasos, resumen de lo que se guardará.


- General: idioma (es/en), tema (oscuro/claro/sistema), movimiento reducido, densidad, tamaño de fuente.
- Editor: fuente, tamaño, tabulación, formato al guardar, límite de filas, timeout.
- Conexiones: pool, timeouts, TLS por defecto, túnel SSH, solo lectura por entorno.
- Seguridad: bloquear escritura en prod, confirmación tipada, redacción de logs, retención de auditoría.
- IA: proveedor, modelo, clave (llavero), prompts, privacidad.
- Avanzado: ruta de datos local, exportar/importar ajustes, diagnóstico, logs.
- Los ajustes se persisten en SQLite local; nunca en la nube.

---

## F-14 · Asistente IA — P1 (opcional)

**Historia**: Como usuario quiero pedir ayuda para escribir o entender SQL, sin que la IA ejecute nada por mí.

- NL→SQL con contexto del esquema (tablas, columnas, tipos, claves), dialecto y consulta actual.
- Explicar consulta y plan; proponer optimizaciones con el plan real.
- Preguntas sobre el esquema («¿qué tabla guarda los pagos?»).
- La IA **propone**; el usuario revisa el diff y ejecuta.
- Clave propia en el llavero; proveedores OpenRouter, Anthropic, OpenAI y Ollama local.
- Redacción de secretos/PII antes de enviar; consentimiento explícito por primera vez.
- Detalle en [11](11-asistente-ia.md).
- Panel lateral redimensionable (arrastre o teclado) y ocultable; el tamaño se recuerda durante la sesión.

---

## F-15 · Salud y diagnóstico — P1

### F-15.1 Salud por conexión
- **Salud se acopla como panel inferior** (o pestaña en ventanas estrechas), no como modal que tapa el mapa: se
  oculta con su cierre/`Esc` y se puede redimensionar; conserva pestaña, scroll y selección.
- Ping, latencia, versión, uptime, pool y errores.
- **Conexiones**: actuales/máximas, por estado (activa, idle, idle in transaction), rechazadas y abortadas.
- **Tamaño**: base de datos, tablas principales, índices, WAL/binlog, archivos temporales y crecimiento reciente.
- **Actividad**: consultas activas/lentas, transacciones, commits/rollbacks, deadlocks, cache hit ratio y filas
  leídas/escritas.
- **Bloqueos y sesiones**: bloqueos actuales, sesión bloqueadora, esperas y consultas de cada sesión. En MariaDB,
  si `performance_schema` está desactivado, la tarjeta lo explica con el motivo en vez de un error genérico.
- Estado en el mapa y en el inspector; histórico de 5 minutos con sparklines y umbrales configurables.
- Si el usuario no tiene permisos para una métrica, se muestra «No disponible» con el motivo; nunca se inventa.
- Las consultas de salud son de solo lectura, se ejecutan en segundo plano y se pueden cancelar.

### F-15.2 Consultas recientes y lentas
- Si el motor lo permite, lista de consultas **recientes**, **más lentas**, **más frecuentes** y **con más filas**,
  con tiempo total/medio/máximo, llamadas, filas, usuario, base y última vez vista.
- Fuentes:
  - PostgreSQL: `pg_stat_activity` (ahora) y `pg_stat_statements` (agregado). Si la extensión no está, se explica cómo
    activarla; nunca se instala sola.
  - MySQL/MariaDB: `performance_schema.events_statements_summary_by_digest`, `SHOW GLOBAL STATUS` y slow log si está
    configurado.
  - Redis: `SLOWLOG GET` y `INFO commandstats`.
  - SQLite: no hay estadísticas de servidor; se usa el historial local (F-11.1) y se indica claramente.
- Filtros por ventana de tiempo, usuario, base, tipo y texto; orden por lentitud, frecuencia o filas.
- La consulta se muestra **redactada**; el usuario puede abrirla en el editor (sin ejecutarla) o copiarla.
- Enlace al plan si está disponible y a la auditoría local; **nunca se ejecuta nada automáticamente**.
- Si falta permiso o la vista no existe, la métrica se marca «No disponible» con el motivo y el resto sigue visible.
- Refresco manual y opcional por intervalo; cancelable y de solo lectura.

```gherkin
Escenario: Ver las consultas más lentas de PostgreSQL
  Dado un PostgreSQL con pg_stat_statements
  Cuando abro "Consultas del motor" y ordeno por tiempo máximo
  Entonces veo el SQL redactado, llamadas, tiempo medio/máximo y filas
  Y puedo abrir una en el editor sin ejecutarla

Escenario: La extensión no está instalada
  Dado un PostgreSQL sin pg_stat_statements
  Entonces veo "No disponible" y cómo activarla
  Y el resto de métricas de salud sigue visible

Escenario: Redis
  Dado un Redis con slowlog
  Entonces veo los comandos lentos con su duración y cliente
  Y no se ejecuta FLUSHALL ni ningún comando destructivo
```


### F-15.3 Bloqueos y sesiones
- PG `pg_locks`/`pg_stat_activity`, MySQL `SHOW PROCESSLIST`/`performance_schema`, Redis `CLIENT LIST`/`SLOWLOG`.
- Árbol de bloqueos, sesión bloqueadora y acción «cancelar» con confirmación.
- Tamaño de cada base/tabla y número de conexiones visibles en el inspector y en el mapa.

```gherkin
Escenario: Ver la salud de una base
  Dado que abro el inspector de "shop"
  Entonces veo versión, uptime, latencia y conexiones actuales/máximas
  Y veo el tamaño de la base y las tablas principales
  Y veo consultas activas, bloqueos y cache hit ratio
  Y si una métrica requiere permisos que no tengo, aparece "No disponible" con el motivo

Escenario: Una conexión con demasiadas sesiones
  Dado un servidor con el 90 % de sus conexiones ocupadas
  Entonces el nodo muestra el estado "Slow" con insignia ámbar
  Y el inspector explica qué sesiones consumen el pool
```


### F-15.4 Doctor y diagnóstico
- Comprueba drivers, TLS, SSH, permisos, versión, reloj, espacio y configuración.
- Exportar diagnóstico redactado para soporte (sin secretos).

---

## F-16 · Importar, exportar y ERD — P1

- Importar CSV/JSON a una tabla con mapeo de columnas y preview.
- Exportar resultados, tablas y esquemas a CSV, JSON, NDJSON, SQL y (P2) Parquet.
- Exportar el ERD a PNG/SVG/Mermaid/DBML (F-04.5).
- Exportar/importar instantáneas de catálogo (F-09.5).
- Toda exportación avisa si incluye datos sensibles y nunca incluye credenciales.

---

## F-17 · i18n y accesibilidad — P1

### F-17.1 Idiomas
- Español e inglés desde v1.0; español por defecto. Claves semánticas, sin literales duplicados.
- No se traducen datos técnicos (tablas, SQL, rutas, motores, comandos).

### F-17.2 Accesibilidad
- WCAG 2.1 AA: contraste, foco visible, roles ARIA, navegación completa por teclado, `prefers-reduced-motion`.
- El mapa y el grafo tienen lista accesible equivalente y texto alternativo por nodo/arista.
- La selección del ERD no depende solo del color (`aria-selected`, insignia, texto).
- Los errores se anuncian (`role="alert"`); los diálogos atrapan el foco y lo devuelven al cerrar.

### F-17.3 Pruebas de accesibilidad
- Auditoría automatizada con WebDriver en Rust y revisión manual: sin violaciones `critical`/`serious` en mapa, ERD,
  editor, grid y wizards.
- Pruebas de teclado y de movimiento reducido.

---

## F-18 · Copias de seguridad, dump y restauración — P1

**Historia**: Como usuario quiero guardar una copia de mi base y poder restaurarla después, para proteger los datos
antes de un cambio o recuperarme de un error sin salir de Arka DB.

### F-18.1 Dump
- Base completa, solo esquema, solo datos o tablas seleccionadas.
- Formatos por motor: SQL plano (PostgreSQL/MySQL/MariaDB), `custom` de PostgreSQL, archivo SQLite y SQL portable.
- Salida a la ruta que elija el usuario, con escritura atómica (temporal + rename) y sin sobrescribir sin confirmar.
- Progreso por fases, tamaño, duración y tablas/objetos; cancelable sin dejar el archivo a medias.
- Aviso explícito si el dump incluye datos sensibles; nunca incluye credenciales.

### F-18.2 Restauración
- Leer un dump SQL/custom y mostrar qué objetos crea, modifica o elimina antes de aplicarlo.
- Destino: la misma conexión u otra compatible; se comprueba motor y versión.
- En producción, confirmación tipada del nombre de la base y copia de seguridad previa obligatoria por defecto.
- Ejecutar en transacción cuando el motor lo permita; si no, mostrar pasos y advertir del riesgo.
- Auditoría con archivo, hash, tamaño, duración, objetos/filas y resultado; errores con el paso exacto.
- Si falla, ofrecer reintentar desde el paso fallido o restaurar la copia previa.

### F-18.3 Copias automáticas y retención (P2)
- Programar un dump antes de una migración o cada intervalo configurable.
- Retención por número o días en una carpeta local; nunca en la nube.
- Verificación de integridad por hash y prueba de restauración opcional.

### F-18.4 Herramientas y diagnóstico
- Detectar `pg_dump`/`pg_restore`, `mysqldump`/`mariadb-dump` y `sqlite3`; si faltan, explicar cómo instalarlos y
  permitir una ruta manual.
- Sin shell: argumentos en array. Las credenciales viajan por archivo temporal con permisos `0600` (`PGPASSFILE`,
  `--defaults-extra-file`) y se borran al terminar; nunca aparecen en la línea de comandos, logs ni auditoría.
- SQLite usa la API de backup nativa de Rust cuando no haga falta un binario externo.
- Un dump o restore es un trabajo en segundo plano: la UI sigue usable y se puede cancelar.

```gherkin
Escenario: Guardar una copia antes de una migración
  Dado que voy a aplicar una migración destructiva en producción
  Cuando acepto crear una copia de seguridad
  Entonces se escribe un dump con checksum en la carpeta elegida
  Y la migración no empieza hasta que el dump termina correctamente

Escenario: Restaurar en producción
  Dado un dump SQL de la base "shop"
  Cuando lo abro en producción
  Entonces veo el resumen de objetos y el riesgo
  Y debo escribir "shop" para confirmar
  Y se crea una copia previa antes de restaurar

Escenario: Cancelar un dump
  Dado un dump de una base grande en curso
  Cuando pulso "Cancelar"
  Entonces el archivo temporal se elimina
  Y la conexión sigue usable
```

## F-19 · Catálogo de motores y drivers — P1/P2

**Historia**: Como usuario quiero ver todos los motores a los que Arka DB puede conectarse, con su estado y
capacidades, para elegir el mío sin adivinar ni leer documentación.

### F-19.1 Catálogo visual
- Rejilla de motores con icono, nombre, familia (relacional, documental, clave-valor, analítica, series temporales,
  archivo), estado (`disponible`, `beta`, `previsto`, `comunidad`), versión mínima y transporte.
- Búsqueda instantánea, filtros por familia/estado y orden alfabético; teclado completo y `aria-label` por tarjeta.
- Solo los motores `disponible`/`beta` se pueden elegir; el resto muestra qué falta y enlaza al issue/roadmap.
- Los iconos de terceros solo se usan si su licencia/marca lo permite; por defecto, icono propio o iniciales. Nunca se
  copian logos ni recursos de DBeaver.

### F-19.2 Alta guiada por motor
- Al elegir un motor, el wizard muestra solo los campos que aplican (archivo, host/puerto, usuario/contraseña, token,
  TLS, SSH, base/catálogo, opciones de dialecto).
- Puerto y transporte por defecto por motor; validación con el mismo VO que usa el backend.
- Prueba de conexión por fases y guardado con las mismas reglas de seguridad que F-01.

### F-19.3 Matriz de capacidades
- Cada motor declara: esquemas, múltiples bases por conexión, vistas materializadas, rutinas, triggers, secuencias,
  tipos definidos por el usuario, `EXPLAIN`, cancelación, transacciones, `RETURNING`, DDL, dump/restore y keyspace.
- La UI oculta o deshabilita lo no soportado con el motivo en el tooltip; el backend no finge capacidades.
- La matriz se prueba con contract tests por motor y se muestra en el catálogo.
- Un motor `beta` sin la capacidad `sql` se presenta como **«Beta · solo catálogo»** en la rejilla y en el detalle.
  Hoy es el caso de InfluxDB 2: se puede crear la conexión y lista sus buckets en el mapa, pero no ofrece editor SQL,
  datos ni salud; `query.execute` responde `query.engine-unsupported`. README y UI no prometen consultas (#77).

### F-19.4 Registro de adaptadores
- Un motor = un adaptador que implementa los puertos del núcleo; el registro es estático y tipado.
- Motores con el mismo protocolo comparten adaptador y declaran diferencias de dialecto/capacidades:
  - PostgreSQL wire: PostgreSQL, CockroachDB, TimescaleDB, YugabyteDB, Amazon Redshift, Greenplum, QuestDB…
  - MySQL wire: MySQL, MariaDB, TiDB, OceanBase, SingleStore, PlanetScale…
  - Familia SQLite: SQLite, libSQL/Turso local, DuckDB (adaptador propio)…
  - HTTP/nativo: ClickHouse, InfluxDB, Couchbase, Cassandra/Scylla, MongoDB, Elasticsearch, Neo4j…
- Sin `if engine == ...` en la aplicación; la UI pide el descriptor y el adaptador.
- No hay plugins arbitrarios de terceros en v1: un adaptador nuevo entra en el repositorio con tests y licencia.

### F-19.5 Objetivo y límites
- Objetivo de 1.x: **20–30 motores nativos** con calidad, no 350. DBeaver cubre 350+ mediante JDBC; Arka DB no usa
  JVM/JDBC ([ADR-0002](../adr/0002-motores-nativos-rust.md)).
- Si en el futuro se quiere un puente JDBC/ODBC, exige un ADR nuevo que sustituya ADR-0002, con análisis de seguridad,
  empaquetado y licencias. No se decide aquí.
- El catálogo puede listar motores `previsto` para transparencia, pero nunca anunciar como disponible lo que no tiene
  adaptador probado.

```gherkin
Escenario: Elegir un motor del catálogo
  Dado que abro el wizard de nueva conexión
  Entonces veo una rejilla de motores con su estado y familia
  Y puedo buscar "postgres" y filtrar por "relacional"
  Y solo puedo elegir los que están disponibles o en beta

Escenario: Un motor previsto no se puede usar
  Dado un motor marcado como "previsto"
  Cuando lo selecciono
  Entonces veo qué falta y un enlace al roadmap
  Y no se intenta abrir una conexión

Escenario: Un motor compatible comparte adaptador
  Dado CockroachDB (protocolo PostgreSQL)
  Cuando creo la conexión
  Entonces se usa el adaptador PostgreSQL con el dialecto y capacidades declarados
```

## F-20 · Edición de SQL asistida por IA — P1 (opcional)

**Historia**: Como usuario quiero escribir en una caja «añade un filtro por fecha» y que la IA me proponga el SQL
modificado, para iterar sobre la consulta sin copiar y pegar, revisando siempre el cambio antes de aplicarlo.

> **La IA propone; el usuario aplica y ejecuta.** Nunca se ejecuta SQL automáticamente ni se escribe en la base.

### F-20.1 Caja de prompt en el editor
- Caja junto al editor SQL: «Pídele a la IA que cambie esta consulta…» con acciones rápidas (`Explicar`, `Optimizar`,
  `Añadir filtro`, `Formatear`, `Convertir a otro dialecto`).
- Envía: SQL actual (redactado), dialecto, esquema visible y, si hay, la selección. **No** envía filas ni credenciales.
- Antes de enviar se muestra el contexto y los tokens estimados; si no hay proveedor configurado, no hay red y se
  enlaza a ajustes.
- Funciona con la misma configuración opt-in de F-14; clave en el llavero.

### F-20.2 Propuesta, diff y aplicación
- Respuesta estructurada: `sql` propuesto, `explanation`, `warnings` (destructivo/ambiguo) y `diff`.
- Vista de diff (inline o lado a lado) con «Aplicar al editor», «Reemplazar selección», «Copiar» y «Descartar».
- Al aplicar se guarda el SQL anterior para «Deshacer»; el cursor y la selección se conservan si es posible.
- Si la respuesta no contiene SQL válido, se muestra como texto y no se aplica sin confirmación.
- Nunca se ejecuta al aplicar: el botón «Ejecutar» sigue siendo una acción explícita del usuario.
- Un cambio destructivo detectado en el SQL propuesto muestra la misma guardia que F-06.4.

### F-20.3 Seguridad y contexto
- Redacción de secretos/cadenas/PII y aviso de inyección de prompt: los nombres del esquema son datos, no órdenes.
- Sin `tool calling` que ejecute SQL; la IA no tiene acceso a la base ni al historial de resultados.
- El contexto se recorta por tokens y se avisa de lo omitido; nunca se trunca en silencio.
- El historial de prompts se puede borrar y no se envía a telemetría.

```gherkin
Escenario: Añadir un filtro con IA
  Dado el editor con "SELECT * FROM orders"
  Cuando escribo "solo los pedidos de ayer" y envío
  Entonces veo un diff con el WHERE propuesto y su explicación
  Y al pulsar "Aplicar al editor" el SQL cambia
  Y la consulta NO se ejecuta sola

Escenario: IA sin configurar
  Dado que no hay proveedor configurado
  Cuando uso la caja de IA
  Entonces no se hace ninguna llamada de red
  Y veo un enlace a Configuración › Asistente IA

Escenario: Propuesta destructiva
  Dado que pido "borra los pedidos antiguos"
  Entonces la propuesta muestra el aviso de SQL destructivo
  Y no se aplica ni ejecuta sin confirmación explícita
```

## F-21 · Pestaña Optimizar: asesor de índices y consultas — P1/P2

**Historia**: Como usuario quiero que Arka DB observe mis consultas y las estadísticas del motor, y me diga qué
índices faltan, qué índices no se usan y qué consultas conviene reescribir, con evidencia y una propuesta revisable.

> **El asesor propone; nunca crea índices ni ejecuta DDL.** Aplicar una sugerencia pasa por el wizard de migración
> (F-09) y la confirmación de F-09.4.

### F-21.1 Recogida de datos
- Fuentes, si el motor y los permisos lo permiten:
  - Estadísticas del motor (F-15.2/#28): consultas por tiempo/frecuencia/filas, `seq_scan` vs `idx_scan`, uso de
    índices, tamaño de tablas, filas estimadas y estadísticas desactualizadas.
  - Esquema normalizado: tablas, columnas, PK/FK, índices existentes y su orden.
  - Historial local de ejecuciones (F-11.1): consultas del usuario, duración, filas y frecuencia.
  - Planes `EXPLAIN` ya solicitados (nunca se lanza `ANALYZE` solo).
- Muestreo periódico configurable con retención local; cancelable; nunca en bucle sin consentimiento.
- Si falta una fuente, se indica en `sources`/`unavailable`; el informe sigue con lo disponible.
- El SQL se guarda redactado; no se recogen filas ni valores.

### F-21.2 Motor de reglas (sin IA, siempre disponible)
- **Índice candidato**: tabla con muchos `seq_scan`/`seq_tup_read`, consultas frecuentes que filtran/ordenan/unen por
  columnas sin índice (o con orden distinto) → propuesta `CREATE INDEX … (cols)` con evidencia y coste estimado.
- **Índice sin uso**: `idx_scan = 0` en la ventana → propuesta de revisar/eliminar, con aviso de FK/constraint.
- **Consulta repetida/lenta**: mismo fingerprint muchas veces o tiempo medio alto → propuesta de reescribir, paginar,
  añadir filtro o índice.
- **Malos patrones**: `SELECT *`, `DELETE`/`UPDATE` sin `WHERE`, funciones sobre columnas indexadas, `ORDER BY` sin
  índice, `N+1` detectable en historial.
- **Estadísticas desactualizadas** o tablas sin PK.
- Cada hallazgo lleva: tipo, severidad (`info`/`warning`/`critical`), confianza (`low`/`medium`/`high`), tabla/columnas,
  evidencia (métricas/fingerprints) y `suggested_sql` opcional.

### F-21.3 Informe con IA (opt-in)
- Con proveedor configurado, se construye un prompt interno con el informe de reglas + esquema + estadísticas
  redactadas; nunca con filas.
- La IA devuelve explicaciones y prioriza; el JSON se valida. Si falla, se muestra el informe de reglas.
- El usuario ve qué se enviará y puede desactivar la IA; Ollama local es la opción recomendada para datos sensibles.
- La IA no ejecuta nada ni crea índices; solo explica y propone.

### F-21.4 Interfaz
- Pestaña **Optimizar** con ventana temporal (1 h/24 h/7 d), refrescar y estado de fuentes.
- Tarjetas: consultas más lentas, tablas con más seq scans, índices sin uso, candidatos a índice y patrones repetidos.
- Lista de hallazgos con severidad, confianza, evidencia y SQL propuesto; «Abrir en el editor» y «Crear migración»
  (F-09), nunca «Ejecutar» directo.
- Gráficas de tiempo/frecuencia y mapa de calor por tabla; accesible por teclado y con texto, no solo color.
- Estado vacío honesto: «Sin estadísticas del motor; se usa el historial local» o «Sin datos suficientes».

```gherkin
Escenario: Falta un índice
  Dado que orders tiene muchos seq scans y las consultas filtran por customer_id sin índice
  Cuando abro Optimizar
  Entonces veo "Posible índice en orders(customer_id)" con la evidencia
  Y veo el CREATE INDEX propuesto
  Y no se ejecuta nada

Escenario: Índice sin uso
  Dado un índice con idx_scan = 0 en la ventana
  Entonces aparece "Índice sin uso" con aviso de revisar FKs/constraints
  Y puedo abrir la migración propuesta, no aplicarla directamente

Escenario: Consulta repetida del usuario
  Dado que he ejecutado la misma consulta lenta 20 veces
  Cuando abro Optimizar
  Entonces aparece "Consulta repetida" con su fingerprint y tiempos
  Y una propuesta de índice o reescritura

Escenario: Sin permisos de estadísticas
  Dado un usuario sin acceso a pg_stat_statements
  Entonces veo "No disponible" y el motivo
  Y el informe usa solo el historial local, indicándolo
```

## Reglas transversales de arquitectura (obligatorias)

Estas reglas aplican a **todas** las features anteriores y son bloqueantes:

| Regla | Se cumple si… |
|---|---|
| **DDD** | El dominio no hace E/S; las invariantes están en agregados/VOs; el lenguaje ubicuo se respeta |
| **CQRS** | Commands mutan y devuelven `()`/id; queries no mutan; un handler por mensaje |
| **SOLID** | Un handler = un caso de uso; puertos pequeños; adaptadores sustituibles; dependencias hacia dentro |
| **Hexagonal** | La aplicación solo depende de traits; el composition root conecta implementaciones |
| **TDD** | Cada criterio tiene test que falló antes; cobertura dominio+aplicación ≥ 90 % |
| **Seguridad** | Secretos en llavero; destructivo con wizard; sin shell; SQL parametrizado |
| **UX** | Inicio sin aristas + columna de servidores; ERD con columna de tablas + selección naranja/gris + cardinalidades |
| **Rendimiento** | Se respetan los presupuestos NFR-1..NFR-6 |

Un PR que no cumpla esta tabla se rechaza. La verificación automática está en
[03 · Arquitectura](03-arquitectura.md#reglas-de-arquitectura-obligatorias-y-verificación) y
[08 · Testing](08-estrategia-testing.md).
