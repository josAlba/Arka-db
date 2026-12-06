# ADR-0008 · Asistente IA opcional multi-proveedor

- **Estado**: aceptada
- **Fecha**: 2026-12-06
- **Decisores**: mantenedor
- **Relacionado**: [11 · Asistente IA](../sdd/11-asistente-ia.md)

## Contexto
La IA puede acelerar la escritura y comprensión de SQL, pero también puede filtrar datos, ejecutar acciones peligrosas
o atar el producto a un proveedor. El producto debe funcionar completo sin IA y el usuario debe mantener el control.

## Decisión
- IA **opt-in**, **multi-proveedor** y con **clave propia**: OpenRouter, Anthropic, OpenAI y Ollama local.
- Puerto único `AiCompletionPort`; un adaptador por proveedor; contract tests con servidor HTTP falso.
- Contexto mínimo: esquema, SQL y plan; **sin filas, secretos ni PII por defecto**; redacción y consentimiento.
- La salida es una **sugerencia**; nunca se ejecuta automáticamente. `tool calling` que ejecute SQL queda prohibido.
- Clave en el llavero; la UI solo ve `hasApiKey`.
- Streaming y cancelación; timeout y reintentos solo en errores transitorios.

## Consecuencias
- **Positivas**: el usuario elige proveedor y privacidad; Ollama permite uso local; la IA no compromete la seguridad;
  la UI no se acopla a un SDK.
- **Negativas**: más adaptadores y prompts que mantener; la calidad depende del modelo; hay que educar sobre privacidad.
- **Neutrales**: la feature es P1; el MVP no la necesita.

## Alternativas consideradas
| Alternativa | Por qué no |
|---|---|
| Un solo proveedor | Ata al usuario y a la región; no hay opción local |
| IA que ejecuta SQL con tools | Riesgo inaceptable; la revisión humana es obligatoria |
| Enviar filas para “mejor contexto” | Fuga de datos; solo con consentimiento explícito |
| IA integrada en el servidor | Requiere nube/cuenta; contradice app local y offline |

## Verificación
- Contract tests por proveedor sin red.
- Tests de `PromptBuilder` (recorte, redacción, dialecto).
- Tests de que ninguna sugerencia se ejecuta sola.
- Test de que sin clave no hay llamada de red.
- Revisión de privacidad en el checklist.
