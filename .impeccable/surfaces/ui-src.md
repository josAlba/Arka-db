---
version: 1
slug: "ui-src"
primary_target: "ui/src"
related_targets: []
---

# Surface brief · Arka DB app (ui/src)

Scope: toda la app de escritorio (shell, mapa de inicio, ERD, consulta, datos, modales y paneles). Mode: operate.
Audiencia: devs y DBAs en sesiones largas de escritorio, a menudo de noche o en salas con luz baja; teclado primero.
Tarea: ver qué hay (mapa) → entrar (ERD) → consultar/editar → operar con seguridad.
Restricciones: mapa sin aristas + columna izquierda de servidores; ERD naranja intenso/suave/gris con 1:1/1:N/N:M;
logo y naranja de marca; tema claro y oscuro; reduced motion; 2k/10k tablas.

## Direction contract

THESIS: Arka DB es un atlas: cada servidor es una carta celeste y cada tabla, un astro cuya magnitud es su volumen de
datos. Rechaza el gestor gris de árbol + pestañas y el dashboard neón.

OWN-WORLD: fondo noche #0A1021/índigo #16233D/azul carta #24374F, tiza #F2F2E9, niebla #5A6477, naranja de marca para
acción y foco (intenso) y ámbar suave para lo relacionado. Nombres de objetos y UI en
grotesca de trabajo (Hanken Grotesk, semibold para nombres; sin serif ni itálica por decisión del usuario), coordenadas/cifras/SQL en JetBrains Mono tabular. Hairlines de carta y
etiquetas versalitas espaciadas. Tema claro = carta diurna: papel tiza, tinta índigo, mismo naranja.

STORY: el usuario ve todo su cielo de un vistazo, distingue al instante lo grande, lo caído y lo de producción, entra en
una base y la tabla elegida se rodea con la retícula naranja; nunca pierde el contexto.

FIRST VIEWPORT: columna izquierda índigo con todos los servidores (logo, nombre, código S-xx, estado); barra
superior con breadcrumb y paleta de comandos; el lienzo es una carta: cada servidor una placa con hairline y
coordenadas, sus bases como astros escalados por tamaño, sin líneas entre placas; acción primaria «Nueva conexión»
naranja arriba a la derecha.

FORM: atlas estelar (challenger notation-diagram-systems-star-atlas, elegido por el usuario). seed:592d5190e6d8f99c.
Firma: el ERD como placa estelar en canvas — magnitud = filas, retícula naranja sobre la seleccionada, constelación
de vecinos en ámbar con cardinalidad en las líneas, resto en niebla. Animación principal: al abrir la app las placas
"amanecen" (los astros aparecen por magnitud, brillantes primero) una sola vez; al entrar en una base, zoom de placa.
Raises: jerarquía por escala; códigos estables S-04·2; naranja escaso; lo caído en gris, nunca oculto.

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance
