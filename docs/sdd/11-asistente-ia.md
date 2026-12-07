# 11 · Asistente IA (opcional)

> **La IA propone; el usuario decide.** Nunca ejecuta SQL, nunca escribe en la base de datos y nunca envía datos sin
> consentimiento. Es una feature **opt-in** y **P1**; el producto funciona completo sin ella.

## Estado de la implementación
- Hecho: OpenRouter, preguntas sobre el esquema y SQL propuesto, vista previa de lo que se envía, círculo de
  contexto (estimación de ~4 caracteres por token), redacción de credenciales y clave en el llavero.
- Pendiente: streaming y botón «Detener», Anthropic, OpenAI y Ollama, planes de ejecución, historial persistente,
  reintentos y «Abrir en el editor».

## Objetivo
Ayudar a escribir, entender y optimizar SQL usando el contexto real del esquema, sin obligar a subir datos a la nube
ni atar al usuario a un proveedor.

## Proveedores
| Proveedor | Tipo | Notas |
|---|---|---|
| **OpenRouter** | HTTP compatible con Chat Completions | Prioritario; permite muchos modelos |
| **Anthropic** | Messages API | Streaming SSE |
| **OpenAI** | Chat Completions | — |
| **Ollama** | Local (`http://localhost:11434`) | Sin red externa; ideal para privacidad |

- Clave en el llavero (`ai.<provider>.apiKey`); la UI solo ve `hasApiKey`.
- `base_url` solo `https://` (salvo Ollama local).
- Modelo configurable; sin valores por defecto que salgan a la red sin configurar.

## Casos de uso
1. **NL→SQL**: «dame los pedidos de ayer con el nombre del cliente» → SQL con el dialecto y el esquema reales.
2. **Explicar**: qué hace una consulta, paso a paso, y qué devuelve cada parte.
3. **Optimizar**: a partir del plan real, proponer índices o reescrituras; mostrar el plan antes/después.
4. **Preguntas de esquema**: «¿dónde se guarda el pago?», «¿qué tablas tocan `customer_id`?».
5. **Borrador de migración**: a partir de un diff, proponer `up`/`down` y advertir del riesgo.
6. **Resumen de resultados**: describir un result set (sin enviar los datos si el usuario no lo permite).

## Contexto
```rust
pub struct PromptContext {
    pub engine: EngineKind,
    pub dialect: String,
    pub schema_summary: String,       // tablas, columnas, tipos, PK/FK
    pub selected_objects: Vec<ObjectRef>,
    pub current_sql: Option<String>,
    pub plan: Option<ExecutionPlan>,
    pub user_question: String,
    pub token_budget: usize,
}
```

- Se envía **lo mínimo**: nombres de tablas/columnas, tipos, claves y el SQL/plan actual.
- **No** se envían filas, valores, credenciales, cadenas de conexión ni PII por defecto.
- Si el usuario adjunta filas, se avisa y se redacta.
- El recorte por tokens se indica en el prompt; nunca se trunca en silencio.
- El usuario puede ver un resumen de lo que se enviará antes de enviarlo.

## Seguridad
- Opt-in explícito la primera vez; sin configurar, no hay llamadas.
- Redacción de secretos, cadenas de conexión, tokens y PII.
- La respuesta es una **sugerencia**: se muestra como diff/borrador; el usuario revisa y ejecuta.
- Nada de `tool calling` que ejecute SQL. Si en el futuro existe, será con confirmación por paso y allowlist.
- Logs sin prompts completos por defecto; el historial de chat se puede borrar.
- Proveedor local (Ollama) para quien no quiera salir a la red.

## UX
- Panel lateral `Ctrl/Cmd+I` con chat, contexto por chips (tabla, selección, consulta, plan), preview de tokens y
  botón «Detener».
- Las respuestas con SQL se muestran en un bloque con «Copiar», «Abrir en el editor» y «Comparar con la actual».
- Nunca se ejecuta al pulsar «Abrir en el editor»; el usuario ejecuta.
- Errores claros: clave inválida, cuota, modelo inexistente, timeout.

## Streaming y cancelación
- `dispatch_stream` con `Channel`; el usuario puede cancelar en cualquier momento.
- Timeout configurable; reintentos solo en errores transitorios (429/5xx) con backoff.
- El historial guarda el resultado final, no cada token.

## Testing
- Contract tests por proveedor contra un servidor HTTP falso; sin red.
- Tests de `PromptBuilder`: recorte, redacción, dialecto, formato.
- Tests de seguridad: nunca se envía `password`, `SecretRef`, cadena de conexión ni filas.
- Test de que una sugerencia nunca se ejecuta sola.
- Evaluación con un banco de preguntas y esquemas de prueba (precisión de NL→SQL, validez sintáctica).

## Privacidad y cumplimiento
- Sin telemetría.
- Consentimiento informado y revocable.
- Documentar qué se envía a cada proveedor y cómo borrarlo.
- Ollama local como opción por defecto para datos sensibles (recomendación, no imposición).

## Roadmap
- **0.5.0**: OpenRouter + Anthropic + OpenAI, NL→SQL, explicar, optimizar con plan, chat con contexto.
- **1.0**: Ollama, resumen de resultados con redacción, migraciones asistidas, evaluación continua.
