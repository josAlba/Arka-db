# ADR-0016 · Mapa de contextos: `connections` y `catalog` como upstream

- **Estado**: aceptada
- **Fecha**: 2026-12-08
- **Decisores**: mantenedor
- **Relacionado**: [03 · Arquitectura](../sdd/03-arquitectura.md), [04 · Modelo](../sdd/04-modelo-de-dominio.md), [ADR-0007](0007-seguridad-credenciales-modo-lectura.md)

## Contexto
La auditoría DDD detectó que `query`, `catalog`, `map` y `assistant` importan tipos del dominio de `connections`
(`ConnectionProfile`, `ConnectionSecrets`, `ReadOnlyPolicy`) y que `map` importa `CatalogSnapshot` del dominio de
`catalog`. El SDD dice que un contexto no importa el dominio de otro y que se comunican por IDs, puertos o eventos.
Duplicar esos tipos en cada contexto o introducir una capa anticorrupción completa añadiría mucho código y riesgo de
divergencia justo en la parte de seguridad (credenciales, solo lectura, TLS/SSH).

## Decisión
- `connections` es un **núcleo upstream compartido** para identidad de conexión, perfil, secretos resueltos, política de
  solo lectura y destino. Su dominio es estable y no depende de otros contextos.
- `catalog` publica `CatalogSnapshot` como **lenguaje publicado** (published language). `map` es downstream
  *conformist* y puede consumirlo; no lo reescribe.
- `query`, `catalog`, `map` y `assistant` pueden depender de los tipos anteriores. **Ningún otro** contexto puede
  importar el dominio de otro; cualquier nuevo acoplamiento exige actualizar este ADR y el test de arquitectura.
- Los DTOs del contrato siguen siendo la frontera con la UI; la UI nunca ve estos tipos.
- La aplicación de cada contexto depende de **puertos pequeños** (reader/writer separados) aunque compartan el mismo
  adaptador de infraestructura.

## Consecuencias
- **Positivas**: una sola definición de perfil/credenciales/solo lectura; menos duplicación y menos riesgo de que la
  política de seguridad diverja; el composition root sigue siendo el único que conoce adaptadores.
- **Negativas**: `connections` se convierte en dependencia transversal y hay que cuidar su estabilidad; un cambio de
  firma afecta a varios contextos.
- **Neutrales**: el test de arquitectura debe permitir explícitamente estas importaciones y rechazar las demás.

## Alternativas consideradas
| Alternativa | Por qué no |
|---|---|
| Duplicar `ConnectionProfile`/`Secrets` por contexto | Divergencia en seguridad y mapeos frágiles |
| Capa anticorrupción completa para cada contexto | Coste alto para un monolito modular pequeño |
| Mover todo a `shared` | `shared` quedaría con reglas de negocio; prohibido por la plantilla |
| Dejar las importaciones sin documentar | La auditoría lo marcó como bloqueante |

## Verificación
- Test de arquitectura con allowlist de imports entre contextos: solo `connections`/`catalog` como upstream.
- `cargo test -p arka-db-core --test architecture` y `cqrs` en verde.
- Revisión de que la UI solo depende de `arka-db-contract`.
