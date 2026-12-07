# ADR-0009 · Marca y tema cálido derivados del logo

- **Estado**: aceptada
- **Fecha**: 2026-12-06
- **Decisores**: mantenedor
- **Relacionado**: [Marca](../brand/README.md), [05 · UX/UI](../sdd/05-ux-ui.md)

## Contexto
El logo de Arka DB es un arca blanca con una base de datos naranja sobre un degradado ámbar → naranja → rojo. La app
necesita una identidad coherente, pero también legibilidad, accesibilidad y jerarquía: si todo es naranja, nada
destaca y el estado se pierde. Además, los motores tienen colores de marca reconocibles y los estados necesitan
verde/ámbar/rojo.

## Decisión
1. **Acento naranja** `#FF7A18` para acción, foco y consulta en curso. No se usa como fondo de grandes superficies.
2. **Neutros cálidos** (casi negros con matiz ámbar) para el tema oscuro por defecto; tema claro cálido completo.
3. **Color de identidad** por motor/servidor/grupo (PostgreSQL azul, MySQL naranja, MariaDB violeta, SQLite teal,
   Redis rojo…). El estado **no** cambia el color de identidad; se expresa con insignia, texto, patrón y movimiento.
4. **Rojo y ámbar de estado** solo en insignias/bordes de alerta; el gris se reserva para desactivado/sin conexión.
5. **Logo original** en `docs/brand/logo.png`; las variantes SVG provisionales no forman parte de la identidad visual.
6. **Movimiento** con presets (`instant`, `quick`, `smooth`, `spring.*`, `draw`, `flow`, `pulse`, `celebrate`,
   `alarm`, `reduced`) y respeto a `prefers-reduced-motion`.

## Consecuencias
- **Positivas**: identidad fuerte y cálida, coherente con el logo; buena jerarquía; accesibilidad; el estado se lee
  sin depender del color.
- **Negativas**: hay que resistir la tentación de usar naranja en todo; los motores con naranja (MySQL) pueden
  confundirse con el acento, se mitiga con icono y etiqueta.
- **Neutrales**: el logo vectorial es una adaptación de trabajo; se sustituye por el máster final sin cambiar tokens.

## Alternativas consideradas
| Alternativa | Por qué no |
|---|---|
| Monocromo naranja | Pierde jerarquía y estados; cansa |
| Tema frío tipo “sala de control” azul | No dialoga con el logo cálido |
| Usar el rojo del logo como acento | Se confunde con error/peligro |
| Colores de estado en toda la tarjeta | Ruido y pérdida de identidad del motor |

## Verificación
- Contraste AA de tokens en ambos temas.
- Test visual de mapa/ERD con 30 servidores de motores distintos.
- Test de estado sin color (escala de grises) y con movimiento reducido.
- Revisión de marca en PRs que toquen `docs/brand/` o `design-system/`.
