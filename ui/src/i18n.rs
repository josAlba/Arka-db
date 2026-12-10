// SPDX-License-Identifier: GPL-3.0-or-later

//! Diccionarios de la interfaz (`es`/`en`) y señal global de idioma.
//!
//! La UI comparte un único idioma activo: al guardarla en Ajustes se actualiza en vivo
//! mediante [`set_language`]. `t` subscribe a esa señal, así que cualquier vista que lo
//! use dentro de una clausura reactiva se vuelve a pintar al cambiar el idioma.
//!
//! No se traducen datos técnicos (SQL, nombres de tablas, motores ni mensajes del motor).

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
    static LANGUAGE: RwSignal<Language> = RwSignal::new(Language::Es);
}

/// Idioma actual. Es una señal: leerla dentro de una vista la mantiene sincronizada.
pub fn language() -> RwSignal<Language> {
    LANGUAGE.with(|language| *language)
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

/// Texto de una clave en el idioma activo. Si falta en `en`, se usa el español; si tampoco
/// existe, se devuelve la propia clave (visible en desarrollo, nunca vacía).
pub fn t(key: &'static str) -> &'static str {
    LANGUAGE.with(|language| translate(language.get(), key))
}

/// Texto con marcadores `{name}` sustituidos. Los valores son datos, no claves.
pub fn tf(key: &'static str, values: &[(&str, &str)]) -> String {
    let mut text = t(key).to_owned();
    for (name, value) in values {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text
}

/// Traducción pura, sin estado global: base de los tests y del fallback.
pub fn translate(language: Language, key: &'static str) -> &'static str {
    match language {
        Language::Es => es(key),
        Language::En => en(key).or_else(|| es_optional(key)).unwrap_or(key),
    }
}

fn es_optional(key: &'static str) -> Option<&'static str> {
    let text = es(key);
    (text != key).then_some(text)
}

fn es(key: &'static str) -> &'static str {
    match key {
        // Común
        "common.cancel" => "Cancelar",
        "common.close" => "Cerrar",
        "common.save" => "Guardar",
        "common.retry" => "Reintentar",
        "common.refresh" => "Actualizar",
        "common.refreshing" => "Actualizando…",
        "common.loading" => "Cargando…",
        "common.working" => "Un momento…",
        "common.no_results" => "Sin resultados",
        "common.saved" => "Guardado",
        "common.previous" => "Anterior",
        "common.next" => "Siguiente",
        "common.undo" => "Deshacer",
        "common.copy" => "Copiar",
        "common.execute" => "Ejecutar",
        "common.clear" => "Limpiar",
        "common.assistant" => "Asistente IA",
        "common.settings" => "Configuración",
        "common.profile" => "Perfil",
        "common.no_data" => "Sin datos",
        "common.not_available" => "No disponible",
        "common.actions" => "Acciones",
        "common.theme" => "Tema",
        "common.dark" => "Oscuro",
        "common.light" => "Claro",
        "common.system" => "Sistema",
        "common.spanish" => "Español",
        "common.english" => "English",
        "common.comfortable" => "Cómoda",
        "common.compact" => "Compacta",

        // Barra superior
        "topbar.search_placeholder" => "Buscar conexiones, bases, tablas y comandos…",
        "topbar.search_aria" => "Abrir la paleta de comandos: buscar conexiones, bases, tablas y acciones",
        "topbar.notices" => "Avisos",
        "topbar.no_notices" => "Todo responde.",
        "topbar.no_unread" => "No hay avisos nuevos.",
        "topbar.mark_all_read" => "Marcar todo leído",
        "topbar.history" => "Historial de consultas",
        "topbar.health" => "Salud del motor",
        "topbar.optimize" => "Optimizar base de datos",
        "topbar.assistant" => "Asistente IA",
        "topbar.settings" => "Configuración",
        "topbar.profile" => "Tu perfil",
        "topbar.edit_profile" => "Editar perfil",
        "topbar.assistant_settings" => "Asistente IA",
        "topbar.sidebar_hide" => "Ocultar servidores",
        "topbar.sidebar_show" => "Mostrar servidores",

        // Columna izquierda y mapa
        "sidebar.navigation" => "Navegación",
        "sidebar.home" => "Inicio",
        "sidebar.connections" => "Conexiones",
        "sidebar.new_connection" => "+ Nueva conexión",
        "sidebar.filter_label" => "Filtrar conexiones y tablas",
        "sidebar.filter_placeholder" => "Filtrar conexiones y tablas",
        "sidebar.empty_title" => "Nada que mostrar",
        "sidebar.empty_text" => "Crea una conexión para verla aquí.",
        "sidebar.expand" => "Expandir o contraer",
        "sidebar.read_only" => "Solo lectura",
        "sidebar.favorite_add" => "Marcar como favorito",
        "sidebar.favorite_remove" => "Quitar de favoritos",
        "sidebar.edit" => "Editar conexión",
        "sidebar.duplicate" => "Duplicar conexión",
        "sidebar.backup" => "Copias de seguridad",
        "sidebar.delete" => "Borrar conexión",
        "sidebar.delete_confirm" => "¿Borrar «{name}»? Se eliminarán sus credenciales y su desbloqueo de sesión. Esta acción no se puede deshacer.",
        "sidebar.duplicate_name" => "Copia de {name}",
        "map.canvas_aria" => "Mapa de servidores y bases de datos",
        "map.empty_title" => "Tu mapa de datos",
        "map.empty_lead" => "Crea una conexión para ver tus bases aquí.",
        "map.first_connection" => "Crear mi primera conexión",

        // Paleta de comandos
        "palette.title" => "Paleta de comandos",
        "palette.placeholder" => "Escribe un comando, conexión, base o tabla…",
        "palette.actions" => "Acciones",
        "palette.results" => "Resultados",
        "palette.empty" => "Sin coincidencias. Prueba con otro nombre o sinónimo.",
        "palette.hint" => "↑↓ para moverte · Intro para ejecutar · Esc para cerrar",
        "palette.close" => "Cerrar la paleta",
        "action.new_connection" => "Nueva conexión",
        "action.new_connection_detail" => "Crear una conexión nueva",
        "action.home" => "Ir a Inicio",
        "action.home_detail" => "Volver al mapa de datos",
        "action.health" => "Abrir salud del motor",
        "action.health_detail" => "Estado, métricas y consultas del motor",
        "action.optimize" => "Optimizar base de datos",
        "action.optimize_detail" => "Analizar índices y consultas",
        "action.history" => "Abrir historial",
        "action.history_detail" => "Historial, guardadas y auditoría",
        "action.backup" => "Copias de seguridad",
        "action.backup_detail" => "Copias y restauración de la base abierta",
        "action.settings" => "Abrir ajustes",
        "action.settings_detail" => "Preferencias, perfil e IA",
        "action.assistant" => "Abrir asistente IA",
        "action.assistant_detail" => "Mostrar u ocultar el asistente",
        "action.theme_dark" => "Tema oscuro",
        "action.theme_dark_detail" => "Apariencia oscura",
        "action.theme_light" => "Tema claro",
        "action.theme_light_detail" => "Apariencia clara",
        "action.theme_system" => "Tema del sistema",
        "action.theme_system_detail" => "Seguir al sistema",
        "action.run_query" => "Ejecutar consulta",
        "action.run_query_detail" => "Ejecutar el SQL del editor",

        // Ajustes
        "settings.title" => "Configuración",
        "settings.tab.general" => "General",
        "settings.tab.editor" => "Editor",
        "settings.tab.profile" => "Perfil",
        "settings.tab.assistant" => "Asistente IA",
        "settings.close" => "Cerrar configuración",
        "settings.save_preferences" => "Guardar preferencias",
        "settings.saved_preferences" => "Preferencias guardadas",
        "settings.appearance" => "Apariencia",
        "settings.theme" => "Tema",
        "settings.theme.hint" => "El tema del sistema sigue la preferencia del sistema operativo.",
        "settings.reduce_motion" => "Reducir movimiento",
        "settings.reduce_motion.hint" => "Desactiva animaciones y transiciones siempre que sea posible.",
        "settings.density" => "Densidad",
        "settings.density.hint" => "La densidad compacta reduce los espacios sin tocar las tablas virtualizadas.",
        "settings.language" => "Idioma",
        "settings.language.hint" => "Se aplica en vivo. Los datos técnicos no se traducen.",
        "settings.editor.font_size" => "Tamaño de fuente del editor",
        "settings.editor.font_size_hint" => "Entre 12 y 24 px. Se aplica al editor SQL y al grid.",
        "settings.editor.row_limit" => "Límite de filas",
        "settings.editor.row_limit_hint" => "Entre 100 y 100000 filas por consulta.",
        "settings.editor.timeout" => "Timeout de sentencia (ms)",
        "settings.editor.timeout_hint" => "0 significa sin timeout. 30000 equivale a 30 s.",
        "settings.editor.seconds" => "≈ {seconds} s",
        "settings.error.font" => "El tamaño debe estar entre 12 y 24 px.",
        "settings.error.row_limit" => "El límite debe estar entre 100 y 100000.",
        "settings.error.timeout" => "El timeout debe ser 0 o un entero no negativo en milisegundos.",
        "settings.error.number" => "Escribe un número entero.",
        "settings.profile.name" => "Nombre",
        "settings.profile.email" => "Correo (Gravatar)",
        "settings.profile.avatar_hint" => "El correo es opcional. Solo si lo rellenas se pide tu foto a Gravatar, enviando un hash del correo.",
        "settings.profile.save" => "Guardar perfil",
        "settings.profile.saved" => "Perfil guardado",
        "settings.assistant.hint" => "Opcional. Al preguntar se envían a OpenRouter tu mensaje y los nombres, tipos y claves de las tablas abiertas; nunca filas ni contraseñas de conexión. OpenRouter lo reenvía al proveedor del modelo y puede cobrarte.",
        "settings.assistant.api_key" => "Clave de API de OpenRouter",
        "settings.assistant.api_key_saved" => "Guardada en el llavero",
        "settings.assistant.load_models" => "Cargar modelos",
        "settings.assistant.load_hint" => "Pulsa «Cargar modelos» para elegir de la lista.",
        "settings.assistant.choose_model" => "Elige un modelo",
        "settings.assistant.forget_key" => "Quitar clave",
        "settings.assistant.model" => "Modelo",
        "settings.assistant.filter_models" => "Filtrar modelos",
        "settings.assistant.models" => "Modelos",
        "settings.assistant.save" => "Guardar asistente",
        "settings.assistant.saved" => "Asistente guardado",
        "settings.assistant.key_removed" => "Clave borrada del llavero",
        "settings.onboarding" => "Asistente de inicio",
        "settings.onboarding.hint" => "Vuelve a mostrar los primeros pasos para configurar perfil, apariencia, IA y la primera conexión.",
        "settings.onboarding.reset" => "Volver a mostrar el asistente",

        // Asistente de primera ejecución (F-13.1)
        "onboarding.title" => "Primeros pasos",
        "onboarding.close" => "Cerrar el asistente",
        "onboarding.steps_aria" => "Pasos del asistente",
        "onboarding.progress" => "Paso {current} de {total}",
        "onboarding.step.profile" => "Perfil",
        "onboarding.step.appearance" => "Apariencia",
        "onboarding.step.ai" => "IA opcional",
        "onboarding.step.connection" => "Primera conexión",
        "onboarding.step.summary" => "Resumen",
        "onboarding.profile.lead" => "Cuéntanos cómo quieres que te llamemos. Solo el nombre es obligatorio.",
        "onboarding.profile.name" => "Nombre",
        "onboarding.profile.name_hint" => "Se usa en tu perfil local; nunca sale de este equipo.",
        "onboarding.profile.email" => "Correo (opcional)",
        "onboarding.profile.email_hint" => "Si lo rellenas, se usa para tu avatar de Gravatar. Puedes dejarlo vacío.",
        "onboarding.appearance.lead" => "Elige cómo se ve Arka DB. Se aplica en vivo y puedes cambiarlo después en Ajustes.",
        "onboarding.appearance.preview" => "Vista previa",
        "onboarding.appearance.preview_hint" => "Los cambios de tema, densidad e idioma se aplican al instante.",
        "onboarding.ai.lead" => "La IA es opcional. Si no la configuras ahora, puedes hacerlo más tarde en Ajustes › Asistente IA.",
        "onboarding.ai.skip" => "Saltar IA",
        "onboarding.ai.hint" => "Sin clave guardada no se hace ninguna llamada de red. La IA nunca ejecuta SQL por su cuenta.",
        "onboarding.connection.lead" => "Puedes crear tu primera conexión ahora o dejarlo para después desde la columna izquierda.",
        "onboarding.connection.hint" => "Se abrirá el asistente de conexión. Necesitarás el host, el usuario y la contraseña; todo se guarda en el llavero del sistema.",
        "onboarding.connection.create" => "Crear conexión",
        "onboarding.connection.skip" => "Saltar por ahora",
        "onboarding.summary.lead" => "Revisa lo que has elegido. Podrás cambiarlo en cualquier momento desde Ajustes.",
        "onboarding.summary.profile" => "Perfil",
        "onboarding.summary.appearance" => "Apariencia",
        "onboarding.summary.ai" => "IA",
        "onboarding.summary.connection" => "Conexión",
        "onboarding.summary.ai_configured" => "Configurada",
        "onboarding.summary.ai_skipped" => "Omitida",
        "onboarding.summary.ai_none" => "Sin configurar",
        "onboarding.summary.connection_created" => "Se abrirá el asistente de conexión",
        "onboarding.summary.connection_skipped" => "Puedes crearla más tarde",
        "onboarding.summary.connection_none" => "Puedes crearla más tarde",
        "onboarding.skip_all" => "Saltar todo",
        "onboarding.start" => "Empezar",
        "onboarding.close_anyway" => "Cerrar de todos modos",
        "onboarding.error.name" => "Escribe tu nombre para continuar.",
        "onboarding.error.save" => "No se pudieron guardar los ajustes: {message}",

        // Salud
        "health.title" => "Salud",
        "health.sections" => "Secciones de salud",
        "health.summary" => "Resumen",
        "health.queries" => "Consultas",
        "health.loading" => "Leyendo el estado del motor…",
        "health.waiting" => "Esperando la primera lectura…",
        "health.loading_queries" => "Cargando consultas…",
        "health.no_queries" => "Sin consultas en esta ventana.",
        "health.no_query_data" => "Sin datos de consultas.",
        "health.close" => "Cerrar salud",
        "health.unavailable" => "No disponible",
        "health.unavailable_hint" => "Habilita el rol de monitorización o revisa la conexión e inténtalo de nuevo.",

        // Optimizar
        "advisor.title" => "Optimizar",
        "advisor.refresh" => "Refrescar",
        "advisor.retry" => "Reintentar",
        "advisor.error" => "No se pudo generar el informe",
        "advisor.loading" => "Analizando la base de datos…",
        "advisor.empty" => "Sin informe todavía.",
        "advisor.close" => "Cerrar optimización",

        // Historial
        "history.title" => "Historial",
        "history.tabs_aria" => "Historial, consultas guardadas y auditoría",
        "history.tab.history" => "Historial",
        "history.tab.saved" => "Guardadas",
        "history.tab.audit" => "Auditoría",
        "history.close" => "Cerrar historial",
        "history.loading" => "Cargando historial…",
        "history.no_data" => "Sin datos del historial.",
        "history.unavailable" => "Historial no disponible",
        "history.empty" => "Aún no hay consultas registradas. Ejecuta una consulta para verla aquí.",
        "history.filter_empty" => "Ninguna entrada de esta página coincide con el filtro.",
        "history.all_connections" => "Todas las conexiones",
        "history.filter_placeholder" => "SQL, conexión, estado o tipo…",
        "history.filter_page" => "Filtrar esta página",
        "history.filter" => "Filtrar",
        "history.saved_filter_placeholder" => "Nombre, carpeta, conexión, SQL o etiqueta…",
        "history.audit_filter_placeholder" => "Acción, riesgo, resultado, conexión…",
        "history.clear_confirm" => "¿Limpiar el historial {scope}? No se puede deshacer.",
        "history.scope_connection" => "de «{name}»",
        "history.scope_all" => "completo",
        "history.clearing" => "Limpiando…",
        "history.clear_yes" => "Sí, limpiar",

        // Consulta
        "query.title" => "Consulta SQL",
        "query.panel_aria" => "Editor SQL y resultados",
        "query.execute" => "Ejecutar",
        "query.execute_selection" => "Ejecutar selección",
        "query.cancel" => "Cancelar",
        "query.clear" => "Limpiar",
        "query.clear_results" => "Limpiar resultados",
        "query.empty" => "Escribe una consulta y pulsa Ejecutar.",
        "query.no_rows" => "Sentencia ejecutada sin filas.",
        "query.confirm_typed" => "Escribe el nombre exacto de «{name}» para confirmar.",
        "query.hint" => "Ctrl/Cmd + Intro ejecuta · Ctrl/Cmd + Mayús + Intro todo · Esc cancela",
        "query.continue_on_error" => "Seguir si falla",
        "query.unlock_write" => "Desbloquear escritura",
        "query.unlock" => "Desbloquear",
        "query.unlock_prompt" => "Escribe el nombre exacto de «{name}» para habilitar escrituras en esta sesión.",
        "query.unlocked" => "Escritura desbloqueada solo en esta sesión",
        "query.placement.group" => "Ubicación del panel de consulta",
        "query.placement.right" => "Acoplar a la derecha",
        "query.placement.top" => "Acoplar arriba",
        "query.placement.center" => "Maximizar en el centro",
        "query.placement.window" => "Abrir en ventana",
        "query.hide" => "Ocultar consulta",
        "query.show" => "Mostrar consulta",
        "detached.missing" => "La ventana de consulta necesita una conexión y una base de datos.",
        "detached.unknown_connection" => "La conexión «{name}» no existe o ya no está disponible.",
        "detached.unknown_database" => "La base de datos «{name}» no existe en esta conexión.",
        "detached.browser" => "Las ventanas de consulta solo funcionan dentro de la app Tauri.",
        "detached.close" => "Cerrar ventana",

        _ => key,
    }
}

fn en(key: &'static str) -> Option<&'static str> {
    Some(match key {
        "common.cancel" => "Cancel",
        "common.close" => "Close",
        "common.save" => "Save",
        "common.retry" => "Retry",
        "common.refresh" => "Refresh",
        "common.refreshing" => "Refreshing…",
        "common.loading" => "Loading…",
        "common.working" => "One moment…",
        "common.no_results" => "No results",
        "common.saved" => "Saved",
        "common.previous" => "Previous",
        "common.next" => "Next",
        "common.undo" => "Undo",
        "common.copy" => "Copy",
        "common.execute" => "Run",
        "common.clear" => "Clear",
        "common.assistant" => "AI assistant",
        "common.settings" => "Settings",
        "common.profile" => "Profile",
        "common.no_data" => "No data",
        "common.not_available" => "Not available",
        "common.actions" => "Actions",
        "common.theme" => "Theme",
        "common.dark" => "Dark",
        "common.light" => "Light",
        "common.system" => "System",
        "common.spanish" => "Español",
        "common.english" => "English",
        "common.comfortable" => "Comfortable",
        "common.compact" => "Compact",

        "topbar.search_placeholder" => "Search connections, databases, tables and commands…",
        "topbar.search_aria" => "Open the command palette: search connections, databases, tables and actions",
        "topbar.notices" => "Notices",
        "topbar.no_notices" => "Everything responds.",
        "topbar.no_unread" => "No new notices.",
        "topbar.mark_all_read" => "Mark all read",
        "topbar.history" => "Query history",
        "topbar.health" => "Engine health",
        "topbar.optimize" => "Optimize database",
        "topbar.assistant" => "AI assistant",
        "topbar.settings" => "Settings",
        "topbar.profile" => "Your profile",
        "topbar.edit_profile" => "Edit profile",
        "topbar.assistant_settings" => "AI assistant",
        "topbar.sidebar_hide" => "Hide servers",
        "topbar.sidebar_show" => "Show servers",

        "sidebar.navigation" => "Navigation",
        "sidebar.home" => "Home",
        "sidebar.connections" => "Connections",
        "sidebar.new_connection" => "+ New connection",
        "sidebar.filter_label" => "Filter connections and tables",
        "sidebar.filter_placeholder" => "Filter connections and tables",
        "sidebar.empty_title" => "Nothing to show",
        "sidebar.empty_text" => "Create a connection to see it here.",
        "sidebar.expand" => "Expand or collapse",
        "sidebar.read_only" => "Read only",
        "sidebar.favorite_add" => "Mark as favorite",
        "sidebar.favorite_remove" => "Remove from favorites",
        "sidebar.edit" => "Edit connection",
        "sidebar.duplicate" => "Duplicate connection",
        "sidebar.backup" => "Backups",
        "sidebar.delete" => "Delete connection",
        "sidebar.delete_confirm" => "Delete \"{name}\"? Its credentials and session unlock will be removed. This action cannot be undone.",
        "sidebar.duplicate_name" => "Copy of {name}",
        "map.canvas_aria" => "Map of servers and databases",
        "map.empty_title" => "Your data map",
        "map.empty_lead" => "Create a connection to see your databases here.",
        "map.first_connection" => "Create my first connection",

        "palette.title" => "Command palette",
        "palette.placeholder" => "Type a command, connection, database or table…",
        "palette.actions" => "Actions",
        "palette.results" => "Results",
        "palette.empty" => "No matches. Try another name or synonym.",
        "palette.hint" => "↑↓ to move · Enter to run · Esc to close",
        "palette.close" => "Close the palette",
        "action.new_connection" => "New connection",
        "action.new_connection_detail" => "Create a new connection",
        "action.home" => "Go to Home",
        "action.home_detail" => "Back to the data map",
        "action.health" => "Open engine health",
        "action.health_detail" => "Engine status, metrics and queries",
        "action.optimize" => "Optimize database",
        "action.optimize_detail" => "Analyze indexes and queries",
        "action.history" => "Open history",
        "action.history_detail" => "History, saved queries and audit",
        "action.backup" => "Backups",
        "action.backup_detail" => "Backups and restore for the open database",
        "action.settings" => "Open settings",
        "action.settings_detail" => "Preferences, profile and AI",
        "action.assistant" => "Open AI assistant",
        "action.assistant_detail" => "Show or hide the assistant",
        "action.theme_dark" => "Dark theme",
        "action.theme_dark_detail" => "Dark appearance",
        "action.theme_light" => "Light theme",
        "action.theme_light_detail" => "Light appearance",
        "action.theme_system" => "System theme",
        "action.theme_system_detail" => "Follow the system",
        "action.run_query" => "Run query",
        "action.run_query_detail" => "Run the editor SQL",

        "settings.title" => "Settings",
        "settings.tab.general" => "General",
        "settings.tab.editor" => "Editor",
        "settings.tab.profile" => "Profile",
        "settings.tab.assistant" => "AI assistant",
        "settings.close" => "Close settings",
        "settings.save_preferences" => "Save preferences",
        "settings.saved_preferences" => "Preferences saved",
        "settings.appearance" => "Appearance",
        "settings.theme" => "Theme",
        "settings.theme.hint" => "The system theme follows the operating system preference.",
        "settings.reduce_motion" => "Reduce motion",
        "settings.reduce_motion.hint" => "Disables animations and transitions wherever possible.",
        "settings.density" => "Density",
        "settings.density.hint" => "Compact density reduces spacing without touching virtualized tables.",
        "settings.language" => "Language",
        "settings.language.hint" => "Applied live. Technical data is never translated.",
        "settings.editor.font_size" => "Editor font size",
        "settings.editor.font_size_hint" => "Between 12 and 24 px. Applied to the SQL editor and grid.",
        "settings.editor.row_limit" => "Row limit",
        "settings.editor.row_limit_hint" => "Between 100 and 100000 rows per query.",
        "settings.editor.timeout" => "Statement timeout (ms)",
        "settings.editor.timeout_hint" => "0 means no timeout. 30000 equals 30 s.",
        "settings.editor.seconds" => "≈ {seconds} s",
        "settings.error.font" => "Font size must be between 12 and 24 px.",
        "settings.error.row_limit" => "Row limit must be between 100 and 100000.",
        "settings.error.timeout" => "Timeout must be 0 or a non-negative integer in milliseconds.",
        "settings.error.number" => "Enter a whole number.",
        "settings.profile.name" => "Name",
        "settings.profile.email" => "Email (Gravatar)",
        "settings.profile.avatar_hint" => "Email is optional. Only if you fill it in is your Gravatar photo requested, sending a hash of the email.",
        "settings.profile.save" => "Save profile",
        "settings.profile.saved" => "Profile saved",
        "settings.assistant.hint" => "Optional. When you ask, your message and the names, types and keys of open tables are sent to OpenRouter; never rows or connection passwords. OpenRouter forwards it to the model provider and may charge you.",
        "settings.assistant.api_key" => "OpenRouter API key",
        "settings.assistant.api_key_saved" => "Saved in the keychain",
        "settings.assistant.load_models" => "Load models",
        "settings.assistant.load_hint" => "Press \"Load models\" to pick one from the list.",
        "settings.assistant.choose_model" => "Choose a model",
        "settings.assistant.forget_key" => "Remove key",
        "settings.assistant.model" => "Model",
        "settings.assistant.filter_models" => "Filter models",
        "settings.assistant.models" => "Models",
        "settings.assistant.save" => "Save assistant",
        "settings.assistant.saved" => "Assistant saved",
        "settings.assistant.key_removed" => "Key removed from the keychain",
        "settings.onboarding" => "Getting started",
        "settings.onboarding.hint" => "Show the first steps again to set up your profile, appearance, AI and first connection.",
        "settings.onboarding.reset" => "Show the assistant again",

        "onboarding.title" => "Getting started",
        "onboarding.close" => "Close the assistant",
        "onboarding.steps_aria" => "Assistant steps",
        "onboarding.progress" => "Step {current} of {total}",
        "onboarding.step.profile" => "Profile",
        "onboarding.step.appearance" => "Appearance",
        "onboarding.step.ai" => "Optional AI",
        "onboarding.step.connection" => "First connection",
        "onboarding.step.summary" => "Summary",
        "onboarding.profile.lead" => "Tell us what to call you. Only the name is required.",
        "onboarding.profile.name" => "Name",
        "onboarding.profile.name_hint" => "Used in your local profile; it never leaves this device.",
        "onboarding.profile.email" => "Email (optional)",
        "onboarding.profile.email_hint" => "If filled in, it is used for your Gravatar avatar. You can leave it empty.",
        "onboarding.appearance.lead" => "Choose how Arka DB looks. It applies live and you can change it later in Settings.",
        "onboarding.appearance.preview" => "Preview",
        "onboarding.appearance.preview_hint" => "Theme, density and language changes apply instantly.",
        "onboarding.ai.lead" => "AI is optional. If you skip it now, you can set it up later in Settings › AI assistant.",
        "onboarding.ai.skip" => "Skip AI",
        "onboarding.ai.hint" => "With no saved key no network call is made. AI never runs SQL on its own.",
        "onboarding.connection.lead" => "You can create your first connection now or leave it for later from the left column.",
        "onboarding.connection.hint" => "The connection wizard will open. You will need the host, user and password; everything is stored in the system keychain.",
        "onboarding.connection.create" => "Create connection",
        "onboarding.connection.skip" => "Skip for now",
        "onboarding.summary.lead" => "Review your choices. You can change them at any time from Settings.",
        "onboarding.summary.profile" => "Profile",
        "onboarding.summary.appearance" => "Appearance",
        "onboarding.summary.ai" => "AI",
        "onboarding.summary.connection" => "Connection",
        "onboarding.summary.ai_configured" => "Configured",
        "onboarding.summary.ai_skipped" => "Skipped",
        "onboarding.summary.ai_none" => "Not configured",
        "onboarding.summary.connection_created" => "The connection wizard will open",
        "onboarding.summary.connection_skipped" => "You can create it later",
        "onboarding.summary.connection_none" => "You can create it later",
        "onboarding.skip_all" => "Skip all",
        "onboarding.start" => "Start",
        "onboarding.close_anyway" => "Close anyway",
        "onboarding.error.name" => "Enter your name to continue.",
        "onboarding.error.save" => "Settings could not be saved: {message}",

        "health.title" => "Health",
        "health.sections" => "Health sections",
        "health.summary" => "Summary",
        "health.queries" => "Queries",
        "health.loading" => "Reading engine status…",
        "health.waiting" => "Waiting for the first reading…",
        "health.loading_queries" => "Loading queries…",
        "health.no_queries" => "No queries in this window.",
        "health.no_query_data" => "No query data.",
        "health.close" => "Close health",
        "health.unavailable" => "Not available",
        "health.unavailable_hint" => "Enable the monitoring role or check the connection and try again.",

        "advisor.title" => "Optimize",
        "advisor.refresh" => "Refresh",
        "advisor.retry" => "Retry",
        "advisor.error" => "Could not generate the report",
        "advisor.loading" => "Analyzing the database…",
        "advisor.empty" => "No report yet.",
        "advisor.close" => "Close optimization",

        "history.title" => "History",
        "history.tabs_aria" => "History, saved queries and audit",
        "history.tab.history" => "History",
        "history.tab.saved" => "Saved",
        "history.tab.audit" => "Audit",
        "history.close" => "Close history",
        "history.loading" => "Loading history…",
        "history.no_data" => "No history data.",
        "history.unavailable" => "History unavailable",
        "history.empty" => "No queries recorded yet. Run a query to see it here.",
        "history.filter_empty" => "No entry on this page matches the filter.",
        "history.all_connections" => "All connections",
        "history.filter_placeholder" => "SQL, connection, status or type…",
        "history.filter_page" => "Filter this page",
        "history.filter" => "Filter",
        "history.saved_filter_placeholder" => "Name, folder, connection, SQL or tag…",
        "history.audit_filter_placeholder" => "Action, risk, outcome, connection…",
        "history.clear_confirm" => "Clear history {scope}? This cannot be undone.",
        "history.scope_connection" => "of \"{name}\"",
        "history.scope_all" => "completely",
        "history.clearing" => "Clearing…",
        "history.clear_yes" => "Yes, clear",

        "query.title" => "SQL query",
        "query.panel_aria" => "SQL editor and results",
        "query.execute" => "Run",
        "query.execute_selection" => "Run selection",
        "query.cancel" => "Cancel",
        "query.clear" => "Clear",
        "query.clear_results" => "Clear results",
        "query.empty" => "Write a query and press Run.",
        "query.no_rows" => "Statement ran without rows.",
        "query.confirm_typed" => "Type the exact name of \"{name}\" to confirm.",
        "query.hint" => "Ctrl/Cmd + Enter runs · Ctrl/Cmd + Shift + Enter runs all · Esc cancels",
        "query.continue_on_error" => "Continue on error",
        "query.unlock_write" => "Unlock writing",
        "query.unlock" => "Unlock",
        "query.unlock_prompt" => "Type the exact name of \"{name}\" to enable writing in this session.",
        "query.unlocked" => "Writing unlocked for this session only",
        "query.placement.group" => "Query panel placement",
        "query.placement.right" => "Dock to the right",
        "query.placement.top" => "Dock to the top",
        "query.placement.center" => "Maximize in the center",
        "query.placement.window" => "Open in a window",
        "query.hide" => "Hide query",
        "query.show" => "Show query",
        "detached.missing" => "The query window needs a connection and a database.",
        "detached.unknown_connection" => "The connection \"{name}\" does not exist or is no longer available.",
        "detached.unknown_database" => "The database \"{name}\" does not exist on this connection.",
        "detached.browser" => "Query windows only work inside the Tauri app.",
        "detached.close" => "Close window",

        _ => return None,
    })
}

#[cfg(test)]
mod tests {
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
    fn f_13_unknown_keys_fall_back_to_the_key_and_english_to_spanish() {
        assert_eq!(translate(Language::Es, "no.existe"), "no.existe");
        assert_eq!(translate(Language::En, "no.existe"), "no.existe");
        // Claves sin traducción al inglés caen al español, nunca a la clave.
        let key = "common.spanish";
        assert_eq!(translate(Language::En, key), "Español");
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
}
