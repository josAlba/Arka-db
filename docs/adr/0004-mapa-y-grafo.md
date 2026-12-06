# ADR-0004 · Mapa de inicio sin aristas + grafo ER secundario

- **Estado**: aceptada
- **Fecha**: 2026-12-06
- **Decisores**: mantenedor
- **Relacionado**: [05 · UX/UI](../sdd/05-ux-ui.md), [04 · Dominio](../sdd/04-modelo-de-dominio.md)

## Contexto
La inspiración visual de Arka es un esquema central con nodos y líneas que muestran el estado. Para una base de datos,
las líneas entre servidores no aportan: no hay un “flujo” entre ellos y ensucian el lienzo. El usuario quiere ver, al
abrir, **el estado de todos los servidores y bases**, con una columna izquierda que los liste todos, y sin cables.

## Decisión
1. **Inicio = mapa de servidores/bases** en un lienzo central, **sin aristas ni líneas**. La pertenencia se expresa por
   contención (la base dentro de la tarjeta del servidor) o por agrupación visual. La columna izquierda lista todos los
   servidores y comparte selección con el mapa.
2. **Esquema = grafo ER** en una vista secundaria, con aristas de claves foráneas y dependencias. Se abre al entrar en
   una base de datos o esquema. Incluye **columna izquierda con todas las tablas**.
3. **Selección en el ERD**: tabla seleccionada en naranja intenso; relacionadas directas en naranja suave; resto en
   gris. Las aristas del vecindario muestran cardinalidad `1:1`, `1:N`, `N:M`. El foco no depende solo del color.
4. El estado se expresa con insignia, texto, patrón, grosor y movimiento; el color de identidad no cambia.
5. Layouts del mapa: rejilla, constelación (fuerza sin aristas), radial y columnas. Persistencia por usuario.
6. Canvas (`web-sys`) para nodos, partículas y aristas de alto volumen; layout en Rust (`petgraph` + algoritmos
   propios); transiciones CSS/Leptos. Sin React Flow, ELK ni Motion.

## Consecuencias
- **Positivas**: pantalla de inicio legible, calmada y escalable; el estado se lee sin ruido; el ERD mantiene su valor
  cuando el usuario lo necesita; menos complejidad que un grafo de servidores con aristas.
- **Negativas**: hay que educar al usuario en que el mapa no muestra relaciones; el ERD es otra vista.
- **Neutrales**: el mapa sigue siendo un “grafo” de nodos para layouts y zoom semántico, aunque no tenga aristas.

## Alternativas consideradas
| Alternativa | Por qué no |
|---|---|
| Mapa con líneas servidor→servidor | No representan nada; ensucian y confunden |
| Solo árbol de conexiones | Pierde la lectura de estado de un vistazo; es lo que queremos evitar |
| Un único grafo que cambie de mapa a ERD | Rompe la calma del inicio y mezcla dos tareas |
| Dashboard de tarjetas en grid estático | Menos visual y menos “Arka”; sin zoom semántico ni disposición |

## Verificación
- Test de regresión: el mapa de inicio **no renderiza aristas**.
- Prueba de rendimiento 200 servidores / 2 000 bases a 60 fps.
- Test de que la columna izquierda y el mapa comparten selección.
- Prueba E2E: abrir inicio → ver mapa sin líneas → abrir esquema → ver aristas.
