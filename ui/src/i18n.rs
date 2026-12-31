// SPDX-License-Identifier: GPL-3.0-or-later

//! Diccionarios de la interfaz (`es`/`en`) y señal global de idioma.
//!
//! La UI comparte un único idioma activo: al guardarla en Ajustes se actualiza en vivo
//! mediante [`set_language`]. `t` subscribe a esa señal, así que cualquier vista que lo
//! use dentro de una clausura reactiva se vuelve a pintar al cambiar el idioma.
//!
//! No se traducen datos técnicos (SQL, nombres de tablas, motores ni mensajes del motor).
//!
//! El diccionario es una única tabla `(clave, español, inglés)`: una clave no puede existir
//! en un idioma y faltar en el otro.

use std::collections::HashMap;
use std::sync::OnceLock;

use leptos::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Es,
    En,
}

impl Language {
    /// Código persistido por el backend. Cualquier valor desconocido cae en español,
    /// el idioma seguro por defecto.
    pub fn from_code(code: &str) -> Self {
        match code.trim().to_ascii_lowercase().as_str() {
            "en" | "en-us" | "en-gb" => Self::En,
            _ => Self::Es,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Es => "es",
            Self::En => "en",
        }
    }
}

thread_local! {
    // `ArcRwSignal` vive por conteo de referencias, fuera del árbol de dueños reactivos:
    // ninguna pantalla que la lea por primera vez puede liberarla al desmontarse
    // (antes, un `RwSignal` nacido dentro de una vista hacía pánico «disposed signal»).
    static LANGUAGE: ArcRwSignal<Language> = ArcRwSignal::new(Language::Es);
}

/// Idioma actual. Lee la señal global: dentro de una vista o un efecto la suscribe, así
/// que el texto pintado (también en canvas) se repinta al cambiar el idioma.
pub fn language() -> Language {
    LANGUAGE.with(|language| language.get())
}

/// Idioma actual sin suscribirse.
pub fn language_untracked() -> Language {
    LANGUAGE.with(|language| language.get_untracked())
}

/// Cambia el idioma de toda la UI en vivo.
pub fn set_language(code: &str) {
    let language = Language::from_code(code);
    LANGUAGE.with(|current| {
        if current.get_untracked() != language {
            current.set(language);
        }
    });
}

/// Texto de una clave en el idioma activo. Si la clave no existe se devuelve la propia
/// clave (visible en desarrollo, nunca vacía).
pub fn t(key: &'static str) -> &'static str {
    translate(language(), key)
}

/// Texto con marcadores `{name}` sustituidos. Los valores son datos, no claves.
pub fn tf(key: &'static str, values: &[(&str, &str)]) -> String {
    fill(t(key), values)
}

/// Sustituye marcadores `{name}` en un texto ya traducido.
pub fn fill(text: &str, values: &[(&str, &str)]) -> String {
    let mut text = text.to_owned();
    for (name, value) in values {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text
}

/// Cifra con decimales en el formato del idioma activo: coma en español, punto en inglés.
/// Recibe el texto ya formateado con punto (`format!("{:.1}")`).
pub fn decimal_separator(text: &str) -> String {
    match language() {
        Language::Es => text.replace('.', ","),
        Language::En => text.to_owned(),
    }
}

/// Traducción pura, sin estado global: base de los tests y del fallback.
pub fn translate(language: Language, key: &'static str) -> &'static str {
    match index().get(key) {
        Some((es, en)) => match language {
            Language::Es => es,
            Language::En => en,
        },
        None => key,
    }
}

fn index() -> &'static HashMap<&'static str, (&'static str, &'static str)> {
    static INDEX: OnceLock<HashMap<&'static str, (&'static str, &'static str)>> = OnceLock::new();
    INDEX.get_or_init(|| {
        DICTIONARY
            .iter()
            .map(|(key, es, en)| (*key, (*es, *en)))
            .collect()
    })
}

/// Diccionario `(clave, español, inglés)`.
#[rustfmt::skip]
const DICTIONARY: &[(&str, &str, &str)] = &[
    // Común
    ("error.position", "Posición: {text}", "Position: {text}"),
    ("error.detail", "Detalle: {text}", "Detail: {text}"),
    ("error.hint", "Pista: {text}", "Hint: {text}"),
    ("query.decode_failed", "No se pudo leer parte de la respuesta del motor ({kind}); el resultado puede estar incompleto: {cause}", "Part of the engine response could not be read ({kind}); the result may be incomplete: {cause}"),
    ("query.truncated", "Se muestran las primeras {count} filas: se alcanzó el límite.", "Showing the first {count} rows: limit reached."),
    ("query.truncated_action", "Cambiar el límite de filas", "Change the row limit"),
    ("query.rows_truncated", "{count}+ filas", "{count}+ rows"),
    ("query.zero_rows", "0 filas", "0 rows"),
    ("query.zero_rows_body", "La consulta es correcta, pero ninguna fila cumple las condiciones.", "The query succeeded, but no row matches the conditions."),
    ("query.copied_cell", "Celda copiada", "Cell copied"),
    ("query.copied_row", "Fila copiada", "Row copied"),
    ("query.confirm.range", "bytes {start}–{end}", "bytes {start}–{end}"),
    ("history.sql_pending_connection", "El SQL quedará pendiente en el editor hasta que abras una base de «{connection}».", "The SQL will wait in the editor until you open a database in “{connection}”."),
    ("data.leave.title", "Hay cambios sin aplicar", "There are unapplied changes"),
    ("data.leave.body", "Si sigues, se pierden los cambios que has hecho en la tabla y no se han aplicado.", "If you continue, the changes you made to the table and have not applied are lost."),
    ("data.leave.discard", "Descartar cambios", "Discard changes"),
    ("data.leave.keep", "Seguir editando", "Keep editing"),
    ("data.row.dirty_badge", "editada", "edited"),
    ("data.row.editing_badge", "editando", "editing"),
    ("common.dismiss", "Descartar aviso", "Dismiss"),
    ("map.reading_catalog", "Leyendo catálogo…", "Reading catalog…"),
    ("wizard.edit.engine", "Motor: {engine}", "Engine: {engine}"),
    ("wizard.field.file_placeholder", "/ruta/a/mi-base.db", "/path/to/my-database.db"),
    ("wizard.leave.title", "¿Cerrar sin guardar?", "Close without saving?"),
    ("wizard.leave.body", "Los datos de la conexión que has escrito no se han guardado y se perderán.", "The connection details you typed have not been saved and will be lost."),
    ("wizard.leave.discard", "Descartar", "Discard"),
    ("wizard.leave.keep", "Seguir editando", "Keep editing"),
    ("redis.hidden.field", "+{count} campo oculto", "+{count} hidden field"),
    ("redis.hidden.fields", "+{count} campos ocultos", "+{count} hidden fields"),
    ("redis.hidden.item", "+{count} elemento oculto", "+{count} hidden item"),
    ("redis.hidden.items", "+{count} elementos ocultos", "+{count} hidden items"),
    ("redis.hidden.member", "+{count} miembro oculto", "+{count} hidden member"),
    ("redis.hidden.members", "+{count} miembros ocultos", "+{count} hidden members"),
    ("redis.hidden.entry", "+{count} entrada oculta", "+{count} hidden entry"),
    ("redis.hidden.entries", "+{count} entradas ocultas", "+{count} hidden entries"),
    ("erd.row.selected", "seleccionada", "selected"),
    ("erd.row.related", "relacionada", "related"),
    ("sidebar.filter_scope", "El filtro solo busca en las conexiones ya cargadas. Sin cargar: {count}. Despliégalas para incluirlas.", "The filter only searches connections already loaded. Not loaded: {count}. Expand them to include them."),
    ("backup.destination_exists_hint", "No se sobrescribe un archivo existente: elige otra ruta de destino.", "Existing files are not overwritten: choose another destination path."),
    ("common.cancel", "Cancelar", "Cancel"),
    ("common.close", "Cerrar", "Close"),
    ("common.save", "Guardar", "Save"),
    ("common.retry", "Reintentar", "Retry"),
    ("common.refresh", "Actualizar", "Refresh"),
    ("common.refreshing", "Actualizando…", "Refreshing…"),
    ("common.loading", "Cargando…", "Loading…"),
    ("common.working", "Un momento…", "One moment…"),
    ("common.no_results", "Sin resultados", "No results"),
    ("common.saved", "Guardado", "Saved"),
    ("common.previous", "Anterior", "Previous"),
    ("common.next", "Siguiente", "Next"),
    ("common.undo", "Deshacer", "Undo"),
    ("common.copy", "Copiar", "Copy"),
    ("common.execute", "Ejecutar", "Run"),
    ("common.clear", "Limpiar", "Clear"),
    ("common.assistant", "Asistente IA", "AI assistant"),
    ("common.settings", "Configuración", "Settings"),
    ("common.profile", "Perfil", "Profile"),
    ("common.no_data", "Sin datos", "No data"),
    ("common.not_available", "No disponible", "Not available"),
    ("common.actions", "Acciones", "Actions"),
    ("common.theme", "Tema", "Theme"),
    ("common.dark", "Oscuro", "Dark"),
    ("common.light", "Claro", "Light"),
    ("common.system", "Sistema", "System"),
    ("common.spanish", "Español", "Español"),
    ("common.english", "English", "English"),
    ("common.comfortable", "Cómoda", "Comfortable"),
    ("common.compact", "Compacta", "Compact"),
    // Barra superior
    ("topbar.search_placeholder", "Buscar conexiones, bases, tablas y comandos…", "Search connections, databases, tables and commands…"),
    ("topbar.search_aria", "Abrir la paleta de comandos: buscar conexiones, bases, tablas y acciones", "Open the command palette: search connections, databases, tables and actions"),
    ("topbar.notices", "Avisos", "Notices"),
    ("topbar.no_notices", "Todo responde.", "Everything responds."),
    ("topbar.no_unread", "No hay avisos nuevos.", "No new notices."),
    ("topbar.mark_all_read", "Marcar todo leído", "Mark all read"),
    ("topbar.history", "Historial de consultas", "Query history"),
    ("topbar.health", "Salud del motor", "Engine health"),
    ("topbar.optimize", "Optimizar base de datos", "Optimize database"),
    ("topbar.assistant", "Asistente IA", "AI assistant"),
    ("topbar.settings", "Configuración", "Settings"),
    ("topbar.profile", "Tu perfil", "Your profile"),
    ("topbar.edit_profile", "Editar perfil", "Edit profile"),
    ("topbar.assistant_settings", "Asistente IA", "AI assistant"),
    ("topbar.sidebar_hide", "Ocultar servidores", "Hide servers"),
    ("topbar.sidebar_show", "Mostrar servidores", "Show servers"),
    // Columna izquierda y mapa
    ("sidebar.navigation", "Navegación", "Navigation"),
    ("sidebar.home", "Inicio", "Home"),
    ("sidebar.connections", "Conexiones", "Connections"),
    ("sidebar.new_connection", "Nueva conexión", "New connection"),
    ("sidebar.filter_label", "Filtrar conexiones y tablas", "Filter connections and tables"),
    ("sidebar.filter_placeholder", "Filtrar conexiones y tablas", "Filter connections and tables"),
    ("sidebar.empty_title", "Nada que mostrar", "Nothing to show"),
    ("sidebar.empty_text", "Crea una conexión para verla aquí.", "Create a connection to see it here."),
    ("sidebar.expand", "Expandir o contraer", "Expand or collapse"),
    ("sidebar.read_only", "Solo lectura", "Read only"),
    ("sidebar.favorite_add", "Marcar como favorito", "Mark as favorite"),
    ("sidebar.favorite_remove", "Quitar de favoritos", "Remove from favorites"),
    ("sidebar.edit", "Editar conexión", "Edit connection"),
    ("sidebar.duplicate", "Duplicar conexión", "Duplicate connection"),
    ("sidebar.backup", "Copias de seguridad", "Backups"),
    ("sidebar.delete", "Borrar conexión", "Delete connection"),
    ("sidebar.delete_action", "Borrar", "Delete"),
    ("sidebar.delete_confirm", "¿Borrar «{name}»? Se eliminarán sus credenciales y su desbloqueo de sesión. Esta acción no se puede deshacer.", "Delete \"{name}\"? Its credentials and session unlock will be removed. This action cannot be undone."),
    ("sidebar.duplicate_name", "Copia de {name}", "Copy of {name}"),
    ("map.canvas_aria", "Mapa de servidores y bases de datos", "Map of servers and databases"),
    ("map.empty_title", "Tu mapa de datos", "Your data map"),
    ("map.empty_lead", "Crea una conexión para ver tus bases aquí.", "Create a connection to see your databases here."),
    ("map.first_connection", "Crear mi primera conexión", "Create my first connection"),
    // Paleta de comandos
    ("palette.title", "Paleta de comandos", "Command palette"),
    ("palette.placeholder", "Escribe un comando, conexión, base o tabla…", "Type a command, connection, database or table…"),
    ("palette.actions", "Acciones", "Actions"),
    ("palette.results", "Resultados", "Results"),
    ("palette.empty", "Sin coincidencias. Prueba con otro nombre o sinónimo.", "No matches. Try another name or synonym."),
    ("palette.hint", "↑↓ para moverte · Intro para ejecutar · Esc para cerrar", "↑↓ to move · Enter to run · Esc to close"),
    ("palette.close", "Cerrar la paleta", "Close the palette"),
    ("action.new_connection", "Nueva conexión", "New connection"),
    ("action.new_connection_detail", "Crear una conexión nueva", "Create a new connection"),
    ("action.home", "Ir a Inicio", "Go to Home"),
    ("action.home_detail", "Volver al mapa de datos", "Back to the data map"),
    ("action.health", "Abrir salud del motor", "Open engine health"),
    ("action.health_detail", "Estado, métricas y consultas del motor", "Engine status, metrics and queries"),
    ("action.optimize", "Optimizar base de datos", "Optimize database"),
    ("action.optimize_detail", "Analizar índices y consultas", "Analyze indexes and queries"),
    ("action.history", "Abrir historial", "Open history"),
    ("action.history_detail", "Historial, guardadas y auditoría", "History, saved queries and audit"),
    ("action.backup", "Copias de seguridad", "Backups"),
    ("action.backup_detail", "Copias y restauración de la base abierta", "Backups and restore for the open database"),
    ("action.settings", "Abrir ajustes", "Open settings"),
    ("action.settings_detail", "Preferencias, perfil e IA", "Preferences, profile and AI"),
    ("action.assistant", "Abrir asistente IA", "Open AI assistant"),
    ("action.assistant_detail", "Mostrar u ocultar el asistente", "Show or hide the assistant"),
    ("action.theme_dark", "Tema oscuro", "Dark theme"),
    ("action.theme_dark_detail", "Apariencia oscura", "Dark appearance"),
    ("action.theme_light", "Tema claro", "Light theme"),
    ("action.theme_light_detail", "Apariencia clara", "Light appearance"),
    ("action.theme_system", "Tema del sistema", "System theme"),
    ("action.theme_system_detail", "Seguir al sistema", "Follow the system"),
    ("action.run_query", "Ejecutar consulta", "Run query"),
    ("action.run_query_detail", "Ejecutar el SQL del editor", "Run the editor SQL"),
    // Ajustes
    ("settings.title", "Configuración", "Settings"),
    ("settings.tab.general", "General", "General"),
    ("settings.tab.editor", "Editor", "Editor"),
    ("settings.tab.profile", "Perfil", "Profile"),
    ("settings.tab.assistant", "Asistente IA", "AI assistant"),
    ("settings.close", "Cerrar configuración", "Close settings"),
    ("settings.save_preferences", "Guardar preferencias", "Save preferences"),
    ("settings.saved_preferences", "Preferencias guardadas", "Preferences saved"),
    ("settings.appearance", "Apariencia", "Appearance"),
    ("settings.theme", "Tema", "Theme"),
    ("settings.theme.hint", "El tema del sistema sigue la preferencia del sistema operativo.", "The system theme follows the operating system preference."),
    ("settings.reduce_motion", "Reducir movimiento", "Reduce motion"),
    ("settings.reduce_motion.hint", "Desactiva animaciones y transiciones siempre que sea posible.", "Disables animations and transitions wherever possible."),
    ("settings.density", "Densidad", "Density"),
    ("settings.density.hint", "La densidad compacta reduce los espacios sin tocar las tablas virtualizadas.", "Compact density reduces spacing without touching virtualized tables."),
    ("settings.language", "Idioma", "Language"),
    ("settings.language.hint", "Se aplica en vivo. Los datos técnicos no se traducen.", "Applied live. Technical data is never translated."),
    ("settings.editor.font_size", "Tamaño de fuente del editor", "Editor font size"),
    ("settings.editor.font_size_hint", "Entre 12 y 24 px. Se aplica al editor SQL y al grid.", "Between 12 and 24 px. Applied to the SQL editor and grid."),
    ("settings.editor.row_limit", "Límite de filas", "Row limit"),
    ("settings.editor.row_limit_hint", "Entre 100 y 100000 filas por consulta.", "Between 100 and 100000 rows per query."),
    ("settings.editor.timeout", "Timeout de sentencia (ms)", "Statement timeout (ms)"),
    ("settings.editor.timeout_hint", "0 significa sin timeout. 30000 equivale a 30 s.", "0 means no timeout. 30000 equals 30 s."),
    ("settings.editor.seconds", "≈ {seconds} s", "≈ {seconds} s"),
    ("settings.error.font", "El tamaño debe estar entre 12 y 24 px.", "Font size must be between 12 and 24 px."),
    ("settings.error.row_limit", "El límite debe estar entre 100 y 100000.", "Row limit must be between 100 and 100000."),
    ("settings.error.timeout", "El timeout debe ser 0 o un entero no negativo en milisegundos.", "Timeout must be 0 or a non-negative integer in milliseconds."),
    ("settings.error.number", "Escribe un número entero.", "Enter a whole number."),
    ("settings.profile.name", "Nombre", "Name"),
    ("settings.profile.email", "Correo (Gravatar)", "Email (Gravatar)"),
    ("settings.profile.avatar_hint", "El correo es opcional. Solo si lo rellenas se pide tu foto a Gravatar, enviando un hash del correo.", "Email is optional. Only if you fill it in is your Gravatar photo requested, sending a hash of the email."),
    ("settings.profile.save", "Guardar perfil", "Save profile"),
    ("settings.profile.saved", "Perfil guardado", "Profile saved"),
    ("settings.assistant.hint", "Opcional. Al preguntar se envían a OpenRouter tu mensaje y los nombres, tipos y claves de las tablas abiertas; nunca filas ni contraseñas de conexión. OpenRouter lo reenvía al proveedor del modelo y puede cobrarte.", "Optional. When you ask, your message and the names, types and keys of open tables are sent to OpenRouter; never rows or connection passwords. OpenRouter forwards it to the model provider and may charge you."),
    ("settings.assistant.api_key", "Clave de API de OpenRouter", "OpenRouter API key"),
    ("settings.assistant.api_key_saved", "Guardada en el llavero", "Saved in the keychain"),
    ("settings.assistant.load_models", "Cargar modelos", "Load models"),
    ("settings.assistant.load_hint", "Pulsa «Cargar modelos» para elegir de la lista.", "Press \"Load models\" to pick one from the list."),
    ("settings.assistant.choose_model", "Elige un modelo", "Choose a model"),
    ("settings.assistant.forget_key", "Quitar clave", "Remove key"),
    ("settings.assistant.model", "Modelo", "Model"),
    ("settings.assistant.filter_models", "Filtrar modelos", "Filter models"),
    ("settings.assistant.models", "Modelos", "Models"),
    ("settings.assistant.save", "Guardar asistente", "Save assistant"),
    ("settings.assistant.saved", "Asistente guardado", "Assistant saved"),
    ("settings.assistant.key_removed", "Clave borrada del llavero", "Key removed from the keychain"),
    ("settings.onboarding", "Asistente de inicio", "Getting started"),
    ("settings.onboarding.hint", "Vuelve a mostrar los primeros pasos para configurar perfil, apariencia, IA y la primera conexión.", "Show the first steps again to set up your profile, appearance, AI and first connection."),
    ("settings.onboarding.reset", "Volver a mostrar el asistente", "Show the assistant again"),
    // Asistente de primera ejecución (F-13.1)
    ("onboarding.title", "Primeros pasos", "Getting started"),
    ("onboarding.close", "Cerrar el asistente", "Close the assistant"),
    ("onboarding.steps_aria", "Pasos del asistente", "Assistant steps"),
    ("onboarding.progress", "Paso {current} de {total}", "Step {current} of {total}"),
    ("onboarding.step.profile", "Perfil", "Profile"),
    ("onboarding.step.appearance", "Apariencia", "Appearance"),
    ("onboarding.step.ai", "IA opcional", "Optional AI"),
    ("onboarding.step.connection", "Primera conexión", "First connection"),
    ("onboarding.step.summary", "Resumen", "Summary"),
    ("onboarding.profile.lead", "Cuéntanos cómo quieres que te llamemos. Solo el nombre es obligatorio.", "Tell us what to call you. Only the name is required."),
    ("onboarding.profile.name", "Nombre", "Name"),
    ("onboarding.profile.name_hint", "Se usa en tu perfil local; nunca sale de este equipo.", "Used in your local profile; it never leaves this device."),
    ("onboarding.profile.email", "Correo (opcional)", "Email (optional)"),
    ("onboarding.profile.email_hint", "Si lo rellenas, se usa para tu avatar de Gravatar. Puedes dejarlo vacío.", "If filled in, it is used for your Gravatar avatar. You can leave it empty."),
    ("onboarding.appearance.lead", "Elige cómo se ve Arka DB. Se aplica en vivo y puedes cambiarlo después en Ajustes.", "Choose how Arka DB looks. It applies live and you can change it later in Settings."),
    ("onboarding.appearance.preview", "Vista previa", "Preview"),
    ("onboarding.appearance.preview_hint", "Los cambios de tema, densidad e idioma se aplican al instante.", "Theme, density and language changes apply instantly."),
    ("onboarding.ai.lead", "La IA es opcional. Si no la configuras ahora, puedes hacerlo más tarde en Ajustes › Asistente IA.", "AI is optional. If you skip it now, you can set it up later in Settings › AI assistant."),
    ("onboarding.ai.skip", "Saltar IA", "Skip AI"),
    ("onboarding.ai.hint", "Sin clave guardada no se hace ninguna llamada de red. La IA nunca ejecuta SQL por su cuenta.", "With no saved key no network call is made. AI never runs SQL on its own."),
    ("onboarding.connection.lead", "Puedes crear tu primera conexión ahora o dejarlo para después desde la columna izquierda.", "You can create your first connection now or leave it for later from the left column."),
    ("onboarding.connection.hint", "Se abrirá el asistente de conexión. Necesitarás el host, el usuario y la contraseña; todo se guarda en el llavero del sistema.", "The connection wizard will open. You will need the host, user and password; everything is stored in the system keychain."),
    ("onboarding.connection.create", "Crear conexión", "Create connection"),
    ("onboarding.connection.skip", "Saltar por ahora", "Skip for now"),
    ("onboarding.summary.lead", "Revisa lo que has elegido. Podrás cambiarlo en cualquier momento desde Ajustes.", "Review your choices. You can change them at any time from Settings."),
    ("onboarding.summary.profile", "Perfil", "Profile"),
    ("onboarding.summary.appearance", "Apariencia", "Appearance"),
    ("onboarding.summary.ai", "IA", "AI"),
    ("onboarding.summary.connection", "Conexión", "Connection"),
    ("onboarding.summary.ai_configured", "Configurada", "Configured"),
    ("onboarding.summary.ai_skipped", "Omitida", "Skipped"),
    ("onboarding.summary.ai_none", "Sin configurar", "Not configured"),
    ("onboarding.summary.connection_created", "Se abrirá el asistente de conexión", "The connection wizard will open"),
    ("onboarding.summary.connection_skipped", "Puedes crearla más tarde", "You can create it later"),
    ("onboarding.summary.connection_none", "Puedes crearla más tarde", "You can create it later"),
    ("onboarding.skip_all", "Saltar todo", "Skip all"),
    ("onboarding.start", "Empezar", "Start"),
    ("onboarding.close_anyway", "Cerrar de todos modos", "Close anyway"),
    ("onboarding.error.name", "Escribe tu nombre para continuar.", "Enter your name to continue."),
    ("onboarding.error.save", "No se pudieron guardar los ajustes: {message}", "Settings could not be saved: {message}"),
    // Salud
    ("health.title", "Salud", "Health"),
    ("health.sections", "Secciones de salud", "Health sections"),
    ("health.summary", "Resumen", "Summary"),
    ("health.queries", "Consultas", "Queries"),
    ("health.loading", "Leyendo el estado del motor…", "Reading engine status…"),
    ("health.waiting", "Esperando la primera lectura…", "Waiting for the first reading…"),
    ("health.loading_queries", "Cargando consultas…", "Loading queries…"),
    ("health.no_queries", "Sin consultas en esta ventana.", "No queries in this window."),
    ("health.no_query_data", "Sin datos de consultas.", "No query data."),
    ("health.close", "Cerrar salud", "Close health"),
    ("health.unavailable", "No disponible", "Not available"),
    ("health.unavailable_hint", "Habilita el rol de monitorización o revisa la conexión e inténtalo de nuevo.", "Enable the monitoring role or check the connection and try again."),
    // Optimizar
    ("advisor.title", "Optimizar", "Optimize"),
    ("advisor.refresh", "Refrescar", "Refresh"),
    ("advisor.retry", "Reintentar", "Retry"),
    ("advisor.error", "No se pudo generar el informe", "Could not generate the report"),
    ("advisor.loading", "Analizando la base de datos…", "Analyzing the database…"),
    ("advisor.empty", "Sin informe todavía.", "No report yet."),
    ("advisor.close", "Cerrar optimización", "Close optimization"),
    // Historial
    ("history.title", "Historial", "History"),
    ("history.tabs_aria", "Historial, consultas guardadas y auditoría", "History, saved queries and audit"),
    ("history.tab.history", "Historial", "History"),
    ("history.tab.saved", "Guardadas", "Saved"),
    ("history.tab.audit", "Auditoría", "Audit"),
    ("history.close", "Cerrar historial", "Close history"),
    ("history.loading", "Cargando historial…", "Loading history…"),
    ("history.no_data", "Sin datos del historial.", "No history data."),
    ("history.unavailable", "Historial no disponible", "History unavailable"),
    ("history.empty", "Aún no hay consultas registradas. Ejecuta una consulta para verla aquí.", "No queries recorded yet. Run a query to see it here."),
    ("history.filter_empty", "Ninguna entrada de esta página coincide con el filtro.", "No entry on this page matches the filter."),
    ("history.all_connections", "Todas las conexiones", "All connections"),
    ("history.filter_placeholder", "SQL, conexión, estado o tipo…", "SQL, connection, status or type…"),
    ("history.filter_page", "Filtrar esta página", "Filter this page"),
    ("history.filter", "Filtrar", "Filter"),
    ("history.saved_filter_placeholder", "Nombre, carpeta, conexión, SQL o etiqueta…", "Name, folder, connection, SQL or tag…"),
    ("history.audit_filter_placeholder", "Acción, riesgo, resultado, conexión…", "Action, risk, outcome, connection…"),
    ("history.clear_confirm", "¿Limpiar el historial {scope}? No se puede deshacer.", "Clear history {scope}? This cannot be undone."),
    ("history.scope_connection", "de «{name}»", "of \"{name}\""),
    ("history.scope_all", "completo", "completely"),
    ("history.clearing", "Limpiando…", "Clearing…"),
    ("history.clear_yes", "Sí, limpiar", "Yes, clear"),
    // Consulta
    ("query.title", "Consulta SQL", "SQL query"),
    ("query.panel_aria", "Editor SQL y resultados", "SQL editor and results"),
    ("query.execute", "Ejecutar", "Run"),
    ("query.execute_selection", "Ejecutar selección", "Run selection"),
    ("query.cancel", "Cancelar", "Cancel"),
    ("query.clear", "Limpiar", "Clear"),
    ("query.clear_results", "Limpiar resultados", "Clear results"),
    ("query.empty", "Escribe una consulta y pulsa Ejecutar.", "Write a query and press Run."),
    ("query.no_rows", "Sentencia ejecutada sin filas.", "Statement ran without rows."),
    ("query.confirm_typed", "Escribe el nombre exacto de «{name}» para confirmar.", "Type the exact name of \"{name}\" to confirm."),
    ("query.hint", "Ctrl/Cmd + Intro ejecuta · Ctrl/Cmd + Mayús + Intro todo · Esc cancela", "Ctrl/Cmd + Enter runs · Ctrl/Cmd + Shift + Enter runs all · Esc cancels"),
    ("query.continue_on_error", "Seguir si falla", "Continue on error"),
    ("query.unlock_write", "Desbloquear escritura", "Unlock writing"),
    ("query.unlock", "Desbloquear", "Unlock"),
    ("query.unlock_prompt", "Escribe el nombre exacto de «{name}» para habilitar escrituras en esta sesión.", "Type the exact name of \"{name}\" to enable writing in this session."),
    ("query.unlocked", "Escritura desbloqueada solo en esta sesión", "Writing unlocked for this session only"),
    ("query.placement.group", "Ubicación del panel de consulta", "Query panel placement"),
    ("query.placement.right", "Acoplar a la derecha", "Dock to the right"),
    ("query.placement.top", "Acoplar arriba", "Dock to the top"),
    ("query.placement.center", "Maximizar en el centro", "Maximize in the center"),
    ("query.placement.window", "Abrir en ventana", "Open in a window"),
    ("query.hide", "Ocultar consulta", "Hide query"),
    ("query.show", "Mostrar consulta", "Show query"),
    ("detached.missing", "La ventana de consulta necesita una conexión y una base de datos.", "The query window needs a connection and a database."),
    ("detached.unknown_connection", "La conexión «{name}» no existe o ya no está disponible.", "The connection \"{name}\" does not exist or is no longer available."),
    ("detached.unknown_database", "La base de datos «{name}» no existe en esta conexión.", "The database \"{name}\" does not exist on this connection."),
    ("detached.browser", "Las ventanas de consulta solo funcionan dentro de la app Tauri.", "Query windows only work inside the Tauri app."),
    ("detached.close", "Cerrar ventana", "Close window"),
    // Inicio: pie de la app, carta celeste y estados
    ("app.engine.checking", "Comprobando", "Checking"),
    ("app.engine.ready", "Motor conectado", "Engine connected"),
    ("app.engine.browser", "Navegador", "Browser"),
    ("app.engine.error", "Sin motor", "No engine"),
    ("app.engine.connecting", "Conectando con el motor…", "Connecting to the engine…"),
    ("app.engine.ready_text", "{app} {version} · contrato {contract}", "{app} {version} · contract {contract}"),
    ("app.engine.browser_text", "Vista de navegador · sin motor Tauri", "Browser preview · no Tauri engine"),
    ("app.engine.error_text", "Motor sin respuesta · {message}", "Engine not responding · {message}"),
    ("app.build", "{version} · En desarrollo", "{version} · In development"),
    ("map.status.checking", "Comprobando", "Checking"),
    ("map.status.online", "En línea", "Online"),
    ("map.status.error", "Con error", "With errors"),
    ("map.status.offline", "Sin conexión", "Offline"),
    ("map.meta.read_only", "solo lectura", "read only"),
    ("map.count.base_one", "1 base", "1 database"),
    ("map.count.base_many", "{count} bases", "{count} databases"),
    ("map.count.table_one", "1 tabla", "1 table"),
    ("map.count.table_many", "{count} tablas", "{count} tables"),
    ("map.count.view_one", "1 vista", "1 view"),
    ("map.count.view_many", "{count} vistas", "{count} views"),
    ("map.describe.cluster", "Servidor {name}, {code}, {engine}, {status}, {bases}, {meta}", "Server {name}, {code}, {engine}, {status}, {bases}, {meta}"),
    ("map.describe.star", "{name}, {code}, en {server} ({status}), {tables} y {views}, magnitud {magnitude}{failed}. Intro para entrar", "{name}, {code}, on {server} ({status}), {tables} and {views}, magnitude {magnitude}{failed}. Enter to open"),
    ("map.describe.failed", ", con error", ", with errors"),
    ("server_status.label.online", "En línea", "Online"),
    ("server_status.label.connecting", "Conectando", "Connecting"),
    ("server_status.label.querying", "Consultando", "Querying"),
    ("server_status.label.idle", "Inactivo", "Idle"),
    ("server_status.label.slow", "Lenta", "Slow"),
    ("server_status.label.read_only", "Solo lectura", "Read only"),
    ("server_status.label.error", "Con error", "With errors"),
    ("server_status.label.offline", "Sin conexión", "Offline"),
    ("server_status.label.disabled", "Deshabilitado", "Disabled"),
    ("server_status.description.online", "Responde y acepta consultas", "Responds and accepts queries"),
    ("server_status.description.connecting", "Estableciendo la conexión", "Establishing the connection"),
    ("server_status.description.querying", "Hay una consulta en curso", "A query is running"),
    ("server_status.description.idle", "Conectado, sin actividad reciente", "Connected, no recent activity"),
    ("server_status.description.slow", "La latencia supera el umbral", "Latency is above the threshold"),
    ("server_status.description.read_only", "Las escrituras están bloqueadas", "Writes are blocked"),
    ("server_status.description.error", "La última operación falló", "The last operation failed"),
    ("server_status.description.offline", "No se puede alcanzar el servidor", "The server cannot be reached"),
    ("server_status.description.disabled", "La conexión está pausada", "The connection is paused"),
    // Inicio: carta celeste (lienzo, leyenda y anuncios) y separadores
    ("map.keys_help", "Flechas: astro más cercano. Tabulador: siguiente servidor. Intro: entrar en la base. Más y menos: zoom. Cero: ajustar. Escape: quitar el foco.", "Arrows: nearest star. Tab: next server. Enter: open the database. Plus and minus: zoom. Zero: fit. Escape: clear focus."),
    ("map.legend.mag0", "≥ 200 obj", "≥ 200 obj"),
    ("map.legend.mag1", "≥ 80 obj", "≥ 80 obj"),
    ("map.legend.mag2", "≥ 30 obj", "≥ 30 obj"),
    ("map.legend.mag3", "≥ 10 obj", "≥ 10 obj"),
    ("map.legend.mag4", "≥ 3 obj", "≥ 3 obj"),
    ("map.legend.mag5", "< 3 obj", "< 3 obj"),
    ("map.tip.size_unknown", "tamaño sin leer", "size not read"),
    ("map.tip.detail", "{server} · {code} · {objects} obj ({tables} tablas, {views} vistas) · {size}", "{server} · {code} · {objects} obj ({tables} tables, {views} views) · {size}"),
    ("map.live.no_more", "No hay más bases en esa dirección", "No more databases in that direction"),
    ("map.live.retrying", "Reintentando la conexión", "Retrying the connection"),
    ("map.live.no_active", "Ninguna base activa: usa las flechas o el tabulador", "No active database: use the arrows or Tab"),
    ("map.live.no_focus", "Sin foco", "No focus"),
    ("map.live.retrying_name", "Reintentando {name}", "Retrying {name}"),
    ("map.sky_label", "Cielo de servidores: {servers} servidores y {bases} bases. {keys}", "Server sky: {servers} servers and {bases} databases. {keys}"),
    ("map.summary", "{servers} servidores · {bases} bases", "{servers} servers · {bases} databases"),
    ("map.summary.down", " · {down} sin conexión", " · {down} offline"),
    ("map.roledescription", "carta de servidores", "server chart"),
    ("map.fault.group", "{name}: sin conexión", "{name}: offline"),
    ("map.fault.retry_aria", "Reintentar la conexión con {name}", "Retry the connection to {name}"),
    ("map.toolbar", "Vista del cielo", "Sky view"),
    ("map.fit_aria", "Ajustar el cielo a la ventana", "Fit the sky to the window"),
    ("map.fit", "Ajustar", "Fit"),
    ("map.zoom_out", "Alejar", "Zoom out"),
    ("map.zoom_level", "Nivel de zoom", "Zoom level"),
    ("map.zoom_in", "Acercar", "Zoom in"),
    ("map.legend", "Leyenda", "Legend"),
    ("map.legend.magnitude", "Magnitud · objetos", "Magnitude · objects"),
    ("map.legend.online", "En línea", "Online"),
    ("map.legend.offline", "Sin conexión · niebla", "Offline · fog"),
    ("map.legend.error", "Base con error", "Database with errors"),
    ("map.keys_short", "↑↓←→ astro · Tab servidor · Intro entrar · 0 ajustar", "↑↓←→ star · Tab server · Enter open · 0 fit"),
    ("resize.panel", "Redimensionar el panel", "Resize the panel"),
    ("resize.hint", "Arrastra o usa las flechas para cambiar el tamaño · doble clic para restablecer", "Drag or use the arrows to resize · double-click to reset"),
    ("resize.query", "Redimensionar el panel de consulta", "Resize the query panel"),
    ("resize.sidebar", "Redimensionar la columna de servidores", "Resize the server column"),
    // Árbol y barra superior
    ("tree.databases", "Bases de datos", "Databases"),
    ("tree.tables", "Tablas", "Tables"),
    ("tree.views", "Vistas", "Views"),
    ("tree.loading_schema", "Cargando esquema", "Loading schema"),
    ("tree.size_title", "{size} · {percent} % del mayor de la carpeta", "{size} · {percent} % of the largest in the folder"),
    ("topbar.hit.connection", "Conexión", "Connection"),
    ("topbar.no_response", "Sin respuesta", "No response"),
    ("topbar.needs_db", "{action} · abre una base", "{action} · open a database"),
    ("topbar.needs_db_aria", "{action} · abre una base para usarla", "{action} · open a database to use it"),
    ("topbar.back_to_notices", "Avisos", "Notices"),
    ("topbar.open_connection", "Abrir conexión", "Open connection"),
    ("topbar.mark_read", "Marcar leído", "Mark read"),
    // Esquema: cabecera
    ("schema.back_to_map", "Mapa", "Map"),
    ("schema.crumbs", "Ruta", "Path"),
    ("schema.tabs", "Vistas de la base", "Database views"),
    ("schema.tab.schema", "Esquema", "Schema"),
    ("schema.tab.data", "Datos", "Data"),
    ("schema.ddl_aria", "Ver el DDL de la tabla seleccionada", "View the DDL of the selected table"),
    ("schema.refresh_catalog", "Actualizar catálogo", "Refresh catalog"),
    ("schema.compare_aria", "Comparar dos esquemas", "Compare two schemas"),
    ("schema.compare", "Comparar", "Compare"),
    ("schema.collapse_title", "Volver a la vista normal", "Back to the normal view"),
    ("schema.expand_title", "Ver el esquema en grande", "View the schema enlarged"),
    ("schema.collapse", "Reducir", "Collapse"),
    ("schema.expand", "Ampliar", "Expand"),
    ("schema.loading", "Leyendo esquema…", "Reading schema…"),
    ("schema.empty", "Esta base no tiene tablas.", "This database has no tables."),
    // Esquema: frescura
    ("schema.fresh.now", "Actualizado ahora", "Updated just now"),
    ("schema.fresh.seconds", "Actualizado hace {value} s", "Updated {value} s ago"),
    ("schema.fresh.minutes", "Actualizado hace {value} min", "Updated {value} min ago"),
    ("schema.fresh.hours", "Actualizado hace {value} h", "Updated {value} h ago"),
    ("schema.fresh.days", "Actualizado hace {value} d", "Updated {value} d ago"),
    // Esquema: placa estelar (ERD)
    ("erd.legend.col40", "≥ 40 col", "≥ 40 col"),
    ("erd.legend.col24", "≥ 24 col", "≥ 24 col"),
    ("erd.legend.col14", "≥ 14 col", "≥ 14 col"),
    ("erd.legend.col8", "≥ 8 col", "≥ 8 col"),
    ("erd.legend.col4", "≥ 4 col", "≥ 4 col"),
    ("erd.legend.col_less4", "< 4 col", "< 4 col"),
    ("erd.legend.title_size", "Magnitud · tamaño", "Magnitude · size"),
    ("erd.legend.title_columns", "Magnitud · columnas", "Magnitude · columns"),
    ("erd.columns_short", "{count} col", "{count} col"),
    ("erd.layout.chart", "Carta", "Chart"),
    ("erd.layout.grid", "Rejilla", "Grid"),
    ("erd.layout.radial", "Radial", "Radial"),
    ("erd.kind.all", "Tablas y vistas", "Tables and views"),
    ("erd.index_title", "Tablas · vistas", "Tables · views"),
    ("erd.kind.tables", "Solo tablas", "Tables only"),
    ("erd.kind.views", "Solo vistas", "Views only"),
    ("erd.describe.view", "vista", "view"),
    ("erd.describe.table", "tabla", "table"),
    ("erd.describe.selected", ", seleccionada", ", selected"),
    ("erd.describe.related", ", relacionada", ", related"),
    ("erd.relations.none", "sin relaciones", "no relations"),
    ("erd.relations.one", "1 relación", "1 relation"),
    ("erd.relations.many", "{count} relaciones", "{count} relations"),
    ("erd.describe", "{name}, {kind}{state}, magnitud {magnitude}, {volume}, {relations}", "{name}, {kind}{state}, magnitude {magnitude}, {volume}, {relations}"),
    ("erd.keys_help", "Flechas: moverse entre tablas. Intro o Espacio: seleccionar; Intro sobre la seleccionada abre sus datos. Corchetes: saltar entre relacionadas. Más y menos: zoom. Mayúsculas y flechas: desplazar. Cero: ajustar. Escape: limpiar la selección.", "Arrows: move between tables. Enter or Space: select; Enter on the selected table opens its data. Brackets: jump between related tables. Plus and minus: zoom. Shift and arrows: pan. Zero: fit. Escape: clear the selection."),
    ("erd.live.selected", "Seleccionada: {summary}", "Selected: {summary}"),
    ("erd.live.no_selection", "Sin selección", "No selection"),
    ("erd.row.view_suffix", ", vista", ", view"),
    ("erd.tip.detail", "m{magnitude} · {volume} · {relations} rel.", "m{magnitude} · {volume} · {relations} rel."),
    ("erd.live.no_more", "No hay más tablas en esa dirección", "No more tables in that direction"),
    ("erd.live.no_active", "Ninguna tabla activa: usa las flechas", "No active table: use the arrows"),
    ("erd.live.no_related", "La selección no tiene relacionadas", "The selection has no related tables"),
    ("erd.summary", "{tables} tablas · {relations} relaciones", "{tables} tables · {relations} relations"),
    ("erd.summary.selected", "{summary} · {tables} tablas", "{summary} · {tables} tables"),
    ("erd.sky_label", "Carta del esquema {database}: {tables} tablas. {keys}", "Schema chart {database}: {tables} tables. {keys}"),
    ("erd.list_label", "Tablas de {database}", "Tables of {database}"),
    ("erd.index_aria", "Tablas del esquema", "Schema tables"),
    ("erd.search", "Buscar tabla", "Search table"),
    ("erd.empty_filter", "Ninguna tabla con este filtro.", "No table matches this filter."),
    ("erd.empty_search", "Ninguna tabla coincide con «{search}».", "No table matches \"{search}\"."),
    ("erd.stage", "Carta del esquema", "Schema chart"),
    ("erd.toolbar", "Herramientas del esquema", "Schema tools"),
    ("erd.zoom_group", "Zoom", "Zoom"),
    ("erd.fit_aria", "Ajustar la carta a la ventana", "Fit the chart to the window"),
    ("erd.layout", "Disposición", "Layout"),
    ("erd.kind_filter", "Filtrar por tipo", "Filter by kind"),
    ("erd.isolate_aria", "Aislar la selección y sus relacionadas", "Isolate the selection and its related tables"),
    ("erd.isolate_title", "Mostrar solo la selección y sus relacionadas", "Show only the selection and its related tables"),
    ("erd.isolate", "Aislar", "Isolate"),
    ("erd.legend_aria", "Leyenda de magnitudes", "Magnitude legend"),
    ("erd.export_aria", "Exportar el ERD", "Export the ERD"),
    ("erd.export", "Exportar", "Export"),
    ("erd.export_format", "Formato del ERD", "ERD format"),
    ("erd.export.png_hint", "placa tal como se ve", "plate as shown"),
    ("erd.export.svg_hint", "fichas con columnas", "cards with columns"),
    ("erd.roledescription", "carta del esquema", "schema chart"),
    ("erd.legend.selected", "Seleccionada", "Selected"),
    ("erd.legend.related", "Relacionada", "Related"),
    ("erd.legend.rest", "Resto", "Rest"),
    ("erd.legend.view", "Vista", "View"),
    ("erd.legend.cardinality", "Cardinalidad en las líneas: ", "Cardinality on the lines: "),
    ("erd.keys_short", "↑↓←→ mover · Intro seleccionar · [ ] relacionadas · Esc limpiar", "↑↓←→ move · Enter select · [ ] related · Esc clear"),
    ("erd.card.more_columns", "+{count} columnas", "+{count} columns"),
    // Esquema: DDL
    ("ddl.issue.ddl_unsupported", "El catálogo no guarda la definición de la vista, así que no hay DDL que mostrar. Abre su definición en el editor o consulta la vista en la base de datos.", "The catalog does not store the view definition, so there is no DDL to show. Open its definition in the editor or query the view in the database."),
    ("ddl.issue.dialect_unsupported", "Este motor todavía no tiene generador de DDL. Puedes consultar su esquema, pero no pedirle el CREATE TABLE a Arka DB.", "This engine has no DDL generator yet. You can browse its schema, but you cannot ask Arka DB for the CREATE TABLE."),
    ("ddl.issue.object_not_found", "La tabla o vista ya no existe en el catálogo. Actualiza el esquema y reintenta.", "The table or view no longer exists in the catalog. Refresh the schema and try again."),
    ("ddl.code", "Código: {code}", "Code: {code}"),
    ("ddl.copied", "DDL copiado al portapapeles.", "DDL copied to the clipboard."),
    // Esquema: DDL (diálogo)
    ("ddl.hint", "SQL generado por el dialecto del motor.", "SQL generated by the engine dialect."),
    ("ddl.title", "DDL de la tabla", "Table DDL"),
    ("ddl.close", "Cerrar DDL", "Close DDL"),
    ("ddl.loading", "Leyendo el DDL…", "Reading the DDL…"),
    ("ddl.save", "Guardar .sql", "Save .sql"),
    ("ddl.open_editor", "Abrir en el editor", "Open in the editor"),
    // Esquema: exportación
    ("erd.svg.aria", "Diagrama entidad-relación de {database}", "Entity-relationship diagram of {database}"),
    ("erd.svg.title", "ERD de {database} · {tables} tablas · {relations} relaciones", "ERD of {database} · {tables} tables · {relations} relations"),
    ("erd.svg.table", "Tabla {name}", "Table {name}"),
    ("erd.dbml.relation_comment", "relación {cardinality} entre {from} y {to}: {label}", "{cardinality} relation between {from} and {to}: {label}"),
    // Migraciones: resumen
    ("migration.blocker.manual", "El plan contiene pasos manuales que el motor no puede automatizar. Ejecútalos a mano y vuelve a comparar los esquemas.", "The plan contains manual steps the engine cannot automate. Run them by hand and compare the schemas again."),
    ("migration.summary.one", "{steps} paso · riesgo {risk}", "{steps} step · risk {risk}"),
    ("migration.summary.many", "{steps} pasos · riesgo {risk}", "{steps} steps · risk {risk}"),
    ("migration.summary.destructive", " · destructivo", " · destructive"),
    ("migration.summary.manual_one", " · {manual} manual", " · {manual} manual"),
    ("migration.summary.manual_many", " · {manual} manuales", " · {manual} manual"),
    // Migraciones: filtros, riesgos y validación
    ("migration.kind.all", "Todos los tipos", "All kinds"),
    ("migration.kind.added", "Añadidos", "Added"),
    ("migration.kind.removed", "Eliminados", "Removed"),
    ("migration.kind.modified", "Modificados", "Modified"),
    ("migration.risk.all", "Todos los riesgos", "All risks"),
    ("migration.risk.safe_plural", "Seguros", "Safe"),
    ("migration.risk.warning_plural", "Con aviso", "With warnings"),
    ("migration.risk.breaking_plural", "Destructivos", "Destructive"),
    ("migration.change.added", "Añadido", "Added"),
    ("migration.change.removed", "Eliminado", "Removed"),
    ("migration.change.modified", "Modificado", "Modified"),
    ("migration.error.connection", "Elige una conexión para cada lado de la comparación.", "Choose a connection for each side of the comparison."),
    ("migration.error.database", "Indica la base de datos de cada lado; el esquema puede quedar vacío.", "Enter the database for each side; the schema may stay empty."),
    ("migration.risk.safe", "Seguro", "Safe"),
    ("migration.risk.warning", "Atención", "Warning"),
    ("migration.risk.breaking", "Destructivo", "Destructive"),
    ("migration.blocker.no_steps", "El plan no tiene pasos que aplicar.", "The plan has no steps to apply."),
    ("migration.blocker.no_script", "El plan no incluye un script ejecutable.", "The plan does not include an executable script."),
    ("migration.error.typed", "Escribe el nombre exacto del esquema de destino para confirmar.", "Type the exact name of the target schema to confirm."),
    ("migration.error.token", "El token de confirmación caducó; vuelve a revisar el plan.", "The confirmation token expired; review the plan again."),
    // Migraciones: comparar y aplicar
    ("migration.field.database", "Base de datos", "Database"),
    ("migration.field.schema_hint", "Vacío = usar la base", "Empty = use the database"),
    ("migration.no_changes", "Sin cambios", "No changes"),
    ("migration.identical", "Los dos esquemas son idénticos.", "Both schemas are identical."),
    ("migration.no_match", "Ningún cambio coincide con los filtros.", "No change matches the filters."),
    ("migration.manual", "Manual", "Manual"),
    ("migration.filter.kind", "Tipo", "Kind"),
    ("migration.filter.risk", "Riesgo", "Risk"),
    ("migration.diff.title", "Comparar esquemas", "Compare schemas"),
    ("migration.diff.subtitle", "La derecha es el destino: el plan lleva ese esquema al estado de la izquierda.", "The right side is the target: the plan brings that schema to the state of the left side."),
    ("migration.diff.left", "Izquierda · referencia", "Left · reference"),
    ("migration.diff.right", "Derecha · destino", "Right · target"),
    ("migration.diff.comparing", "Comparando…", "Comparing…"),
    ("migration.diff.failed", "No se pudo comparar", "Could not compare"),
    ("migration.diff.loading", "Leyendo y comparando los esquemas…", "Reading and comparing the schemas…"),
    ("migration.diff.plan_hint", "El plan no se ejecuta aquí: primero se revisa y se confirma.", "The plan does not run here: it is reviewed and confirmed first."),
    ("migration.plan.generating", "Generando plan…", "Generating plan…"),
    ("migration.plan.title", "Plan de migración", "Migration plan"),
    ("migration.plan.no_steps", "El plan no tiene pasos.", "The plan has no steps."),
    ("migration.step.impact", "Impacto: ", "Impact: "),
    ("migration.step.manual", "Este paso no se puede automatizar: el motor exige hacerlo a mano.", "This step cannot be automated: the engine requires doing it by hand."),
    ("migration.step.down", "Down", "Down"),
    ("migration.step.no_down", "Sin `down` automático para este paso.", "No automatic `down` for this step."),
    ("migration.plan.base", "(base)", "(database)"),
    ("migration.plan.data_loss", "Este plan puede perder datos", "This plan may lose data"),
    ("migration.plan.data_loss_hint", "Revisa el SQL y el impacto. En producción se exige el nombre exacto del esquema de destino y la sesión desbloqueada para escritura; el backend vuelve a comprobar la política de solo lectura.", "Review the SQL and the impact. In production the exact target schema name and a session unlocked for writing are required; the backend checks the read-only policy again."),
    ("migration.plan.cannot_apply", "No se puede aplicar automáticamente", "Cannot be applied automatically"),
    ("migration.plan.script", "Script completo", "Full script"),
    ("migration.plan.script_hint", "Es el texto exacto que se confirma; el token está ligado a él.", "This is the exact text being confirmed; the token is bound to it."),
    ("migration.apply_ellipsis", "Aplicar migración…", "Apply migration…"),
    ("migration.apply_hint", "Primero se genera la vista previa firmada; no se ejecuta nada sin confirmar.", "The signed preview is generated first; nothing runs without confirmation."),
    ("migration.preparing", "Preparando la confirmación firmada…", "Preparing the signed confirmation…"),
    ("migration.confirm", "Confirmar aplicación", "Confirm application"),
    ("migration.confirm_valid", "Confirmación válida", "Valid confirmation"),
    ("migration.confirm_missing", "Falta la confirmación exacta", "The exact confirmation is missing"),
    ("migration.apply", "Aplicar migración", "Apply migration"),
    ("migration.applying", "Aplicando el plan…", "Applying the plan…"),
    ("migration.review_again", "Volver a revisar", "Review again"),
    ("migration.apply_failed", "No se pudo aplicar", "Could not apply"),
    ("migration.plan.core_note", "El paso manual y el `down` ausente se muestran tal como los devuelve el núcleo.", "The manual step and the missing `down` are shown as the core returns them."),
    ("migration.copy_script", "Copiar script", "Copy script"),
    ("migration.applied", "Migración aplicada", "Migration applied"),
    ("migration.applied_hint", "El esquema destino ya tiene los cambios del plan.", "The target schema now has the plan changes."),
    ("migration.no_message", "El motor no confirmó la transacción y no devolvió un mensaje.", "The engine did not commit the transaction and returned no message."),
    ("migration.down_available", "Down disponible", "Down available"),
    ("migration.no_down_retry", "No hay `down` automático para este paso; revisa el estado antes de reintentar.", "There is no automatic `down` for this step; check the state before retrying."),
    ("migration.partial", "La migración no se aplicó completa", "The migration was not fully applied"),
    ("migration.partial_hint", "En MySQL/MariaDB el DDL no es transaccional: los pasos anteriores pueden haberse aplicado. Revisa el estado real antes de reintentar.", "On MySQL/MariaDB DDL is not transactional: earlier steps may have been applied. Check the real state before retrying."),
    // Migraciones: textos compuestos
    ("migration.diff.summary", "{objects} objetos · {added} añadidos · {removed} eliminados · {modified} modificados · {safe} seguros · {warning} avisos · {breaking} destructivos", "{objects} objects · {added} added · {removed} removed · {modified} modified · {safe} safe · {warning} warnings · {breaking} destructive"),
    ("migration.step.title", "Paso {order}", "Step {order}"),
    ("migration.plan.manual_steps", "Pasos manuales: {steps}.", "Manual steps: {steps}."),
    ("migration.preview", "Vista previa: {statements} sentencias · token válido {expires}.", "Preview: {statements} statements · token valid for {expires}."),
    ("migration.typed_prompt", "Producción: escribe «{name}» para confirmar", "Production: type \"{name}\" to confirm"),
    ("migration.step.failed", "Falló el paso {order}.", "Step {order} failed."),
    // Migraciones: nombres accesibles
    ("migration.impact", "Impacto", "Impact"),
    ("migration.diff.aria", "Diferencias entre esquemas", "Differences between schemas"),
    ("migration.diff.objects", "Objetos con cambios", "Objects with changes"),
    ("migration.diff.close", "Cerrar comparación", "Close comparison"),
    ("migration.plan.steps", "Pasos del plan", "Plan steps"),
    ("migration.plan.close", "Cerrar plan", "Close plan"),
    // Consulta: confirmación y sentencias
    ("query.confirm.not_required", "La consulta no requiere confirmación", "The query does not require confirmation"),
    ("query.confirm.token_expired", "El token de confirmación caducó; analiza el SQL otra vez", "The confirmation token expired; analyze the SQL again"),
    ("query.confirm.type_name", "Escribe el nombre exacto de la conexión", "Type the exact connection name"),
    ("query.confirm.name_mismatch", "El nombre no coincide exactamente con el de la conexión", "The name does not exactly match the connection name"),
    // Consulta: estado de sentencias
    ("query.statement.failed_detail", "la sentencia falló", "the statement failed"),
    ("query.statement.failed", "Sentencia {number} de {total}: {detail} · bytes {start}–{end}", "Statement {number} of {total}: {detail} · bytes {start}–{end}"),
    ("query.statement.running", "Sentencia {number} de {total}", "Statement {number} of {total}"),
    ("query.statement.cancelled", "Sentencia {number} de {total} cancelada", "Statement {number} of {total} cancelled"),
    ("query.statement.total", "{total} sentencias", "{total} statements"),
    ("query.scope.selection", "Selección", "Selection"),
    ("query.scope.script", "Script entero", "Whole script"),
    ("query.statement_state.pending", "pendiente", "pending"),
    ("query.statement_state.running", "ejecutando", "running"),
    ("query.statement_state.ok", "correcta", "succeeded"),
    ("query.statement_state.error", "error", "error"),
    ("query.statement_state.skipped", "omitida", "skipped"),
    ("query.statement_state.cancelled", "cancelada", "cancelled"),
    ("query.statement_kind.select", "consulta", "query"),
    ("query.statement_kind.insert", "inserción", "insert"),
    ("query.statement_kind.update", "actualización", "update"),
    ("query.statement_kind.delete", "borrado", "delete"),
    ("query.statement_kind.ddl", "DDL", "DDL"),
    ("query.statement_kind.other", "otra", "other"),
    // Consulta: línea de tiempo, grid e IA
    ("timeline.phase.connect", "Conectar", "Connect"),
    ("timeline.phase.prepare", "Preparar", "Prepare"),
    ("timeline.phase.send", "Enviar sentencia", "Send statement"),
    ("timeline.phase.execute", "Ejecutar", "Execute"),
    ("timeline.phase.first_row", "Primera fila", "First row"),
    ("timeline.phase.stream", "Recibir filas", "Receive rows"),
    ("timeline.phase.finish", "Cerrar", "Close"),
    ("timeline.status.pending", "pendiente", "pending"),
    ("timeline.status.running", "en curso", "running"),
    ("timeline.status.done", "hecha", "done"),
    ("timeline.status.failed", "error", "error"),
    ("timeline.status.skipped", "omitida", "skipped"),
    ("timeline.live.running", "En curso: {phase}.", "Running: {phase}."),
    ("timeline.live.failed_detail", "la consulta falló", "the query failed"),
    ("timeline.live.failed", "Error en {phase}: {detail}.", "Error in {phase}: {detail}."),
    ("timeline.live.done_in", "Ejecución terminada en {duration}.", "Execution finished in {duration}."),
    ("timeline.live.done", "Ejecución terminada.", "Execution finished."),
    ("timeline.live.pending", "Consulta pendiente.", "Query pending."),
    ("timeline.aria", "Progreso de la consulta", "Query progress"),
    ("timeline.title", "Progreso", "Progress"),
    ("timeline.total", "{duration} total", "{duration} total"),
    ("timeline.collapse", "Plegar", "Collapse"),
    ("timeline.expand", "Desplegar", "Expand"),
    ("grid.outcome.idle", "Listo", "Ready"),
    ("grid.outcome.running", "Ejecutando", "Running"),
    ("grid.outcome.ok", "Correcta", "Succeeded"),
    ("grid.outcome.failed", "Con errores", "With errors"),
    ("grid.outcome.cancelled", "Cancelada", "Cancelled"),
    ("grid.no_detail", "el motor no dio detalle", "the engine gave no detail"),
    ("grid.statement_error", "Sentencia {number}: {message}", "Statement {number}: {message}"),
    ("ai.diff.same", "Igual", "Unchanged"),
    ("ai.diff.added", "Añadida", "Added"),
    ("ai.diff.removed", "Eliminada", "Removed"),
    ("ai.destructive_notice", "La propuesta contiene operaciones destructivas. Aplicarla solo cambia el editor; al ejecutar se pedirá la confirmación firmada.", "The proposal contains destructive operations. Applying it only changes the editor; running it will ask for the signed confirmation."),
    // Consulta: panel (estado, barra y resultados)
    ("query.tauri_only", "La ejecución SQL solo está disponible dentro de la app Tauri.", "SQL execution is only available inside the Tauri app."),
    ("query.failed", "La consulta falló", "The query failed"),
    ("query.ai.tauri_only", "La IA solo está disponible dentro de la app Tauri.", "AI is only available inside the Tauri app."),
    ("query.status.cancelling", "Cancelando", "Cancelling"),
    ("query.status.running", "Ejecutando", "Running"),
    ("query.status.progress", "{prefix}{scope}{label}… · {received} filas recibidas", "{prefix}{scope}{label}… · {received} rows received"),
    ("query.rows", "{count} filas", "{count} rows"),
    ("query.affected", "{count} afectadas", "{count} affected"),
    ("query.status.cancelled_by_user", "Cancelada por el usuario", "Cancelled by the user"),
    ("query.status.error_received", "{scope}Error · {received} filas recibidas", "{scope}Error · {received} rows received"),
    ("query.status.received", "{scope}{received} filas recibidas", "{scope}{received} rows received"),
    ("query.ai.open_db", "Abre una base de datos para pedir una reescritura.", "Open a database to request a rewrite."),
    ("query.code_title", "Código de carta y dialecto del editor", "Chart code and editor dialect"),
    ("query.placement.restore", "Restaurar el acople", "Restore docking"),
    ("query.key.shift_m", "Mayús+M", "Shift+M"),
    ("query.key.enter", "Intro", "Enter"),
    ("query.key.shift_enter", "Mayús+Intro", "Shift+Enter"),
    ("query.run_selection_title", "Ejecutar la selección ({keys})", "Run the selection ({keys})"),
    ("query.run_title", "Ejecutar ({keys}) · todo el script ({all_keys})", "Run ({keys}) · whole script ({all_keys})"),
    ("query.export.no_rows", "Sin filas para exportar", "No rows to export"),
    ("query.export.ready", "{count} filas listas para exportar", "{count} rows ready to export"),
    ("query.ai.tokens", "~{tokens} tokens de prompt", "~{tokens} prompt tokens"),
    ("query.confirm.statement", "Sentencia {number} · {kind}", "Statement {number} · {kind}"),
    ("query.confirm.destructive_badge", "destructiva", "destructive"),
    ("query.confirm.meta", "{total} sentencia(s) · el token caduca en {expires} s", "{total} statement(s) · the token expires in {expires} s"),
    ("query.unit.affected", "afectadas", "affected"),
    ("query.unit.received", "filas recibidas", "rows received"),
    ("query.unit.rows", "filas", "rows"),
    ("query.cancelled_body", "Se conservan las {count} filas recibidas antes de cancelar. Vuelve a ejecutar para obtener el resultado completo.", "The {count} rows received before cancelling are kept. Run again to get the full result."),
    ("query.tab.title", "Sentencia {number}: {state}", "Statement {number}: {state}"),
    ("query.tab.name", "Sentencia {number}", "Statement {number}"),
    ("query.range", "{start}–{end} de {total}", "{start}–{end} of {total}"),
    ("query.rows_affected", "{count} filas afectadas", "{count} rows affected"),
    ("query.no_rows_to_show", "Sin filas que mostrar", "No rows to show"),
    ("query.duration_in", " en {duration}", " in {duration}"),
    ("query.tab.state_title", "Sentencia {number} · {state}", "Statement {number} · {state}"),
    ("query.grid_statement_note", " La tabla muestra la sentencia {number}, la última que devolvió filas.", " The table shows statement {number}, the last one that returned rows."),
    ("query.phases", "fases", "phases"),
    ("query.column_title", "{name} · {type}{nullable} · clic para ordenar", "{name} · {type}{nullable} · click to sort"),
    ("query.affected_body", "{count} filas afectadas. Consulta los datos de la tabla para ver el cambio.", "{count} rows affected. Check the table data to see the change."),
    ("query.no_rows_body", "La sentencia no devuelve filas. Escribe un SELECT para ver datos.", "The statement returns no rows. Write a SELECT to see data."),
    // Consulta: panel (barra, IA y estados)
    ("query.toolbar", "Acciones de la consulta", "Query actions"),
    ("query.cancel_title", "Cancelar la consulta en curso (Esc)", "Cancel the running query (Esc)"),
    ("query.export.format", "Formato de exportación", "Export format"),
    ("query.export.sensitive", "La exportación puede incluir datos sensibles.", "The export may include sensitive data."),
    ("query.ai.title", "Reescribir la consulta con una instrucción (IA)", "Rewrite the query with an instruction (AI)"),
    ("query.language", "Lenguaje del editor", "Editor language"),
    ("query.ai.aria", "Asistente IA para reescribir la consulta", "AI assistant to rewrite the query"),
    ("query.ai.heading", "Reescribir con una instrucción", "Rewrite with an instruction"),
    ("query.ai.close", "Cerrar la IA", "Close AI"),
    ("query.ai.quick", "Acciones rápidas de IA", "Quick AI actions"),
    ("query.ai.prompt.explain", "Explica qué hace esta consulta y señala sus riesgos.", "Explain what this query does and point out its risks."),
    ("query.ai.explain", "Explicar", "Explain"),
    ("query.ai.prompt.optimize", "Optimiza esta consulta sin cambiar su resultado.", "Optimize this query without changing its result."),
    ("query.ai.optimize", "Optimizar", "Optimize"),
    ("query.ai.prompt.filter", "Añade un filtro conservador a esta consulta.", "Add a conservative filter to this query."),
    ("query.ai.filter", "Añadir filtro", "Add filter"),
    ("query.ai.prompt.format", "Formatea esta consulta sin cambiar su semántica.", "Format this query without changing its semantics."),
    ("query.ai.format", "Formatear", "Format"),
    ("query.ai.instruction", "Instrucción para la IA", "Instruction for the AI"),
    ("query.ai.placeholder", "p. ej. añade un filtro por fecha", "e.g. add a date filter"),
    ("query.ai.generating", "Generando…", "Generating…"),
    ("query.ai.generate", "Generar", "Generate"),
    ("query.ai.send_hint", "Se enviará el SQL completo y la selección como foco del cambio.", "The full SQL and the selection will be sent as the focus of the change."),
    ("query.ai.need_sql", "Escribe una consulta antes de pedir una reescritura.", "Write a query before requesting a rewrite."),
    ("query.ai.generating_proposal", "Generando propuesta…", "Generating proposal…"),
    ("query.ai.discard", "Descartar", "Discard"),
    ("query.ai.not_configured", "La IA no está configurada. ", "AI is not configured. "),
    ("query.ai.settings_link", "Configuración › Asistente IA", "Settings › AI assistant"),
    ("query.ai.proposal", "Propuesta", "Proposal"),
    ("query.ai.warnings", "Avisos de la propuesta", "Proposal warnings"),
    ("query.ai.diff_aria", "Diff del SQL actual a la propuesta", "Diff from the current SQL to the proposal"),
    ("query.ai.diff_title", "Diferencias propuestas", "Proposed differences"),
    ("query.ai.no_change", "La propuesta no cambia el SQL actual.", "The proposal does not change the current SQL."),
    ("query.ai.apply", "Aplicar al editor", "Apply to the editor"),
    ("query.ai.replace_selection", "Reemplazar selección", "Replace selection"),
    ("query.ai.apply_hint", "Aplicar solo cambia el editor; la ejecución pedirá la confirmación de siempre.", "Applying only changes the editor; running will ask for the usual confirmation."),
    ("query.ai.applied", "Cambios aplicados al editor.", "Changes applied to the editor."),
    ("query.confirm.destructive", "Esta ejecución puede destruir datos. Revisa el SQL exacto.", "This run may destroy data. Review the exact SQL."),
    ("query.confirm.required", "Esta ejecución requiere confirmación.", "This run requires confirmation."),
    ("query.failed_body", "Corrige el SQL o la conexión y vuelve a ejecutar. Las filas recibidas antes del error se conservan.", "Fix the SQL or the connection and run again. Rows received before the error are kept."),
    ("query.cancelled", "Consulta cancelada", "Query cancelled"),
    ("query.tabs", "Resultados por sentencia", "Results by statement"),
    ("query.phases_title", "Ver las fases de la ejecución", "View the execution phases"),
    ("query.grid_aria", "Resultados de la consulta. Flechas para moverse por las celdas.", "Query results. Arrows move between cells."),
    ("query.column_resize", "Arrastra para cambiar el ancho · doble clic: automático", "Drag to change the width · double-click: automatic"),
    ("query.cancelling", "Cancelando…", "Cancelling…"),
    ("query.running", "Ejecutando…", "Running…"),
    ("query.waiting_first_row", "Esperando la primera fila. Esc o Cancelar detienen la consulta sin perder lo recibido.", "Waiting for the first row. Esc or Cancel stop the query without losing what was received."),
    ("query.no_results_yet", "Sin resultados todavía", "No results yet"),
    // Editor SQL
    ("editor.kind.table", "Tabla", "Table"),
    ("editor.kind.view", "Vista", "View"),
    ("editor.kind.column", "Columna", "Column"),
    ("editor.kind.keyword", "Palabra clave", "Keyword"),
    ("editor.kind.function", "Función", "Function"),
    ("editor.kind.type", "Tipo", "Type"),
    ("editor.table_detail", "{kind} · {columns} columnas", "{kind} · {columns} columns"),
    ("editor.dialect.generic", "SQL genérico", "Generic SQL"),
    ("editor.aria", "Editor de consultas SQL", "SQL query editor"),
    ("editor.suggestions", "Sugerencias SQL", "SQL suggestions"),
    // Datos: modelo
    ("data.page.no_rows", "Sin filas", "No rows"),
    ("data.page.range_total", "Filas {start}–{end} de {total}", "Rows {start}–{end} of {total}"),
    ("data.page.range", "Filas {start}–{end}", "Rows {start}–{end}"),
    ("data.result.one", "1 fila afectada", "1 row affected"),
    ("data.result.many", "{count} filas afectadas", "{count} rows affected"),
    ("data.draft.none", "Sin cambios pendientes", "No pending changes"),
    ("data.draft.update_one", "{count} actualización", "{count} update"),
    ("data.draft.update_many", "{count} actualizaciones", "{count} updates"),
    ("data.draft.delete_one", "{count} borrado", "{count} delete"),
    ("data.draft.delete_many", "{count} borrados", "{count} deletes"),
    // Datos: tipos, validación y errores
    ("data.kind.text", "Texto", "Text"),
    ("data.kind.integer", "Número entero", "Integer"),
    ("data.kind.decimal", "Número decimal", "Decimal number"),
    ("data.kind.boolean", "Booleano", "Boolean"),
    ("data.kind.date", "Fecha AAAA-MM-DD", "Date YYYY-MM-DD"),
    ("data.kind.time", "Hora HH:MM:SS", "Time HH:MM:SS"),
    ("data.kind.timestamp", "Fecha y hora ISO 8601", "ISO 8601 date and time"),
    ("data.kind.bytes", "Hexadecimal", "Hexadecimal"),
    ("data.invalid.integer", "Escribe un número entero válido", "Enter a valid integer"),
    ("data.invalid.number_empty", "El número no puede estar vacío", "The number cannot be empty"),
    ("data.invalid.decimal", "Escribe un número decimal válido", "Enter a valid decimal number"),
    ("data.invalid.boolean", "Escribe true o false", "Enter true or false"),
    ("data.invalid.json_empty", "El JSON no puede estar vacío", "The JSON cannot be empty"),
    ("data.invalid.json", "El JSON no es válido", "The JSON is not valid"),
    ("data.invalid.date_empty", "La fecha no puede estar vacía", "The date cannot be empty"),
    ("data.invalid.time_empty", "La hora no puede estar vacía", "The time cannot be empty"),
    ("data.invalid.timestamp_empty", "La fecha y hora no pueden estar vacías", "The date and time cannot be empty"),
    ("data.invalid.bytes_empty", "El valor binario no puede estar vacío", "The binary value cannot be empty"),
    ("data.editability.read_only", "La conexión está en solo lectura. Desbloquea la sesión desde el editor SQL para editar datos.", "The connection is read only. Unlock the session from the SQL editor to edit data."),
    ("data.editability.no_pk", "Esta tabla no tiene clave primaria: solo se puede consultar. La edición y el borrado necesitan una PK.", "This table has no primary key: it can only be queried. Editing and deleting need a PK."),
    ("data.issue.invalid", "Valor no válido", "Invalid value"),
    ("data.issue.confirmation", "Confirmación requerida", "Confirmation required"),
    ("data.issue.pk_required", "Clave primaria requerida", "Primary key required"),
    ("data.issue.duplicate_column", "Columna duplicada", "Duplicate column"),
    ("data.issue.execution_failed", "El motor rechazó la operación", "The engine rejected the operation"),
    ("data.issue.conflict", "Conflicto de edición", "Edit conflict"),
    ("data.issue.not_tauri", "Sin motor Tauri", "No Tauri engine"),
    ("data.issue.unknown", "No se pudo completar la operación", "The operation could not be completed"),
    ("data.hint.read_only", "La conexión está en solo lectura. Desbloquea la sesión desde el editor SQL y vuelve a intentarlo.", "The connection is read only. Unlock the session from the SQL editor and try again."),
    ("data.hint.confirmation", "Escribe el nombre exacto de la conexión para confirmar el cambio en producción.", "Type the exact connection name to confirm the change in production."),
    ("data.hint.pk", "La tabla necesita una clave primaria para construir un WHERE seguro.", "The table needs a primary key to build a safe WHERE."),
    ("data.hint.no_changes", "El borrador no contiene filas modificadas.", "The draft contains no modified rows."),
    ("data.hint.conflict", "Otra persona cambió o borró la fila desde que se cargó; no se ha sobrescrito nada. Recarga y revisa el valor actual.", "Someone else changed or deleted the row since it was loaded; nothing was overwritten. Reload and check the current value."),
    ("data.hint.execution_failed", "Puede ser un conflicto de concurrencia: la fila cambió desde que se cargó. Recarga y revisa el valor actual.", "It may be a concurrency conflict: the row changed since it was loaded. Reload and check the current value."),
    ("data.hint.not_tauri", "Abre la app Tauri para ejecutar cambios en la base de datos.", "Open the Tauri app to apply changes to the database."),
    ("data.hint.generic", "Revisa la conexión e inténtalo de nuevo.", "Check the connection and try again."),
    ("data.draft.unknown_column", "La columna ya no existe en esta página", "The column no longer exists on this page"),
    ("data.draft.unknown_row", "La fila ya no existe en esta página", "The row no longer exists on this page"),
    ("data.draft.no_pk", "La tabla no tiene clave primaria", "The table has no primary key"),
    ("data.draft.null_pk", "La clave primaria tiene un valor NULL y no se puede usar", "The primary key has a NULL value and cannot be used"),
    ("data.draft.pk_column", "La clave primaria no se edita desde el grid", "The primary key is not edited from the grid"),
    // Datos: vista (compuestos)
    ("data.sort_by", "Ordenar por {name} ({type})", "Sort by {name} ({type})"),
    ("data.type_title", "Tipo: {type}", "Type: {type}"),
    ("data.cell.edit_hint", "Doble clic, Intro o F2 para editar ({kind})", "Double-click, Enter or F2 to edit ({kind})"),
    ("data.row.delete_aria", "Borrar la fila {number}", "Delete row {number}"),
    ("data.row.unmark_aria", "Quitar la fila {number} del borrador", "Remove row {number} from the draft"),
    ("data.footnote.page", "Página de {size} filas. ", "Page of {size} rows. "),
    ("data.footnote.total", "Total: {total} filas.", "Total: {total} rows."),
    ("data.footnote.no_total", "El total no está disponible.", "The total is not available."),
    ("data.delete.body", "Se enviará un DELETE con la clave primaria original. Esta acción no se puede deshacer.", "A DELETE with the original primary key will be sent. This action cannot be undone."),
    ("data.delete.body_with", "Se enviará un DELETE con la clave primaria original: {description}. Esta acción no se puede deshacer.", "A DELETE with the original primary key will be sent: {description}. This action cannot be undone."),
    // Datos: vista
    ("data.locked.sort", "Aplica o descarta el borrador antes de ordenar.", "Apply or discard the draft before sorting."),
    ("data.locked.page", "Aplica o descarta el borrador antes de paginar.", "Apply or discard the draft before paging."),
    ("data.locked.refresh", "Aplica o descarta el borrador antes de actualizar.", "Apply or discard the draft before refreshing."),
    ("data.not_nullable", "Esta columna no admite NULL.", "This column does not accept NULL."),
    ("data.row.marked_live", "Fila marcada para borrar. Revisa el borrador y pulsa «Aplicar cambios».", "Row marked for deletion. Review the draft and press \"Apply changes\"."),
    ("data.read_only_connection", "La conexión está en solo lectura", "The connection is read only"),
    ("data.read_only_no_pk", "Solo lectura: sin PK", "Read only: no PK"),
    ("data.no_table", "No hay ninguna tabla seleccionada.", "No table is selected."),
    ("data.loading", "Leyendo datos…", "Reading data…"),
    ("data.empty", "Sin datos.", "No data."),
    ("data.primary_key", "Clave primaria", "Primary key"),
    ("data.row.marked", "Marcada para borrar", "Marked for deletion"),
    ("data.row.dirty", "Cambios pendientes", "Pending changes"),
    ("data.row.editing", "Fila en edición", "Row being edited"),
    ("data.row.clean", "Fila sin cambios", "Unchanged row"),
    ("data.cell.pk", "Clave primaria: no se edita", "Primary key: not editable"),
    ("data.cell.not_editable", "Edición no disponible", "Editing not available"),
    ("data.cell.applying", "Espera a que termine la aplicación de cambios", "Wait until the changes finish applying"),
    ("data.cell.deleted", "La fila está marcada para borrar", "The row is marked for deletion"),
    ("data.cell.null_title", "Marcar el valor como NULL", "Mark the value as NULL"),
    ("data.cell.null", "Marcar como NULL", "Mark as NULL"),
    ("data.cell.changed", "Valor modificado", "Modified value"),
    ("data.row.delete_title", "Marcar la fila para borrar", "Mark the row for deletion"),
    ("data.row.disabled", "La edición está deshabilitada", "Editing is disabled"),
    ("data.delete", "Borrar", "Delete"),
    ("data.row.unmark_title", "Quitar la fila del borrador", "Remove the row from the draft"),
    ("data.unmark", "Quitar", "Remove"),
    ("data.page.empty", "Esta página no tiene filas. Actualiza o vuelve a la página anterior.", "This page has no rows. Refresh or go back to the previous page."),
    ("data.locked.refresh_title", "Aplica o descarta el borrador antes de actualizar", "Apply or discard the draft before refreshing"),
    ("data.refresh_title", "Volver a leer la página actual", "Read the current page again"),
    ("data.page.previous_aria", "Página anterior", "Previous page"),
    ("data.page.previous", "Anterior", "Previous"),
    ("data.page.next_aria", "Página siguiente", "Next page"),
    ("data.page.next", "Siguiente", "Next"),
    ("data.footnote.limits", "Insertar y duplicar todavía no están disponibles: el backend solo aplica UPDATE y DELETE por clave primaria.", "Insert and duplicate are not available yet: the backend only applies UPDATE and DELETE by primary key."),
    ("data.applied", "Cambios aplicados", "Changes applied"),
    ("data.copy_sql", "Copiar SQL", "Copy SQL"),
    ("data.executed_sql", "SQL ejecutado por el motor", "SQL run by the engine"),
    ("data.executed_sql_hint", "El SQL lo generó el backend con identificadores citados y valores parametrizados.", "The backend generated the SQL with quoted identifiers and parameterized values."),
    ("data.draft.hint", "Se envía en una sola transacción. El SQL exacto (con placeholders) se muestra al aplicar.", "Sent in a single transaction. The exact SQL (with placeholders) is shown when applying."),
    ("data.applying_changes", "Aplicando cambios…", "Applying changes…"),
    ("data.type_name", "Escribe el nombre exacto de la conexión para confirmar", "Type the exact connection name to confirm"),
    ("data.apply_title", "Aplicar el borrador al motor", "Apply the draft to the engine"),
    ("data.applying", "Aplicando…", "Applying…"),
    ("data.apply", "Aplicar cambios", "Apply changes"),
    ("data.draft.aria", "Borrador de cambios", "Change draft"),
    ("data.delete.confirm_aria", "Confirmar borrado", "Confirm deletion"),
    ("data.delete.question", "¿Borrar esta fila?", "Delete this row?"),
    ("data.delete.mark", "Marcar para borrar", "Mark for deletion"),
    ("data.sheet.title_prefix", "Datos de ", "Data of "),
    ("data.editing_enabled", "Edición habilitada", "Editing enabled"),
    ("data.production", "Producción", "Production"),
    ("data.not_production", "No producción", "Not production"),
    ("data.close", "Cerrar datos", "Close data"),
    ("data.production_hint", "Los cambios exigen el nombre exacto de la conexión en la barra del borrador.", "Changes require the exact connection name in the draft bar."),
    // Asistente de conexión: catálogo
    ("wizard.family.relational", "Relacional", "Relational"),
    ("wizard.family.document", "Documento", "Document"),
    ("wizard.family.key_value", "Clave-valor", "Key-value"),
    ("wizard.family.analytics", "Analítica", "Analytics"),
    ("wizard.family.time_series", "Series temporales", "Time series"),
    ("wizard.family.file", "Archivo", "File"),
    ("wizard.family.search", "Búsqueda", "Search"),
    ("wizard.family.graph", "Grafo", "Graph"),
    ("wizard.status.available", "Disponible", "Available"),
    ("wizard.status.planned", "Previsto", "Planned"),
    ("wizard.status.beta_catalog", "Beta · solo catálogo", "Beta · catalog only"),
    // Asistente de conexión: capacidades
    ("wizard.cap.sql", "SQL", "SQL"),
    ("wizard.cap.schemas", "Esquemas", "Schemas"),
    ("wizard.cap.multiple_databases", "Varias bases", "Multiple databases"),
    ("wizard.cap.materialized_views", "Vistas materializadas", "Materialized views"),
    ("wizard.cap.routines", "Rutinas", "Routines"),
    ("wizard.cap.triggers", "Disparadores", "Triggers"),
    ("wizard.cap.sequences", "Secuencias", "Sequences"),
    ("wizard.cap.user_types", "Tipos de usuario", "User types"),
    ("wizard.cap.explain", "EXPLAIN", "EXPLAIN"),
    ("wizard.cap.cancellation", "Cancelación", "Cancellation"),
    ("wizard.cap.transactions", "Transacciones", "Transactions"),
    ("wizard.cap.returning", "RETURNING", "RETURNING"),
    ("wizard.cap.ddl", "DDL", "DDL"),
    ("wizard.cap.backup", "Copias", "Backups"),
    ("wizard.cap.keyspace", "Keyspace", "Keyspace"),
    ("common.yes", "Sí", "Yes"),
    ("common.no", "No", "No"),
    ("wizard.driver.no_transport", "sin transporte declarado", "no declared transport"),
    ("wizard.driver.min_version", "v{version} o superior", "v{version} or later"),
    ("wizard.driver.no_version", "versión sin declarar", "undeclared version"),
    ("wizard.driver.meta_title", "Transporte: {transports} · Requiere {version}", "Transport: {transports} · Requires {version}"),
    ("wizard.color_aria", "Color {color}", "Color {color}"),
    ("wizard.engine_default", "El del motor", "Engine default"),
    ("wizard.summary.tunnel", "Túnel SSH: {tunnel}", "SSH tunnel: {tunnel}"),
    ("wizard.test.ok", "Conectado en {latency} ms · {engine} {version} · {databases} bases", "Connected in {latency} ms · {engine} {version} · {databases} databases"),
    ("wizard.saved", "Conexión guardada. Ya aparece en la carta y en la columna de servidores; las contraseñas quedan en el llavero del sistema.", "Connection saved. It now appears on the chart and in the server column; passwords stay in the system keychain."),
    // Asistente de conexión: pasos y validación
    ("wizard.step.engine", "Motor", "Engine"),
    ("wizard.step.look", "Aspecto", "Look"),
    ("wizard.step.summary", "Probar y guardar", "Test and save"),
    ("wizard.error.path", "Indica la ruta del archivo", "Enter the file path"),
    ("wizard.error.host", "Indica el servidor", "Enter the server"),
    ("wizard.error.port", "El puerto es un número entre 1 y 65535", "The port is a number between 1 and 65535"),
    ("wizard.error.ssh", "El túnel necesita servidor y usuario SSH", "The tunnel needs an SSH server and user"),
    ("wizard.error.ssh_port", "El puerto SSH no es válido", "The SSH port is not valid"),
    ("wizard.error.ssh_key", "Indica la ruta de la clave privada", "Enter the private key path"),
    ("wizard.error.ssh_password", "Indica la contraseña SSH", "Enter the SSH password"),
    ("wizard.error.name", "Ponle un nombre a la conexión", "Give the connection a name"),
    // Asistente de conexión: vista
    ("wizard.filter.all", "Todos", "All"),
    ("wizard.filter.available", "Disponibles", "Available"),
    ("wizard.filter.planned", "Previstos", "Planned"),
    ("wizard.driver.choose", "Elegir este motor", "Choose this engine"),
    ("wizard.driver.planned_title", "Previsto: aún no se puede conectar", "Planned: cannot connect yet"),
    ("wizard.driver.roadmap", "Hoja de ruta · aún no conectable", "Roadmap · not connectable yet"),
    ("wizard.driver.no_port", "No usa puerto", "Does not use a port"),
    ("wizard.driver.undeclared", "Sin declarar", "Not declared"),
    ("wizard.driver.detail", "Ficha del motor", "Engine details"),
    ("wizard.field.port", "Puerto", "Port"),
    ("wizard.driver.min_version_label", "Versión mínima", "Minimum version"),
    ("wizard.driver.transport", "Transporte", "Transport"),
    ("wizard.driver.auth", "Autenticación", "Authentication"),
    ("wizard.driver.capabilities", "Capacidades declaradas", "Declared capabilities"),
    ("wizard.driver.planned_hint", "Previsto: aparece en la hoja de ruta, pero aún no se puede elegir para una conexión.", "Planned: it appears on the roadmap, but cannot be chosen for a connection yet."),
    ("wizard.catalog.tauri_only", "El catálogo solo está disponible dentro de la app Tauri.", "The catalog is only available inside the Tauri app."),
    ("wizard.search.placeholder", "Buscar por nombre o protocolo", "Search by name or protocol"),
    ("wizard.search.aria", "Buscar motor", "Search engine"),
    ("wizard.filter.family", "Filtrar por familia", "Filter by family"),
    ("wizard.filter.all_families", "Todas las familias", "All families"),
    ("wizard.filter.status", "Filtrar por estado", "Filter by status"),
    ("wizard.catalog.loading", "Cargando catálogo de motores…", "Loading engine catalog…"),
    ("wizard.catalog.aria", "Catálogo de motores", "Engine catalog"),
    ("wizard.catalog.empty", "Ningún motor coincide con la búsqueda o los filtros.", "No engine matches the search or filters."),
    ("wizard.tls.disabled", "Sin cifrar", "Unencrypted"),
    ("wizard.tls.prefer", "Si se puede", "If possible"),
    ("wizard.tls.require", "Obligatorio", "Required"),
    ("wizard.tls.verify", "Verificar certificado", "Verify certificate"),
    ("wizard.ssh.agent", "Agente SSH", "SSH agent"),
    ("wizard.ssh.key", "Clave privada", "Private key"),
    ("wizard.field.password", "Contraseña", "Password"),
    ("wizard.field.file", "Archivo de la base de datos", "Database file"),
    ("wizard.field.user_optional", "Usuario (opcional)", "User (optional)"),
    ("wizard.field.user", "Usuario", "User"),
    ("wizard.field.token", "Token de API", "API token"),
    ("wizard.field.db_number", "Número de base (opcional)", "Database number (optional)"),
    ("wizard.field.bucket", "Bucket (opcional)", "Bucket (optional)"),
    ("wizard.field.database_optional", "Base de datos (opcional)", "Database (optional)"),
    ("wizard.field.host", "Servidor", "Server"),
    ("wizard.field.tls", "Cifrado TLS", "TLS encryption"),
    ("wizard.ssh.enable", "Conectar a través de un túnel SSH", "Connect through an SSH tunnel"),
    ("wizard.ssh.hint", "El «Servidor» de arriba es el que ve la máquina SSH (a menudo 127.0.0.1).", "The \"Server\" above is the one the SSH machine sees (often 127.0.0.1)."),
    ("wizard.ssh.host", "Servidor SSH", "SSH server"),
    ("wizard.ssh.port", "Puerto SSH", "SSH port"),
    ("wizard.ssh.user", "Usuario SSH", "SSH user"),
    ("wizard.ssh.agent_hint", "Se usan tu agente SSH y tus claves habituales.", "Your SSH agent and usual keys are used."),
    ("wizard.ssh.key_path", "Ruta de la clave", "Key path"),
    ("wizard.ssh.passphrase", "Frase de la clave (si tiene)", "Key passphrase (if any)"),
    ("wizard.ssh.password", "Contraseña SSH", "SSH password"),
    ("wizard.field.color", "Color", "Color"),
    ("wizard.color_auto", "Auto", "Auto"),
    ("wizard.color_other", "Otro color", "Other color"),
    ("wizard.field.icon", "Icono", "Icon"),
    ("wizard.field.name_placeholder", "Mi tienda", "My shop"),
    ("wizard.field.environment", "Entorno", "Environment"),
    ("wizard.field.label", "Etiqueta personalizada (opcional)", "Custom label (optional)"),
    ("wizard.field.label_placeholder", "p. ej. Preproducción", "e.g. Pre-production"),
    ("wizard.read_only.prod_hint", "Producción siempre es de solo lectura. El desbloqueo pide confirmación tipada por sesión.", "Production is always read only. Unlocking asks for typed confirmation per session."),
    ("wizard.read_only.hint", "Con solo lectura se puede consultar, pero no modificar datos. Puedes cambiarlo cuando quieras.", "Read only lets you query but not modify data. You can change it at any time."),
    ("wizard.field.group", "Grupo (opcional)", "Group (optional)"),
    ("wizard.field.group_placeholder", "Equipo, proyecto…", "Team, project…"),
    ("wizard.summary.keychain", "Las contraseñas se guardan en el llavero del sistema.", "Passwords are stored in the system keychain."),
    ("wizard.testing", "Probando…", "Testing…"),
    ("wizard.saving", "Guardando…", "Saving…"),
    ("wizard.loading_connection", "Cargando conexión…", "Loading connection…"),
    ("wizard.look_hint", "El color y el icono identifican la placa; nunca indican su estado.", "Color and icon identify the plate; they never indicate its status."),
    ("wizard.edit.lead", "Cambia cualquier ajuste y guarda. Las contraseñas guardadas se conservan si no escribes otra.", "Change any setting and save. Saved passwords are kept unless you type a new one."),
    ("wizard.edit.look", "Apariencia y entorno", "Appearance and environment"),
    ("wizard.test", "Probar conexión", "Test connection"),
    ("wizard.save_changes", "Guardar cambios", "Save changes"),
    ("wizard.steps", "Pasos", "Steps"),
    ("wizard.back", "Atrás", "Back"),
    ("wizard.add_another", "Añadir otra", "Add another"),
    ("wizard.view_on_chart", "Ver en la carta", "View on the chart"),
    // Asistente de conexión: filtros y entornos
    ("wizard.status.beta", "Beta", "Beta"),
    ("wizard.env.dev", "Development", "Development"),
    ("wizard.env.test", "Test", "Test"),
    ("wizard.env.staging", "Staging", "Staging"),
    ("wizard.env.prod", "Production", "Production"),
    // Asistente IA (panel)
    ("assistant.preview", "Ver lo que se enviará · {included} de {total} tablas", "See what will be sent · {included} of {total} tables"),
    ("assistant.context_title", "Contexto: ~{used} de {limit} tokens", "Context: ~{used} of {limit} tokens"),
    ("assistant.context_aria", "Contexto usado: {percent} %", "Context used: {percent} %"),
    // Asistente IA (panel, textos)
    ("assistant.title", "Asistente", "Assistant"),
    ("assistant.new", "Nueva conversación", "New conversation"),
    ("assistant.setup", "La IA es opcional y no hace ninguna llamada hasta que la configures. Solo propone: nunca ejecuta nada.", "AI is optional and makes no call until you set it up. It only proposes: it never runs anything."),
    ("assistant.configure", "Configurar OpenRouter", "Set up OpenRouter"),
    ("assistant.empty", "Pregunta por tu esquema o pide una consulta.", "Ask about your schema or request a query."),
    ("assistant.thinking", "Pensando…", "Thinking…"),
    ("assistant.no_db", "Sin base abierta", "No open database"),
    ("assistant.message_aria", "Mensaje para el asistente", "Message for the assistant"),
    ("assistant.placeholder", "Escribe tu pregunta… (Ctrl + Intro envía)", "Type your question… (Ctrl + Enter sends)"),
    ("assistant.send", "Enviar", "Send"),
    // Salud: compuestos
    ("health.ago.now", "ahora", "now"),
    ("health.ago.seconds", "hace {value} s", "{value} s ago"),
    ("health.ago.minutes", "hace {value} min", "{value} min ago"),
    ("health.ago.hours", "hace {value} h", "{value} h ago"),
    ("health.ago.days", "hace {value} d", "{value} d ago"),
    ("health.spark.empty", "{label}: sin muestras todavía", "{label}: no samples yet"),
    ("health.uptime", "uptime {uptime}", "uptime {uptime}"),
    ("health.latency", "{latency} de latencia", "{latency} latency"),
    ("health.lock.waits_for", "espera a {pid}", "waits for {pid}"),
    ("health.lock.granted", "concedido", "granted"),
    ("health.lock.waiting", "en espera", "waiting"),
    ("health.cache.blocks", "{hits} aciertos · {reads} lecturas", "{hits} hits · {reads} reads"),
    ("health.maximum", "máximo {maximum}", "maximum {maximum}"),
    ("health.activity.running", "{running} activas", "{running} active"),
    ("health.activity.slow", "{slow} lentas", "{slow} slow"),
    ("health.trends", "Tendencias · últimas {count} muestras", "Trends · last {count} samples"),
    ("health.queries.total", "{total} consultas en la ventana", "{total} queries in the window"),
    ("health.queries.open", "Abrir en el editor: {sql}", "Open in the editor: {sql}"),
    // Salud: modelo
    ("health.source.activity", "Actividad", "Activity"),
    ("health.source.statements", "Estadísticas", "Statistics"),
    ("health.order.recent", "Recientes", "Recent"),
    ("health.order.slowest", "Lentas", "Slowest"),
    ("health.order.frequent", "Frecuentes", "Frequent"),
    ("health.order.rows", "Filas", "Rows"),
    // Salud: vista
    ("health.tauri_only", "La salud del motor solo está disponible dentro de la app Tauri.", "Engine health is only available inside the Tauri app."),
    ("health.queries.tauri_only", "Las consultas del motor solo están disponibles dentro de la app Tauri.", "Engine queries are only available inside the Tauri app."),
    ("health.metric.latency", "Latencia", "Latency"),
    ("health.metric.active_queries", "Consultas activas", "Active queries"),
    ("health.metric.active", "Activas", "Active"),
    ("health.metric.idle", "Inactivas", "Idle"),
    ("health.metric.idle_tx", "Inactivas en tx", "Idle in tx"),
    ("health.metric.rejected", "Rechazadas", "Rejected"),
    ("health.metric.aborted", "Abortadas", "Aborted"),
    ("health.metric.rows_read", "Filas leídas", "Rows read"),
    ("health.metric.rows_written", "Filas escritas", "Rows written"),
    ("health.size", "Tamaño", "Size"),
    ("health.no_tables", "Sin datos de tablas", "No table data"),
    ("health.locks", "Bloqueos", "Locks"),
    ("health.no_locks", "Sin bloqueos visibles", "No visible locks"),
    ("health.col.sql", "SQL (redactado)", "SQL (redacted)"),
    ("health.col.calls", "Llam.", "Calls"),
    ("health.col.mean", "Medio", "Mean"),
    ("health.col.max", "Máx.", "Max"),
    ("health.col.last", "Última", "Last"),
    ("health.open", "Abrir", "Open"),
    ("health.window", "Ventana", "Window"),
    ("health.sort", "Ordenar consultas", "Sort queries"),
    // Optimizar y huecos de salud
    ("health.gap.permission", "sin permiso", "no permission"),
    ("health.gap.unsupported", "no soportado", "not supported"),
    ("health.gap.timeout", "tiempo agotado", "timed out"),
    ("advisor.source.rules", "Reglas locales", "Local rules"),
    ("advisor.source.engine_stats", "Estadísticas del motor", "Engine statistics"),
    ("advisor.source.index_usage", "Uso de índices", "Index usage"),
    ("advisor.source.ai", "IA", "AI"),
    ("advisor.count.critical_one", "{count} crítica", "{count} critical"),
    ("advisor.count.critical_many", "{count} críticas", "{count} critical"),
    ("advisor.count.warning_one", "{count} aviso", "{count} warning"),
    ("advisor.count.warning_many", "{count} avisos", "{count} warnings"),
    ("advisor.count.info_one", "{count} informativa", "{count} informational"),
    ("advisor.count.info_many", "{count} informativas", "{count} informational"),
    ("advisor.confidence", "Confianza: {confidence}", "Confidence: {confidence}"),
    ("advisor.window", "Ventana {window}", "Window {window}"),
    ("advisor.sources_count", "{count} fuentes", "{count} sources"),
    // Optimizar: modelo
    ("advisor.kind.missing_index", "Índice ausente", "Missing index"),
    ("advisor.kind.unused_index", "Índice sin uso", "Unused index"),
    ("advisor.kind.repeated_query", "Consulta repetida", "Repeated query"),
    ("advisor.kind.slow_query", "Consulta lenta", "Slow query"),
    ("advisor.kind.no_pk", "Sin clave primaria", "No primary key"),
    ("advisor.kind.unused_predicate", "Predicado sin uso", "Unused predicate"),
    ("advisor.kind.stale_stats", "Estadísticas desactualizadas", "Stale statistics"),
    ("advisor.severity.critical", "Crítica", "Critical"),
    ("advisor.severity.warning", "Aviso", "Warning"),
    ("advisor.severity.info", "Informativa", "Informational"),
    ("advisor.confidence.high", "Alta", "High"),
    ("advisor.confidence.medium", "Media", "Medium"),
    ("advisor.confidence.low", "Baja", "Low"),
    // Optimizar: vista
    ("advisor.tauri_only", "El asesor solo está disponible dentro de la app Tauri.", "The advisor is only available inside the Tauri app."),
    ("advisor.copied", "Copiado", "Copied"),
    ("advisor.sql", "SQL propuesto", "Proposed SQL"),
    ("advisor.sql_hint", "Revisar antes de aplicar · nunca se ejecuta solo", "Review before applying · never runs on its own"),
    ("advisor.confidence_title", "Confianza del hallazgo", "Finding confidence"),
    ("advisor.scope", "Tabla y columnas: ", "Table and columns: "),
    ("advisor.evidence", "Evidencia", "Evidence"),
    ("advisor.open_title", "Abrir el SQL propuesto en el editor sin ejecutarlo", "Open the proposed SQL in the editor without running it"),
    ("advisor.no_sql", "Este hallazgo no propone SQL", "This finding proposes no SQL"),
    ("advisor.copy_title", "Copiar el SQL propuesto al portapapeles", "Copy the proposed SQL to the clipboard"),
    ("advisor.migration_soon", "Disponible con DDL/migraciones (F-09)", "Available with DDL/migrations (F-09)"),
    ("advisor.migration_aria", "Crear migración (disponible con DDL y migraciones, F-09)", "Create migration (available with DDL and migrations, F-09)"),
    ("advisor.migration", "Crear migración", "Create migration"),
    ("advisor.base", "Base", "Database"),
    ("advisor.loading_detail", "Leyendo métricas, esquema y consultas…", "Reading metrics, schema and queries…"),
    ("advisor.no_sources", "Sin fuentes", "No sources"),
    ("advisor.all_sources", "Todas las fuentes disponibles respondieron.", "All available sources responded."),
    ("advisor.ai_unavailable", "Análisis con IA no disponible", "AI analysis not available"),
    ("advisor.ai_unavailable_hint", "El informe de reglas locales sigue siendo válido; no se realizó ninguna llamada de red.", "The local rules report is still valid; no network call was made."),
    ("advisor.summary", "Resumen del informe", "Report summary"),
    ("advisor.findings", "Hallazgos", "Findings"),
    ("advisor.seq_scans", "Tablas con seq scans", "Tables with seq scans"),
    ("advisor.seq_scans_hint", "En hallazgos de índice ausente", "In missing-index findings"),
    ("advisor.unused_indexes", "Índices sin uso", "Unused indexes"),
    ("advisor.unused_indexes_hint", "Con idx_scan=0 en la ventana", "With idx_scan=0 in the window"),
    ("advisor.repeated", "Consultas repetidas", "Repeated queries"),
    ("advisor.repeated_hint", "Según las reglas de consultas", "According to the query rules"),
    ("advisor.no_data_title", "Ninguna fuente de datos respondió", "No data source responded"),
    ("advisor.no_data", "No hay métricas ni esquema suficientes para evaluar reglas. Revisa los huecos y vuelve a intentarlo.", "There are not enough metrics or schema to evaluate rules. Check the gaps and try again."),
    ("advisor.not_enough", "Sin datos suficientes", "Not enough data"),
    ("advisor.no_findings", "El informe no contiene hallazgos con evidencia en esta ventana.", "The report contains no findings with evidence in this window."),
    ("advisor.findings_aria", "Hallazgos del asesor", "Advisor findings"),
    ("advisor.sources_aria", "Fuentes y huecos del informe", "Report sources and gaps"),
    ("advisor.sources", "Fuentes", "Sources"),
    ("advisor.window_label", "Ventana temporal", "Time window"),
    ("advisor.analyze_ai", "Analizar con IA", "Analyze with AI"),
    ("advisor.analyze_ai_hint", "Opcional · las reglas locales siempre se calculan", "Optional · local rules are always computed"),
    ("advisor.sql_copied", "SQL copiado al portapapeles", "SQL copied to the clipboard"),
    // Copias: compuestos
    ("backup.error.confirm_restore", "Escribe «{name}» para confirmar la restauración.", "Type \"{name}\" to confirm the restore."),
    ("backup.confirm_prompt", "Escribe «{name}» para confirmar", "Type \"{name}\" to confirm"),
    // Copias: modelo
    ("backup.format.plain", "SQL plano", "Plain SQL"),
    ("backup.format.custom", "Personalizado de PostgreSQL", "PostgreSQL custom"),
    ("backup.format.sqlite", "Archivo SQLite", "SQLite file"),
    ("backup.content.schema", "Solo esquema", "Schema only"),
    ("backup.content.data", "Solo datos", "Data only"),
    ("backup.content.both", "Esquema y datos", "Schema and data"),
    ("backup.status.queued", "En cola", "Queued"),
    ("backup.status.running", "En curso", "Running"),
    ("backup.status.done", "Completado", "Completed"),
    ("backup.status.failed", "Falló", "Failed"),
    ("backup.status.cancelled", "Cancelado", "Cancelled"),
    ("backup.kind.backup", "Copia", "Backup"),
    ("backup.kind.restore", "Restauración", "Restore"),
    ("backup.detail.queued", "En espera de un hueco para arrancar.", "Waiting for a slot to start."),
    ("backup.detail.running", "El motor está trabajando en ello.", "The engine is working on it."),
    ("backup.detail.no_artifact", "Completado sin artefacto asociado.", "Completed with no associated artifact."),
    ("backup.detail.failed", "Falló sin detalle del motor.", "Failed with no detail from the engine."),
    ("backup.detail.cancelled", "Cancelado antes de terminar.", "Cancelled before finishing."),
    ("backup.error.path", "Indica la ruta del archivo.", "Enter the file path."),
    ("backup.error.path_chars", "La ruta contiene caracteres no válidos.", "The path contains invalid characters."),
    ("backup.error.path_file", "La ruta debe terminar en un nombre de archivo.", "The path must end in a file name."),
    ("backup.error.format", "El motor no admite el formato elegido.", "The engine does not support the chosen format."),
    ("backup.error.schema", "Indica el esquema que se copiará.", "Enter the schema to back up."),
    ("backup.error.tables", "Indica al menos una tabla.", "Enter at least one table."),
    ("backup.error.overwrite", "Confirma que se sobrescribirá el archivo existente.", "Confirm that the existing file will be overwritten."),
    ("backup.tool.postgres", "Falta pg_dump/pg_restore. Instala el cliente de PostgreSQL y asegúrate de que está en el PATH.", "pg_dump/pg_restore is missing. Install the PostgreSQL client and make sure it is on the PATH."),
    ("backup.tool.mysql", "Falta mysqldump/mysql. Instala el cliente de MySQL o MariaDB y asegúrate de que está en el PATH.", "mysqldump/mysql is missing. Install the MySQL or MariaDB client and make sure it is on the PATH."),
    ("backup.tool.sqlite", "Falta la herramienta de copia de SQLite. Instala sqlite3 o configura su ruta antes de reintentar.", "The SQLite backup tool is missing. Install sqlite3 or configure its path before retrying."),
    ("backup.tool.generic", "Falta la herramienta de copia del motor. Instálala y vuelve a intentarlo.", "The engine backup tool is missing. Install it and try again."),
    // Copias: vista
    ("backup.create", "Crear copia", "Create backup"),
    ("backup.restore", "Restaurar", "Restore"),
    ("backup.history.tauri_only", "El historial solo está disponible dentro de la app Tauri.", "History is only available inside the Tauri app."),
    ("backup.tool.missing", "Falta la herramienta de copia", "The backup tool is missing"),
    ("backup.path", "Ruta", "Path"),
    ("backup.created", "Creado", "Created"),
    ("backup.copy_path", "Copiar ruta", "Copy path"),
    ("backup.tauri_only", "Las copias solo están disponibles dentro de la app Tauri.", "Backups are only available inside the Tauri app."),
    ("backup.restore.tauri_only", "Las restauraciones solo están disponibles dentro de la app Tauri.", "Restores are only available inside the Tauri app."),
    ("backup.target_file", "Archivo de base de datos de destino (opcional)", "Target database file (optional)"),
    ("backup.target_db", "Base de datos de destino (opcional)", "Target database (optional)"),
    ("backup.scope", "Qué copiar", "What to back up"),
    ("backup.tables", "Tablas (separadas por comas o espacios)", "Tables (separated by commas or spaces)"),
    ("backup.tables_hint", "Solo se incluirán las tablas nombradas.", "Only the named tables will be included."),
    ("backup.content", "Contenido", "Content"),
    ("backup.format", "Formato", "Format"),
    ("backup.format_aria", "Formato de la copia", "Backup format"),
    ("backup.destination", "Ruta de destino", "Destination path"),
    ("backup.destination_hint", "Escribe la ruta completa del archivo; todavía no hay selector nativo.", "Type the full file path; there is no native picker yet."),
    ("backup.overwrite", "Sobrescribir si el archivo ya existe", "Overwrite if the file already exists"),
    ("backup.overwrite_hint", "Se reemplazará el archivo de destino si ya existe. Esta acción no se puede deshacer.", "The target file will be replaced if it already exists. This action cannot be undone."),
    ("backup.overwrite_confirm", "Confirmo que quiero sobrescribir el archivo", "I confirm I want to overwrite the file"),
    ("backup.creating", "Creando copia…", "Creating backup…"),
    ("backup.retry", "Reintentar copia", "Retry backup"),
    ("backup.source", "Archivo de copia", "Backup file"),
    ("backup.source_hint", "Ruta del artefacto que se va a restaurar; todavía no hay selector nativo.", "Path of the artifact to restore; there is no native picker yet."),
    ("backup.file_format", "Formato del archivo", "File format"),
    ("backup.restore.destructive", "Restauración destructiva", "Destructive restore"),
    ("backup.restore.destructive_hint", "Restaurar reemplaza el contenido actual de la base de datos. Revisa el archivo y el destino antes de continuar.", "Restoring replaces the current database content. Check the file and the target before continuing."),
    ("backup.restore.read_only_hint", "La conexión está en solo lectura (por ejemplo, producción). La confirmación tipada evita restauraciones accidentales.", "The connection is read only (for example, production). Typed confirmation prevents accidental restores."),
    ("backup.restoring", "Restaurando…", "Restoring…"),
    ("backup.restore.retry", "Reintentar restauración", "Retry restore"),
    ("backup.history.empty", "Sin copias registradas para esta conexión.", "No backups recorded for this connection."),
    ("backup.date", "Fecha", "Date"),
    ("backup.use_for_restore", "Usar para restaurar", "Use to restore"),
    ("backup.history.refresh", "Actualizar historial", "Refresh history"),
    ("backup.title_prefix", "Copias · ", "Backups · "),
    ("backup.close", "Cerrar copias", "Close backups"),
    // Historial: compuestos
    ("history.risk.read_one", "{count} lectura", "{count} read"),
    ("history.risk.read_many", "{count} lecturas", "{count} reads"),
    ("history.risk.write_one", "{count} escritura", "{count} write"),
    ("history.risk.write_many", "{count} escrituras", "{count} writes"),
    ("history.risk.destructive_one", "{count} destructiva", "{count} destructive"),
    ("history.risk.destructive_many", "{count} destructivas", "{count} destructive"),
    ("history.page.empty", "Sin entradas", "No entries"),
    ("history.page.summary", "Página {page} de {pages} · {total} entradas", "Page {page} of {pages} · {total} entries"),
    ("history.error.name_long", "El nombre no puede superar los {max} caracteres.", "The name cannot exceed {max} characters."),
    ("history.cleared_connection", "Historial de «{connection}» limpiado.", "History of \"{connection}\" cleared."),
    // Historial: modelo
    ("history.kind.read", "Lectura", "Read"),
    ("history.kind.write", "Escritura", "Write"),
    ("history.outcome.success", "Éxito", "Success"),
    ("history.error.name", "Ponle un nombre a la consulta.", "Give the query a name."),
    ("history.error.name_chars", "El nombre contiene caracteres no válidos.", "The name contains invalid characters."),
    ("history.error.no_sql", "No hay SQL que guardar.", "There is no SQL to save."),
    ("history.no_actions", "Sin acciones en esta página", "No actions on this page"),
    // Historial: vista
    ("history.saved.tauri_only", "Las consultas guardadas solo están disponibles dentro de la app Tauri.", "Saved queries are only available inside the Tauri app."),
    ("history.audit.tauri_only", "La auditoría solo está disponible dentro de la app Tauri.", "The audit is only available inside the Tauri app."),
    ("history.clear.tauri_only", "Solo se puede limpiar el historial dentro de la app Tauri.", "History can only be cleared inside the Tauri app."),
    ("history.cleared_all", "Historial completo limpiado.", "Full history cleared."),
    ("history.delete.tauri_only", "Solo se pueden borrar consultas guardadas dentro de la app Tauri.", "Saved queries can only be deleted inside the Tauri app."),
    ("history.deleted", "Consulta guardada borrada.", "Saved query deleted."),
    ("history.save.tauri_only", "Guardar consultas solo está disponible dentro de la app Tauri.", "Saving queries is only available inside the Tauri app."),
    ("history.saved_notice", "Consulta guardada.", "Query saved."),
    ("history.clipboard_unavailable", "No se pudo acceder al portapapeles.", "Could not access the clipboard."),
    ("history.copied", "Consulta copiada al portapapeles.", "Query copied to the clipboard."),
    ("history.copy_failed", "No se pudo copiar al portapapeles.", "Could not copy to the clipboard."),
    ("history.sql_pending", "El SQL quedará pendiente en el editor hasta que abras una base.", "The SQL will wait in the editor until you open a database."),
    ("history.col.duration", "Duración", "Duration"),
    ("history.col.status", "Estado", "Status"),
    ("history.save_ellipsis", "Guardar…", "Save…"),
    ("history.clear", "Limpiar historial", "Clear history"),
    ("history.save_current_title", "Guarda el SQL que hay ahora en el editor", "Save the SQL currently in the editor"),
    ("history.save_current_disabled", "Abre una base y escribe SQL para guardarlo", "Open a database and write SQL to save it"),
    ("history.save_current", "Guardar consulta actual", "Save current query"),
    ("history.saved.unavailable", "Consultas guardadas no disponibles", "Saved queries not available"),
    ("history.saved.loading", "Cargando consultas guardadas…", "Loading saved queries…"),
    ("history.saved.no_data", "Sin datos de consultas guardadas.", "No saved query data."),
    ("history.saved.empty", "Aún no has guardado consultas. Usa «Guardar…» en el historial o guarda el SQL actual.", "You have not saved any queries yet. Use \"Save…\" in the history or save the current SQL."),
    ("history.saved.filter_empty", "Ninguna consulta guardada coincide con el filtro.", "No saved query matches the filter."),
    ("history.col.folder", "Carpeta", "Folder"),
    ("history.col.updated", "Actualizada", "Updated"),
    ("history.col.tags", "Etiquetas", "Tags"),
    ("history.delete_question", "¿Borrar?", "Delete?"),
    ("history.delete_yes", "Sí, borrar", "Yes, delete"),
    ("history.audit.unavailable", "Auditoría no disponible", "Audit not available"),
    ("history.audit.loading", "Cargando auditoría…", "Loading audit…"),
    ("history.audit.no_data", "Sin datos de auditoría.", "No audit data."),
    ("history.audit.empty", "La auditoría está vacía: no hay acciones registradas.", "The audit is empty: no actions recorded."),
    ("history.col.action", "Acción", "Action"),
    ("history.col.outcome", "Resultado", "Outcome"),
    ("history.no_connection", "Sin conexión asociada", "No associated connection"),
    ("history.save_dialog", "Guardar consulta", "Save query"),
    ("history.field.folder", "Carpeta (opcional)", "Folder (optional)"),
    ("history.field.tags", "Etiquetas (separadas por comas)", "Tags (comma-separated)"),
    ("history.field.tags_placeholder", "ventas, semanal", "sales, weekly"),
    ("history.save_hint", "Se guardará el SQL indicado. Guardar no ejecuta la consulta.", "The given SQL will be saved. Saving does not run the query."),
    // Redis: compuestos
    ("redis.scan.complete", "recorrido completo", "full scan"),
    ("redis.scan.cursor", "cursor {cursor}", "cursor {cursor}"),
    ("redis.scan.duplicates", " · {count} repetidas", " · {count} duplicates"),
    ("redis.scan.status", "{keys} claves · {scanned} examinadas · {state}{duplicates}", "{keys} keys · {scanned} scanned · {state}{duplicates}"),
    ("redis.scan.meta", "{keys} claves · {scanned} examinadas", "{keys} keys · {scanned} scanned"),
    ("redis.scan.discarded", " · {count} repetidas descartadas", " · {count} duplicates discarded"),
    ("redis.scan.more", " · quedan más páginas", " · more pages left"),
    // Redis: modelo
    ("redis.no_ttl", "sin TTL", "no TTL"),
    ("redis.type.list", "Lista", "List"),
    ("redis.type.none", "Ninguna", "None"),
    ("redis.type.unknown", "Desconocido", "Unknown"),
    // Redis: vista
    ("redis.pane.keys", "Claves", "Keys"),
    ("redis.pane.inspector", "Inspector", "Inspector"),
    ("redis.pane.console", "Consola", "Console"),
    ("redis.read_only_blocked", "El perfil es de solo lectura: los comandos de escritura están bloqueados.", "The profile is read only: write commands are blocked."),
    ("redis.destructive_confirm", "Este comando es destructivo: marca la confirmación antes de enviarlo.", "This command is destructive: tick the confirmation before sending it."),
    ("redis.engine_confirm", "El motor exige confirmación explícita para este comando.", "The engine requires explicit confirmation for this command."),
    ("redis.read_only_rejected", "El perfil es de solo lectura y el motor rechazó el comando.", "The profile is read only and the engine rejected the command."),
    ("redis.hash_aria", "Campos y valores del hash", "Hash fields and values"),
    ("redis.field", "Campo", "Field"),
    ("redis.value", "Valor", "Value"),
    ("redis.list_aria", "Índices y valores de la lista", "List indexes and values"),
    ("redis.index", "Índice", "Index"),
    ("redis.zset_aria", "Puntuaciones y miembros del sorted set", "Sorted set scores and members"),
    ("redis.member", "Miembro", "Member"),
    ("redis.entry_fields", "Campos de la entrada", "Entry fields"),
    ("redis.key_missing", "La clave no existe o ya expiró.", "The key does not exist or has expired."),
    ("redis.searching", "Buscando claves…", "Searching keys…"),
    ("redis.response_placeholder", "La respuesta aparecerá aquí.", "The response will appear here."),
    ("redis.no_commands", "Sin comandos todavía.", "No commands yet."),
    ("redis.back", "Mapa", "Map"),
    ("redis.engine", "Motor Redis", "Redis engine"),
    ("redis.panes", "Paneles de Redis", "Redis panels"),
    ("redis.keys_aria", "Claves de Redis", "Redis keys"),
    ("redis.pattern", "Patrón de claves", "Key pattern"),
    ("redis.search", "Buscar", "Search"),
    ("redis.refresh_title", "Refrescar las claves desde el principio", "Refresh the keys from the start"),
    ("redis.no_keys", "No hay claves para este patrón. Prueba con * o cambia el filtro.", "No keys for this pattern. Try * or change the filter."),
    ("redis.key", "Clave", "Key"),
    ("redis.load_more", "Cargar más", "Load more"),
    ("redis.inspector_aria", "Inspector de la clave", "Key inspector"),
    ("redis.reading_key", "Leyendo la clave…", "Reading the key…"),
    ("redis.select_key", "Selecciona una clave para ver su tipo, TTL y valor.", "Select a key to see its type, TTL and value."),
    ("redis.no_value", "Sin valor cargado.", "No value loaded."),
    ("redis.console_aria", "Consola de Redis", "Redis console"),
    ("redis.read_only_profile", "Perfil de solo lectura: solo se envían comandos de lectura.", "Read-only profile: only read commands are sent."),
    ("redis.command_history", "Historial de comandos", "Command history"),
    ("redis.command", "Comando Redis", "Redis command"),
    ("redis.command_placeholder", "GET clave", "GET key"),
    ("redis.read_only_command", "Solo lectura: este comando no se puede enviar.", "Read only: this command cannot be sent."),
    ("redis.confirm_destructive", "Confirmo que este comando es destructivo y quiero ejecutarlo.", "I confirm this command is destructive and I want to run it."),
    ("redis.type_name", "Escribe el nombre de la conexión para confirmar:", "Type the connection name to confirm:"),
    // Varios: iconos, separadores, historial y datos
    ("icon.server", "Servidor", "Server"),
    ("icon.shop", "Tienda", "Shop"),
    ("icon.web", "Web", "Web"),
    ("icon.flask", "Pruebas", "Testing"),
    ("icon.star", "Favorita", "Favorite"),
    ("icon.company", "Empresa", "Company"),
    ("icon.lock", "Segura", "Secure"),
    ("icon.chart", "Métricas", "Metrics"),
    ("wizard.look_title", "Color e icono de {name}", "Color and icon of {name}"),
    ("resize.editor", "Redimensionar el editor y los resultados", "Resize the editor and the results"),
    ("resize.assistant", "Redimensionar el asistente", "Resize the assistant"),
    ("health.spark.summary", "{label}: {count} muestras, mínimo {min}, máximo {max}, última {last}", "{label}: {count} samples, minimum {min}, maximum {max}, last {last}"),
    ("tree.read_only", "solo lectura", "read only"),
    ("history.clear_failed", "No se pudo limpiar: {message}", "Could not clear: {message}"),
    ("history.delete_failed", "No se pudo borrar: {message}", "Could not delete: {message}"),
    ("history.save_as", "Guardar como consulta: {sql}", "Save as query: {sql}"),
    ("history.created", "Creada: {date}", "Created: {date}"),
    ("history.copy_query", "Copiar la consulta: {name}", "Copy the query: {name}"),
    ("history.delete_query", "Borrar la consulta: {name}", "Delete the query: {name}"),
    ("history.risk_summary", "Riesgo en esta página: {summary}", "Risk on this page: {summary}"),
    ("timeline.skipped_reason", "no ejecutada", "not run"),
    ("data.apply_cell_first", "Pulsa Enter para aplicar la celda antes de aplicar la fila.", "Press Enter to apply the cell before applying the row."),
    ("data.cell.edit_aria", "Editar {column} de la fila {number}, {kind}", "Edit {column} of row {number}, {kind}"),
    ("data.row.delete_badge", "borrar", "delete"),
    ("data.grid_aria", "Datos de {table}", "Data of {table}"),
    ("redis.console_hint", "Enter ejecuta · Esc limpia la selección", "Enter runs · Esc clears the selection"),
    // IPC: errores locales
    ("ipc.tauri_only", "El motor solo está disponible dentro de la app Tauri", "The engine is only available inside the Tauri app"),
    ("ipc.unknown", "El motor devolvió un error inesperado", "The engine returned an unexpected error"),
    ("ipc.no_window", "No hay ventana disponible", "No window available"),
    ("ipc.invoke", "El motor no devolvió una promesa", "The engine did not return a promise"),
    ("ipc.encode", "No se pudo preparar la petición", "The request could not be prepared"),
    ("ipc.window_tauri_only", "Abrir una ventana de consulta solo está disponible dentro de la app Tauri", "Opening a query window is only available inside the Tauri app"),
    ("ipc.channel", "Tauri no devolvió un identificador de canal", "Tauri did not return a channel identifier"),
];

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn f_13_spanish_and_english_dictionaries_cover_the_chrome() {
        for key in [
            "settings.title",
            "settings.tab.general",
            "settings.tab.editor",
            "palette.title",
            "action.run_query",
            "query.execute",
            "topbar.history",
            "topbar.sidebar_hide",
            "topbar.sidebar_show",
            "sidebar.connections",
            "onboarding.title",
            "onboarding.step.summary",
            "settings.onboarding.reset",
        ] {
            assert_ne!(translate(Language::Es, key), key, "falta es:{key}");
            assert_ne!(translate(Language::En, key), key, "falta en:{key}");
        }
        assert_eq!(translate(Language::Es, "query.execute"), "Ejecutar");
        assert_eq!(translate(Language::En, "query.execute"), "Run");
        assert_eq!(translate(Language::En, "settings.title"), "Settings");
    }

    #[test]
    fn f_13_unknown_keys_fall_back_to_the_key() {
        assert_eq!(translate(Language::Es, "no.existe"), "no.existe");
        assert_eq!(translate(Language::En, "no.existe"), "no.existe");
        // El nombre de cada idioma se muestra en su propia lengua.
        assert_eq!(translate(Language::En, "common.spanish"), "Español");
    }

    #[test]
    fn f_13_language_codes_are_safe_against_unknown_payloads() {
        assert_eq!(Language::from_code("en"), Language::En);
        assert_eq!(Language::from_code("EN-us"), Language::En);
        assert_eq!(Language::from_code("es"), Language::Es);
        assert_eq!(Language::from_code("fr"), Language::Es);
        assert_eq!(Language::from_code(""), Language::Es);
        assert_eq!(Language::En.code(), "en");
        assert_eq!(Language::Es.code(), "es");
    }

    #[test]
    fn f_13_placeholders_are_replaced_without_touching_the_dictionary() {
        let text = tf("sidebar.delete_confirm", &[("name", "tienda")]);
        assert!(text.contains("tienda"));
        assert!(!text.contains("{name}"));
        assert!(translate(Language::Es, "sidebar.delete_confirm").contains("{name}"));
    }

    /* #73: cobertura del diccionario ------------------------------------------------- */

    fn placeholders(text: &str) -> BTreeSet<&str> {
        let mut found = BTreeSet::new();
        let mut rest = text;
        while let Some(start) = rest.find('{') {
            let Some(end) = rest[start..].find('}') else {
                break;
            };
            found.insert(&rest[start + 1..start + end]);
            rest = &rest[start + end + 1..];
        }
        found
    }

    #[test]
    fn f_73_every_key_exists_in_both_languages_with_the_same_placeholders() {
        let mut seen = BTreeSet::new();
        for (key, es, en) in DICTIONARY {
            assert!(seen.insert(*key), "clave duplicada: {key}");
            assert!(!key.trim().is_empty(), "clave vacía");
            assert!(!es.trim().is_empty(), "falta es:{key}");
            assert!(!en.trim().is_empty(), "falta en:{key}");
            assert_eq!(
                placeholders(es),
                placeholders(en),
                "marcadores distintos en es/en: {key}"
            );
            assert_eq!(translate(Language::Es, key), *es);
            assert_eq!(translate(Language::En, key), *en);
        }
        assert!(DICTIONARY.len() > 1_000, "el diccionario cubre toda la UI");
    }

    /// Literales de cadena de un fuente Rust (sin comentarios y sin el módulo de tests),
    /// con el texto de la línea en la que empiezan.
    fn string_literals(source: &str) -> Vec<(String, &str)> {
        let code = source.split("#[cfg(test)]").next().unwrap_or(source);
        let chars: Vec<(usize, char)> = code.char_indices().collect();
        let line_of = |offset: usize| {
            let start = code[..offset].rfind('\n').map_or(0, |index| index + 1);
            let end = code[offset..]
                .find('\n')
                .map_or(code.len(), |index| offset + index);
            &code[start..end]
        };
        let mut found = Vec::new();
        let mut index = 0;
        while index < chars.len() {
            let (offset, character) = chars[index];
            let next = chars.get(index + 1).map(|(_, next)| *next);
            match character {
                '/' if next == Some('/') => {
                    while index < chars.len() && chars[index].1 != '\n' {
                        index += 1;
                    }
                }
                '\'' => {
                    // Literal de carácter (`'a'`, `'\n'`, `'"'`) o lifetime (`'static`).
                    if next == Some('\\') {
                        index += 2;
                        while index < chars.len() && chars[index].1 != '\'' {
                            index += 1;
                        }
                        index += 1;
                    } else if chars.get(index + 2).map(|(_, c)| *c) == Some('\'') {
                        index += 3;
                    } else {
                        index += 1;
                    }
                }
                '"' => {
                    let mut text = String::new();
                    index += 1;
                    while index < chars.len() && chars[index].1 != '"' {
                        if chars[index].1 == '\\' {
                            index += 1;
                            if chars.get(index).map(|(_, c)| *c) == Some('\n') {
                                // Continuación de línea: se salta la sangría siguiente.
                                while chars.get(index + 1).is_some_and(|(_, c)| c.is_whitespace()) {
                                    index += 1;
                                }
                            } else if let Some((_, escaped)) = chars.get(index) {
                                text.push(*escaped);
                            }
                        } else {
                            text.push(chars[index].1);
                        }
                        index += 1;
                    }
                    found.push((text, line_of(offset)));
                    index += 1;
                }
                _ => index += 1,
            }
        }
        found
    }

    fn ui_sources() -> Vec<(String, String)> {
        fn walk(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
            let mut entries: Vec<_> = std::fs::read_dir(dir)
                .expect("lee src/")
                .flatten()
                .map(|entry| entry.path())
                .collect();
            entries.sort();
            for path in entries {
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|extension| extension == "rs") {
                    let source = std::fs::read_to_string(&path).expect("lee el fuente");
                    out.push((path.display().to_string(), source));
                }
            }
        }
        let mut out = Vec::new();
        walk(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut out,
        );
        out
    }

    /// Fuentes de la interfaz que deben pasar por el diccionario. Quedan fuera los datos de
    /// demostración, el propio diccionario y el estado del mapa (#77), que solo guarda un
    /// centinela de datos.
    fn translated_sources() -> Vec<(String, String)> {
        ui_sources()
            .into_iter()
            .filter(|(path, _)| {
                let path = path.replace('\\', "/");
                !path.contains("/ipc/demo")
                    && !path.ends_with("/i18n.rs")
                    && !path.ends_with("/map/state.rs")
            })
            .collect()
    }

    /// Prefijos de clave que solo usa la interfaz (otros, como `data.` o `ipc.`, también
    /// nombran códigos de error del núcleo).
    const UI_PREFIXES: &[&str] = &[
        "action",
        "advisor",
        "app",
        "assistant",
        "common",
        "ddl",
        "detached",
        "editor",
        "erd",
        "grid",
        "history",
        "icon",
        "map",
        "migration",
        "onboarding",
        "palette",
        "query",
        "resize",
        "server_status",
        "settings",
        "sidebar",
        "timeline",
        "topbar",
        "tree",
        "wizard",
    ];

    #[test]
    fn f_73_every_key_used_by_the_ui_exists_in_the_dictionary() {
        let mut missing = Vec::new();
        for (path, source) in translated_sources() {
            let code = source.split("#[cfg(test)]").next().unwrap_or(&source);
            // Llamadas directas: `t("…")` y `tf("…", …)`, también partidas en varias líneas.
            for call in ["t(", "tf("] {
                for (start, _) in code.match_indices(call) {
                    let before = code[..start].chars().next_back();
                    if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.') {
                        continue;
                    }
                    let rest = code[start + call.len()..].trim_start();
                    let Some(rest) = rest.strip_prefix('"') else {
                        continue;
                    };
                    let key = &rest[..rest.find('"').unwrap_or(0)];
                    if !index().contains_key(key) {
                        missing.push(format!("{path}: {key}"));
                    }
                }
            }
            // Claves guardadas en tablas o props (`LEGEND`, `label="resize.…"`…).
            for (literal, _) in string_literals(&source) {
                let looks_like_key = literal.contains('.')
                    && !literal.contains(' ')
                    && literal.chars().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.'
                    })
                    && UI_PREFIXES
                        .iter()
                        .any(|prefix| literal.split('.').next() == Some(prefix));
                if looks_like_key && !index().contains_key(literal.as_str()) {
                    missing.push(format!("{path}: {literal}"));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "claves sin traducir:\n{}",
            missing.join("\n")
        );
    }

    /// Llamadas a `t(…)` pegadas a una etiqueta de `view!` sin llaves: Leptos las pinta tal cual.
    fn literal_calls(code: &str) -> Vec<String> {
        let mut found = Vec::new();
        for call in ["t(\"", "tf(\""] {
            for (start, _) in code.match_indices(call) {
                let before = &code[..start];
                let glued = before.ends_with('}') || before.ends_with('>');
                let own_line = before.trim_end_matches([' ', '\n']);
                let after_tag = own_line.len() < before.len()
                    && before[own_line.len()..].contains('\n')
                    && own_line.ends_with('>')
                    && !own_line.ends_with("=>")
                    && !own_line.ends_with("->");
                if glued || after_tag {
                    found.push(code[start..].chars().take(40).collect());
                }
            }
        }
        found
    }

    /// F-73: `<p>t("clave")</p>` enseña el código en pantalla; hace falta `{…}`.
    #[test]
    fn f_73_translation_calls_in_views_are_inside_braces() {
        assert_eq!(literal_calls("<p>{icon()}t(\"a.b\")</p>").len(), 1);
        assert_eq!(literal_calls("<p>\n    t(\"a.b\")\n</p>").len(), 1);
        assert!(literal_calls("<p>{t(\"a.b\")}</p>").is_empty());
        assert!(literal_calls("match x { _ =>\n t(\"a.b\") }").is_empty());
        for (path, source) in translated_sources() {
            let code = source.split("#[cfg(test)]").next().unwrap_or(&source);
            assert_eq!(literal_calls(code), Vec::<String>::new(), "{path}");
        }
    }

    /// Texto en español escrito a mano: tildes, eñes, signos de apertura o palabras
    /// funcionales en una frase. Los datos que deben quedarse en español (centinelas,
    /// sinónimos de búsqueda) se marcan en su línea con `i18n-ignore`.
    fn looks_spanish(text: &str) -> bool {
        const WORDS: &[&str] = &[
            "de", "del", "la", "el", "los", "las", "para", "con", "sin", "una", "que", "en", "y",
            "por", "se", "no", "es",
        ];
        if text.chars().any(|c| "áéíóúñÁÉÍÓÚÑ¿¡".contains(c)) {
            return true;
        }
        // Palabras de verdad: separadas por espacios, sin llaves, guiones ni subrayados.
        let words: Vec<&str> = text
            .split_whitespace()
            .map(|token| token.trim_matches(|c: char| ",.;:!?…«»()\"'".contains(c)))
            .filter(|word| !word.is_empty() && word.chars().all(char::is_alphabetic))
            .collect();
        words.len() >= 2
            && words
                .iter()
                .any(|word| WORDS.contains(&word.to_lowercase().as_str()))
    }

    #[test]
    fn f_73_views_have_no_hardcoded_spanish_outside_the_dictionary() {
        let mut offenders = Vec::new();
        for (path, source) in translated_sources() {
            for (literal, line) in string_literals(&source) {
                if line.contains("i18n-ignore") || !looks_spanish(&literal) {
                    continue;
                }
                offenders.push(format!("{path}: «{literal}»"));
            }
        }
        assert!(
            offenders.is_empty(),
            "texto en español sin pasar por t():\n{}",
            offenders.join("\n")
        );
    }

    #[test]
    fn f_73_the_scanner_finds_spanish_and_ignores_keys_and_code() {
        let source = "fn a() { let _ = \"Cerrar el panel\"; let _ = t(\"common.close\"); }\n\
                      // \"comentario de código\"\n\
                      const C: char = '\"'; const K: &str = \"map.legend\";\n";
        let literals: Vec<String> = string_literals(source)
            .into_iter()
            .map(|(text, _)| text)
            .collect();
        assert_eq!(literals, ["Cerrar el panel", "common.close", "map.legend"]);
        assert!(looks_spanish("Cerrar el panel"));
        assert!(looks_spanish("Leyendo catálogo…"));
        assert!(!looks_spanish("map.legend"));
        assert!(!looks_spanish("query-grid__sort"));
        assert!(!looks_spanish("SELECT * FROM t"));
    }

    /* #73: la señal de idioma nunca se libera --------------------------------------- */

    #[test]
    fn f_73_language_signal_survives_the_screen_that_first_read_it() {
        // La primera lectura ocurre dentro de una pantalla que luego se desmonta: antes, el
        // `RwSignal` quedaba ligado a ese dueño y el siguiente `t()` hacía pánico.
        let screen = Owner::new();
        screen.with(|| assert_eq!(t("common.close"), "Cerrar"));
        screen.cleanup();
        drop(screen);

        set_language("en");
        assert_eq!(language(), Language::En);
        assert_eq!(t("common.close"), "Close");
        assert_eq!(language_untracked(), Language::En);

        let other = Owner::new();
        other.with(|| set_language("es"));
        other.cleanup();
        assert_eq!(t("common.close"), "Cerrar");
    }
}
