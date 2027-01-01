// SPDX-License-Identifier: GPL-3.0-or-later

//! Paleta de comandos (Ctrl/Cmd+K): acciones reales, búsqueda difusa por sinónimos y
//! resultados de conexiones, bases y tablas ya cargados.
//!
//! El modelo (`ActionId`, [`actions`], [`filter_actions`]) es Rust puro y se prueba sin DOM.
//! La vista solo conecta cada acción con los signals existentes de `Workspace` y `Shell`.

use arka_db_contract::connection::EngineKindDto;
use arka_db_contract::map::ServerStatusDto;
use leptos::prelude::*;

use super::model::{self, Target};
use crate::features::backup::supports_backup;
use crate::features::icons::identity;
use crate::features::logos::{self, Logo};
use crate::features::map::{Dialog, Workspace};
use crate::features::settings::{Shell, Tab};
use crate::i18n::{t, Language};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionId {
    NewConnection,
    Home,
    Health,
    Optimize,
    History,
    Backup,
    Settings,
    Assistant,
    ThemeDark,
    ThemeLight,
    ThemeSystem,
    RunQuery,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Action {
    pub id: ActionId,
    pub label_key: &'static str,
    pub detail_key: &'static str,
    pub keywords: &'static [&'static str],
}

/// Qué acciones tienen sentido con el estado actual. Las no disponibles ni se listan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Context {
    pub has_database: bool,
    pub can_backup: bool,
}

const NEW_CONNECTION: Action = Action {
    id: ActionId::NewConnection,
    label_key: "action.new_connection",
    detail_key: "action.new_connection_detail",
    keywords: &[
        "nueva",
        "nuevo",
        "crear",
        "conectar",
        "conexion",
        "servidor",
        "new",
        "create",
        "connection",
        "connect",
    ],
};
const HOME: Action = Action {
    id: ActionId::Home,
    label_key: "action.home",
    detail_key: "action.home_detail",
    keywords: &["inicio", "home", "mapa", "map", "principal", "volver"],
};
const HEALTH: Action = Action {
    id: ActionId::Health,
    label_key: "action.health",
    detail_key: "action.health_detail",
    keywords: &[
        "salud",
        "health",
        "estado",
        "status",
        "motor",
        "engine",
        "metricas",
        "metrics",
        "diagnostico",
        "diagnostics",
    ],
};
const OPTIMIZE: Action = Action {
    id: ActionId::Optimize,
    label_key: "action.optimize",
    detail_key: "action.optimize_detail",
    keywords: &[
        "optimizar",
        "optimize",
        "asesor",
        "advisor",
        "indices",
        "indexes",
        "rendimiento",
        "performance",
        "consultas",
        "queries",
    ],
};
const HISTORY: Action = Action {
    id: ActionId::History,
    label_key: "action.history",
    detail_key: "action.history_detail",
    keywords: &[
        "historial",
        "history",
        "auditoria",
        "audit",
        "guardadas",
        "saved",
        "consultas",
        "queries",
    ],
};
const BACKUP: Action = Action {
    id: ActionId::Backup,
    label_key: "action.backup",
    detail_key: "action.backup_detail",
    keywords: &[
        "copias",
        "copias de seguridad", // i18n-ignore: sinónimo de búsqueda
        "backup",
        "backups",
        "respaldo",
        "restaurar",
        "restore",
        "dump",
    ],
};
const SETTINGS: Action = Action {
    id: ActionId::Settings,
    label_key: "action.settings",
    detail_key: "action.settings_detail",
    keywords: &[
        "ajustes",
        "settings",
        "configuracion",
        "configuration",
        "preferencias",
        "preferences",
        "tema",
        "theme",
        "perfil",
        "profile",
    ],
};
const ASSISTANT: Action = Action {
    id: ActionId::Assistant,
    label_key: "action.assistant",
    detail_key: "action.assistant_detail",
    keywords: &[
        "asistente",
        "assistant",
        "ia",
        "ai",
        "chat",
        "preguntar",
        "ask",
    ],
};
const THEME_DARK: Action = Action {
    id: ActionId::ThemeDark,
    label_key: "action.theme_dark",
    detail_key: "action.theme_dark_detail",
    keywords: &["tema", "theme", "oscuro", "dark", "noche", "night"],
};
const THEME_LIGHT: Action = Action {
    id: ActionId::ThemeLight,
    label_key: "action.theme_light",
    detail_key: "action.theme_light_detail",
    keywords: &["tema", "theme", "claro", "light", "dia", "day"],
};
const THEME_SYSTEM: Action = Action {
    id: ActionId::ThemeSystem,
    label_key: "action.theme_system",
    detail_key: "action.theme_system_detail",
    keywords: &[
        "tema",
        "theme",
        "sistema",
        "system",
        "automatico",
        "automatic",
    ],
};
const RUN_QUERY: Action = Action {
    id: ActionId::RunQuery,
    label_key: "action.run_query",
    detail_key: "action.run_query_detail",
    keywords: &[
        "ejecutar", "run", "consulta", "query", "sql", "editor", "lanzar",
    ],
};

/// Acciones visibles, en orden canónico. Las que exigen una base abierta se omiten si no la hay.
pub fn actions(context: Context) -> Vec<Action> {
    let mut list = vec![NEW_CONNECTION, HOME];
    if context.has_database {
        list.push(HEALTH);
        list.push(OPTIMIZE);
    }
    list.push(HISTORY);
    if context.has_database && context.can_backup {
        list.push(BACKUP);
    }
    list.push(SETTINGS);
    list.push(ASSISTANT);
    list.extend([THEME_DARK, THEME_LIGHT, THEME_SYSTEM]);
    if context.has_database {
        list.push(RUN_QUERY);
    }
    list
}

/// Filtra y ordena por puntuación difusa. Vacío devuelve todas en el orden canónico.
pub fn filter_actions(actions: &[Action], query: &str) -> Vec<Action> {
    let needle = normalize(query);
    let mut scored: Vec<(usize, Action)> = actions
        .iter()
        .filter_map(|action| score_action(&needle, action).map(|score| (score, *action)))
        .collect();
    // `sort_by` es estable: a igual puntuación se conserva el orden canónico.
    scored.sort_by_key(|left| std::cmp::Reverse(left.0));
    scored.into_iter().map(|(_, action)| action).collect()
}

fn score_action(needle: &str, action: &Action) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    let es_label = normalize(crate::i18n::translate(Language::Es, action.label_key));
    let en_label = normalize(crate::i18n::translate(Language::En, action.label_key));
    let mut best = fuzzy_score(needle, &es_label).max(fuzzy_score(needle, &en_label));
    for keyword in action.keywords {
        best = best.max(fuzzy_score(needle, &normalize(keyword)));
    }
    best
}

/// Puntuación difusa: prefijo > subcadena > subsecuencia. `None` si no coincide.
pub fn fuzzy_score(needle: &str, haystack: &str) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    if haystack.starts_with(needle) {
        return Some(1_000 - haystack.chars().count().min(999));
    }
    if let Some(position) = haystack.find(needle) {
        return Some(600usize.saturating_sub(position));
    }

    let mut needle_chars = needle.chars();
    let mut wanted = needle_chars.next()?;
    let mut score = 100usize;
    let mut streak = 0usize;
    for character in haystack.chars() {
        if character == wanted {
            score += 2 + streak;
            streak += 1;
            match needle_chars.next() {
                Some(next) => wanted = next,
                None => return Some(score),
            }
        } else {
            streak = 0;
        }
    }
    None
}

/// Minúsculas y sin acentos: `configuracion` encuentra `Configuración`.
pub fn normalize(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .map(|character| match character {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

fn glyph(action: ActionId) -> &'static str {
    match action {
        ActionId::NewConnection => "+",
        ActionId::Home => "⌂",
        ActionId::Health => "≈",
        ActionId::Optimize => "✦",
        ActionId::History => "◷",
        ActionId::Backup => "▣",
        ActionId::Settings => "≡",
        ActionId::Assistant => "✧",
        ActionId::ThemeDark => "◐",
        ActionId::ThemeLight => "○",
        ActionId::ThemeSystem => "◑",
        ActionId::RunQuery => "▶",
    }
}

fn hit_icon(target: &Target) -> &'static str {
    match target {
        Target::Connection(_) => "connection",
        Target::Database(_) => "database",
        Target::Table(_) => "table",
    }
}

fn run_action(workspace: Workspace, shell: Shell, action: ActionId) {
    match action {
        ActionId::NewConnection => workspace.dialog.set(Some(Dialog::New)),
        ActionId::Home => {
            workspace.origin.set((50.0, 50.0));
            workspace.leave();
        }
        ActionId::Health => workspace.health_open.set(true),
        ActionId::Optimize => {
            workspace.health_open.set(false);
            workspace.optimize_open.set(true);
        }
        ActionId::History => workspace.open_history(),
        ActionId::Backup => {
            if let Some(db) = workspace.open.get_untracked() {
                workspace.open_backup(db.connection);
            }
        }
        ActionId::Settings => shell.dialog.set(Some(Tab::General)),
        ActionId::Assistant => shell.assistant_open.update(|open| *open = !*open),
        ActionId::ThemeDark => shell.set_theme("dark"),
        ActionId::ThemeLight => shell.set_theme("light"),
        ActionId::ThemeSystem => shell.set_theme("system"),
        ActionId::RunQuery => workspace.request_run(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum EntryTarget {
    Action(ActionId),
    Hit(Target),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    label: String,
    detail: String,
    section: &'static str,
    glyph: Option<&'static str>,
    icon: Option<&'static str>,
    /// Motor del resultado, para mostrar su logo oficial si lo tiene.
    engine: Option<EngineKindDto>,
    target: EntryTarget,
}

#[component]
pub fn CommandPalette() -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let shell = expect_context::<Shell>();
    let query = RwSignal::new(String::new());
    let active = RwSignal::new(0_usize);
    let input = NodeRef::<leptos::html::Input>::new();

    let load_catalogs = move || {
        let online: Vec<String> = workspace.map.with_untracked(|map| {
            map.iter()
                .flat_map(|map| &map.servers)
                .filter(|server| server.status == ServerStatusDto::Online)
                .map(|server| server.id.clone())
                .collect()
        });
        for id in online {
            workspace.load_catalog(id);
        }
    };

    // Al abrir, foco en el campo y catálogos listos para buscar tablas.
    Effect::new(move |_| {
        if !shell.palette_open.get() {
            return;
        }
        query.set(String::new());
        active.set(0);
        load_catalogs();
        request_animation_frame(move || {
            if let Some(input) = input.try_get_untracked().flatten() {
                let _ = input.focus();
            }
        });
    });

    let entries = Memo::new(move |_| {
        let text = query.get();
        let has_database = workspace.open.with(Option::is_some);
        let can_backup = workspace.open.with_untracked(|open| {
            open.as_ref().is_some_and(|db| {
                workspace
                    .engine_of(&db.connection)
                    .is_some_and(supports_backup)
            })
        });
        let candidates = filter_actions(
            &actions(Context {
                has_database,
                can_backup,
            }),
            &text,
        );
        let mut rows: Vec<Entry> = candidates
            .into_iter()
            .map(|candidate| Entry {
                label: t(candidate.label_key).to_owned(),
                detail: t(candidate.detail_key).to_owned(),
                section: t("palette.actions"),
                glyph: Some(glyph(candidate.id)),
                icon: None,
                engine: None,
                target: EntryTarget::Action(candidate.id),
            })
            .collect();

        if !text.trim().is_empty() {
            let hits = workspace.map.with(|map| {
                let servers = map
                    .as_ref()
                    .map(|map| map.servers.as_slice())
                    .unwrap_or(&[]);
                workspace
                    .catalogs
                    .with(|catalogs| model::search(servers, catalogs, &text))
            });
            rows.extend(hits.into_iter().map(|hit| {
                let engine = match &hit.target {
                    Target::Connection(id) => workspace.engine_of(id),
                    Target::Database(db) => workspace.engine_of(&db.connection),
                    Target::Table(table) => workspace.engine_of(&table.db.connection),
                };
                Entry {
                    label: hit.label,
                    detail: hit.detail,
                    section: t("palette.results"),
                    glyph: None,
                    icon: Some(hit_icon(&hit.target)),
                    engine,
                    target: EntryTarget::Hit(hit.target),
                }
            }));
        }
        rows
    });

    let run = move |target: EntryTarget| {
        shell.close_palette();
        match target {
            EntryTarget::Action(action) => run_action(workspace, shell, action),
            EntryTarget::Hit(target) => super::view::open_hit(workspace, target),
        }
    };

    let keys = move |event: leptos::ev::KeyboardEvent| {
        let count = entries.with(Vec::len);
        match event.key().as_str() {
            "ArrowDown" if count > 0 => {
                event.prevent_default();
                active.update(|index| *index = (*index + 1) % count);
            }
            "ArrowUp" if count > 0 => {
                event.prevent_default();
                active.update(|index| *index = (*index + count - 1) % count);
            }
            "Enter" => {
                let chosen = entries.with(|entries| entries.get(active.get_untracked()).cloned());
                if let Some(entry) = chosen {
                    event.prevent_default();
                    run(entry.target);
                }
            }
            "Escape" => {
                event.prevent_default();
                event.stop_propagation();
                shell.close_palette();
            }
            // El campo es el único elemento tabulable: el foco queda atrapado en la paleta.
            "Tab" => event.prevent_default(),
            _ => {}
        }
    };

    view! {
        <Show when=move || shell.palette_open.get()>
            <div class="command-palette" on:mousedown=move |_| shell.close_palette()>
                <div class="command-palette__panel" role="dialog" aria-modal="true"
                    aria-label=move || t("palette.title")
                    on:mousedown=move |event| event.stop_propagation()>
                    <div class="command-palette__search">
                        <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
                            <circle cx="11" cy="11" r="7" /><path d="m21 21-5-5" />
                        </svg>
                        <input
                            node_ref=input
                            type="text"
                            autocomplete="off"
                            spellcheck="false"
                            role="combobox"
                            aria-expanded="true"
                            aria-controls="palette-list"
                            aria-autocomplete="list"
                            aria-activedescendant=move || {
                                (!entries.with(Vec::is_empty))
                                    .then(|| format!("palette-item-{}", active.get()))
                            }
                            aria-label=move || t("palette.placeholder")
                            placeholder=move || t("palette.placeholder")
                            prop:value=move || query.get()
                            on:input=move |event| {
                                active.set(0);
                                query.set(event_target_value(&event));
                            }
                            on:keydown=keys
                        />
                        <kbd>"Esc"</kbd>
                    </div>

                    <div id="palette-list" class="command-palette__list" role="listbox"
                        aria-label=move || t("palette.title")>
                        {move || {
                            let list = entries.get();
                            if list.is_empty() {
                                return view! {
                                    <p class="command-palette__empty" role="status">{move || t("palette.empty")}</p>
                                }
                                .into_any();
                            }
                            let mut groups: Vec<(&'static str, Vec<(usize, Entry)>)> = Vec::new();
                            for (index, entry) in list.into_iter().enumerate() {
                                let section = entry.section;
                                let same = groups
                                    .last()
                                    .is_some_and(|(current, _)| *current == section);
                                if same {
                                    if let Some((_, items)) = groups.last_mut() {
                                        items.push((index, entry));
                                    }
                                } else {
                                    groups.push((section, vec![(index, entry)]));
                                }
                            }
                            groups
                                .into_iter()
                                .map(|(section, items)| {
                                    let options = items
                                        .into_iter()
                                        .map(|(index, entry)| {
                                            let selected =
                                                move || (active.get() == index).to_string();
                                            let target = entry.target.clone();
                                            let id = format!("palette-item-{index}");
                                            let logo = entry.engine.and_then(logos::engine_logo);
                                            let logo_color = entry.engine.map(|engine| identity(engine, None));
                                            let fallback_icon = if logo.is_some() {
                                                None
                                            } else {
                                                entry.icon
                                            };
                                            view! {
                                                <button
                                                    type="button"
                                                    role="option"
                                                    id=id
                                                    class="command-palette__item"
                                                    aria-selected=selected
                                                    tabindex="-1"
                                                    on:mousedown=move |event| event.prevent_default()
                                                    on:click=move |_| run(target.clone())
                                                >
                                                    <span class="command-palette__icon" aria-hidden="true">
                                                        {entry.glyph.map(|glyph| view! {
                                                            <span class="command-palette__glyph" aria-hidden="true">{crate::features::map::glyphs::symbol(glyph, 14)}</span>
                                                        })}
                                                        {logo.map(|svg| view! {
                                                            <Logo
                                                                svg=Some(svg)
                                                                size=16
                                                                class="engine-logo palette__logo"
                                                                color=logo_color.unwrap_or_default()
                                                            />
                                                        })}
                                                        {fallback_icon.map(|icon| view! {
                                                            <span class=format!("tree-icon tree-icon--{icon}")></span>
                                                        })}
                                                    </span>
                                                    <span class="command-palette__label">{entry.label}</span>
                                                    <span class="command-palette__detail">{entry.detail}</span>
                                                </button>
                                            }
                                            .into_any()
                                        })
                                        .collect_view();
                                    view! {
                                        <div class="command-palette__group" role="group" aria-label=section>
                                            <p class="command-palette__section" aria-hidden="true">{section}</p>
                                            {options}
                                        </div>
                                    }
                                    .into_any()
                                })
                                .collect_view()
                                .into_any()
                        }}
                    </div>

                    <div class="command-palette__footer">{move || t("palette.hint")}</div>
                </div>
            </div>
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(context: Context) -> Vec<ActionId> {
        actions(context)
            .into_iter()
            .map(|action| action.id)
            .collect()
    }

    fn filtered(query: &str) -> Vec<ActionId> {
        filter_actions(
            &actions(Context {
                has_database: true,
                can_backup: true,
            }),
            query,
        )
        .into_iter()
        .map(|action| action.id)
        .collect()
    }

    /// #74 / rediseño: los glifos de la paleta son texto, nunca emoji (⚙, ✳ se pintaban
    /// como emoji en algunos sistemas).
    #[test]
    fn palette_glyphs_are_text_not_emoji() {
        const EMOJI_PRONE: [char; 6] = ['⚙', '✳', '⚠', '⛔', '🔒', '⭐'];
        for action in [
            ActionId::NewConnection,
            ActionId::Home,
            ActionId::Health,
            ActionId::Optimize,
            ActionId::History,
            ActionId::Backup,
            ActionId::Settings,
            ActionId::Assistant,
            ActionId::ThemeDark,
            ActionId::ThemeLight,
            ActionId::ThemeSystem,
            ActionId::RunQuery,
        ] {
            let text = super::glyph(action);
            assert!(
                !text
                    .chars()
                    .any(|c| EMOJI_PRONE.contains(&c) || c as u32 >= 0x1F000),
                "{action:?} usa un glifo emoji: {text}"
            );
        }
    }

    #[test]
    fn f_17_actions_depend_on_the_open_database() {
        let without = ids(Context::default());
        assert!(without.contains(&ActionId::NewConnection));
        assert!(without.contains(&ActionId::Home));
        assert!(without.contains(&ActionId::History));
        assert!(without.contains(&ActionId::Settings));
        assert!(without.contains(&ActionId::Assistant));
        assert!(!without.contains(&ActionId::Health));
        assert!(!without.contains(&ActionId::Optimize));
        assert!(!without.contains(&ActionId::Backup));
        assert!(!without.contains(&ActionId::RunQuery));

        let with = ids(Context {
            has_database: true,
            can_backup: true,
        });
        for action in [
            ActionId::Health,
            ActionId::Optimize,
            ActionId::Backup,
            ActionId::RunQuery,
        ] {
            assert!(with.contains(&action), "falta {action:?}");
        }
    }

    #[test]
    fn f_17_filter_matches_names_and_synonyms() {
        assert_eq!(filtered("conectar")[0], ActionId::NewConnection);
        assert_eq!(filtered("health")[0], ActionId::Health);
        assert_eq!(filtered("cfg")[0], ActionId::Settings);
        assert_eq!(filtered("oscuro")[0], ActionId::ThemeDark);
        assert_eq!(filtered("claro")[0], ActionId::ThemeLight);
        assert_eq!(filtered("sistema")[0], ActionId::ThemeSystem);
        assert_eq!(filtered("backup")[0], ActionId::Backup);
        assert_eq!(filtered("ejecutar")[0], ActionId::RunQuery);
    }

    #[test]
    fn f_17_filter_is_accent_insensitive_and_keeps_the_canonical_order_when_empty() {
        assert_eq!(filtered("configuracion")[0], ActionId::Settings);
        assert_eq!(filtered("  AJUSTES ")[0], ActionId::Settings);
        assert_eq!(normalize("Configuración"), "configuracion");

        let all = filtered("");
        assert_eq!(
            all,
            ids(Context {
                has_database: true,
                can_backup: true
            })
        );
    }

    #[test]
    fn f_17_fuzzy_score_prefers_prefix_then_substring_then_subsequence() {
        let prefix = fuzzy_score("hist", "historial").expect("prefijo");
        let substring = fuzzy_score("torial", "historial").expect("subcadena");
        let subsequence = fuzzy_score("htrl", "historial").expect("subsecuencia");
        assert!(prefix > substring);
        assert!(substring > subsequence);
        assert_eq!(fuzzy_score("zzz", "historial"), None);
    }
}
