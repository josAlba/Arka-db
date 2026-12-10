// SPDX-License-Identifier: GPL-3.0-or-later

//! Barra superior: paleta de comandos (Ctrl/⌘ K), asistente (Ctrl/⌘ I), avisos, ajustes y perfil.

use leptos::prelude::*;
use std::collections::HashSet;

use super::model::{self, Target};
use crate::features::map::glyphs::{self, CHEVRON_DOWN, PLUS};
use crate::features::map::{Dialog, Workspace};
use crate::features::settings::{Avatar, Shell, Tab};
use crate::features::tree::model as tree;
use crate::i18n::{t, tf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Menu {
    Notices,
    Profile,
}

fn is_mac() -> bool {
    web_sys::window()
        .and_then(|window| window.navigator().platform().ok())
        .is_some_and(|platform| platform.starts_with("Mac"))
}

/// Lleva la selección de una conexión, base o tabla al mapa y a la columna.
pub(super) fn open_hit(workspace: Workspace, target: Target) {
    workspace.origin.set((50.0, 50.0));
    match target {
        Target::Connection(id) => {
            workspace.leave();
            workspace.expanded.update(|expanded| {
                let environment = workspace.map.with_untracked(|map| {
                    map.as_ref()?
                        .servers
                        .iter()
                        .find(|server| server.id == id)
                        .map(|server| server.environment)
                });
                if let Some(environment) = environment {
                    let group = workspace.targets.with_untracked(|targets| {
                        tree::grouping(targets.get(&id), environment).key
                    });
                    expanded.insert(group);
                }
                expanded.insert(tree::connection_key(&id));
                expanded.insert(format!("dbs\u{1f}{id}"));
            });
            workspace.load_catalog(id);
        }
        Target::Database(db) => workspace.enter(db),
        Target::Table(table) => workspace.select(table),
    }
}

/// Lanzador de la paleta: sustituye al campo de búsqueda, que ahora vive dentro de la paleta.
#[component]
fn Search() -> impl IntoView {
    let shell = expect_context::<Shell>();
    let shortcut = window_event_listener(leptos::ev::keydown, move |event| {
        if (event.ctrl_key() || event.meta_key()) && event.key().eq_ignore_ascii_case("k") {
            event.prevent_default();
            shell.open_palette();
        }
    });
    on_cleanup(move || shortcut.remove());

    view! {
        <button
            type="button"
            class="global-search global-search--launcher"
            aria-haspopup="dialog"
            aria-label=move || t("topbar.search_aria")
            on:click=move |_| shell.open_palette()
        >
            <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true">
                <circle cx="11" cy="11" r="7" /><path d="m21 21-5-5" />
            </svg>
            <span class="global-search__placeholder">{move || t("topbar.search_placeholder")}</span>
            <kbd>{if is_mac() { "⌘ K" } else { "Ctrl K" }}</kbd>
        </button>
    }
}

#[component]
pub fn TopBar() -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let shell = expect_context::<Shell>();
    let menu = RwSignal::new(None::<Menu>);

    // Abrir la paleta cierra los menús de la barra para no dejar capas superpuestas.
    Effect::new(move |_| {
        if shell.palette_open.get() {
            menu.set(None);
        }
    });

    let notices = Memo::new(move |_| {
        workspace.map.with(|map| {
            map.as_ref()
                .map(|map| model::notices(&map.servers))
                .unwrap_or_default()
        })
    });
    // Avisos leídos durante la sesión. La clave incluye el error: si cambia, vuelve a sonar.
    let read = RwSignal::new(HashSet::<String>::new());
    let detail = RwSignal::new(None::<model::Notice>);
    let unread_notices = Memo::new(move |_| model::unread(&notices.get(), &read.get()));
    Effect::new(move |_| {
        let active: HashSet<String> = notices.get().iter().map(model::notice_key).collect();
        let current = read.get_untracked();
        let next: HashSet<String> = current
            .into_iter()
            .filter(|key| active.contains(key))
            .collect();
        if next != read.get_untracked() {
            read.set(next);
        }
    });
    let mark_all_read = move |_| {
        let keys: Vec<String> = notices.get().iter().map(model::notice_key).collect();
        read.update(|read| read.extend(keys));
    };
    let toggle = move |target: Menu| {
        menu.update(|menu| *menu = (*menu != Some(target)).then_some(target));
        if target == Menu::Notices {
            detail.set(None);
        }
    };
    let open_settings = move |tab: Tab| {
        menu.set(None);
        shell.dialog.set(Some(tab));
    };

    let shortcut = window_event_listener(leptos::ev::keydown, move |event| {
        if !(event.ctrl_key() || event.meta_key()) {
            return;
        }
        if event.key().eq_ignore_ascii_case("b") {
            event.prevent_default();
            workspace.toggle_sidebar();
        } else if event.key().eq_ignore_ascii_case("i") {
            event.prevent_default();
            shell.assistant_open.update(|open| *open = !*open);
        }
    });
    on_cleanup(move || shortcut.remove());

    let sidebar_label = move || {
        t(crate::features::map::sidebar_label_key(
            workspace.sidebar_open.get(),
        ))
    };
    let sidebar_hint = move || {
        let shortcut = if is_mac() { "⌘B" } else { "Ctrl+B" };
        format!("{} ({shortcut})", sidebar_label())
    };

    let display_name = move || {
        let name = shell.settings.get().display_name;
        if name.is_empty() {
            t("topbar.profile").to_owned()
        } else {
            name
        }
    };

    view! {
        <header class="topbar">
            <Search />
            <div class="topbar__actions">
                // Acción primaria del producto, siempre a la vista arriba a la derecha.
                <button
                    type="button"
                    class="button button--primary topbar__new"
                    on:click=move |_| workspace.dialog.set(Some(Dialog::New))
                >
                    {glyphs::stroke(PLUS, 16)}
                    <span>{move || t("action.new_connection")}</span>
                </button>
                <button
                    type="button"
                    class="icon-button topbar__sidebar-toggle"
                    aria-controls="app-sidebar"
                    aria-expanded=move || workspace.sidebar_open.get().to_string()
                    aria-keyshortcuts="Control+B Meta+B"
                    title=sidebar_hint
                    aria-label=sidebar_label
                    on:click=move |_| workspace.toggle_sidebar()
                >
                    <svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true">
                        <rect x="3" y="4" width="18" height="16" rx="2" />
                        <path d="M9 4v16" />
                    </svg>
                </button>
                <button
                    type="button"
                    class="icon-button"
                    title=move || t("topbar.history")
                    aria-label=move || t("topbar.history")
                    on:click=move |_| workspace.open_history()
                >
                    <svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true">
                        <circle cx="12" cy="12" r="8.5" />
                        <path d="M12 7.5V12l3 2" />
                    </svg>
                </button>
                <button
                    type="button"
                    class="icon-button"
                    title=move || {
                        if workspace.open.with(Option::is_none) {
                            tf("topbar.needs_db", &[("action", t("topbar.health"))])
                        } else {
                            t("topbar.health").to_owned()
                        }
                    }
                    aria-label=move || {
                        if workspace.open.with(Option::is_none) {
                            tf("topbar.needs_db_aria", &[("action", t("topbar.health"))])
                        } else {
                            t("topbar.health").to_owned()
                        }
                    }
                    disabled=move || workspace.open.with(Option::is_none)
                    on:click=move |_| workspace.health_open.set(true)
                >
                    <svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true">
                        <path d="M3 12h4l3-8 4 16 3-8h4" />
                    </svg>
                </button>
                <button
                    type="button"
                    class="icon-button"
                    title=move || {
                        if workspace.open.with(Option::is_none) {
                            tf("topbar.needs_db", &[("action", t("topbar.optimize"))])
                        } else {
                            t("topbar.optimize").to_owned()
                        }
                    }
                    aria-label=move || {
                        if workspace.open.with(Option::is_none) {
                            tf("topbar.needs_db_aria", &[("action", t("topbar.optimize"))])
                        } else {
                            t("topbar.optimize").to_owned()
                        }
                    }
                    disabled=move || workspace.open.with(Option::is_none)
                    on:click=move |_| {
                        workspace.health_open.set(false);
                        workspace.optimize_open.set(true);
                    }
                >
                    <svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true">
                        <path d="M9 18h6M10 21h4" />
                        <path d="M12 3a6 6 0 0 0-4 10.5c.8.8 1.3 1.6 1.5 2.5h5c.2-.9.7-1.7 1.5-2.5A6 6 0 0 0 12 3z" />
                    </svg>
                </button>
                <button
                    type="button"
                    class="icon-button icon-button--ai"
                    title=move || t("topbar.assistant")
                    aria-label=move || t("topbar.assistant")
                    aria-pressed=move || shell.assistant_open.get().to_string()
                    on:click=move |_| shell.assistant_open.update(|open| *open = !*open)
                >
                    <svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true">
                        <path d="M11 3l1.9 5.1L18 10l-5.1 1.9L11 17l-1.9-5.1L4 10l5.1-1.9z" />
                        <path d="M18.5 15l.8 2.2 2.2.8-2.2.8-.8 2.2-.8-2.2-2.2-.8 2.2-.8z" />
                    </svg>
                </button>
                <button
                    type="button"
                    class="icon-button"
                    title=move || t("topbar.notices")
                    aria-label=move || format!("{}: {}", t("topbar.notices"), notices.with(Vec::len))
                    aria-expanded=move || (menu.get() == Some(Menu::Notices)).to_string()
                    on:click=move |_| toggle(Menu::Notices)
                >
                    <svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true">
                        <path d="M6 16V11a6 6 0 0 1 12 0v5l2 2H4zM10 21h4" />
                    </svg>
                    {move || {
                        let count = unread_notices.with(Vec::len);
                        (count > 0).then(|| view! { <span class="icon-button__badge">{count}</span> })
                    }}
                </button>
                <button
                    type="button"
                    class="icon-button"
                    title=move || t("topbar.settings")
                    aria-label=move || t("topbar.settings")
                    on:click=move |_| open_settings(Tab::General)
                >
                    <svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true">
                        <circle cx="12" cy="12" r="3" />
                        <path d="M12 2v3M12 19v3M2 12h3M19 12h3M4.9 4.9 7 7M17 17l2.1 2.1M19.1 4.9 17 7M7 17l-2.1 2.1" />
                        <circle cx="12" cy="12" r="7" />
                    </svg>
                </button>
                <button
                    type="button"
                    class="profile-button"
                    aria-expanded=move || (menu.get() == Some(Menu::Profile)).to_string()
                    on:click=move |_| toggle(Menu::Profile)
                >
                    {move || {
                        let settings = shell.settings.get();
                        view! { <Avatar name=settings.display_name email=settings.email size=30 /> }
                    }}
                    <span class="profile-button__name">{display_name}</span>
                    {glyphs::stroke(CHEVRON_DOWN, 14)}
                </button>
            </div>

            <Show when=move || menu.get().is_some()>
                <div class="popover-dismiss" on:click=move |_| menu.set(None)></div>
            </Show>
            <Show when=move || menu.get() == Some(Menu::Notices)>
                <div class="popover topbar__popover" aria-label=move || t("topbar.notices")>
                    <div class="popover__head">
                        <p class="popover__title">{move || t("topbar.notices")}</p>
                        <Show when=move || !unread_notices.with(Vec::is_empty)>
                            <button
                                type="button"
                                class="popover__action"
                                on:click=mark_all_read
                            >
                                {move || t("topbar.mark_all_read")}
                            </button>
                        </Show>
                    </div>
                    {move || {
                        if let Some(notice) = detail.get() {
                            let id = notice.connection.clone();
                            let open_id = id.clone();
                            let mark_key = model::notice_key(&notice);
                            let open_key = mark_key.clone();
                            return view! {
                                <div class="notice-detail">
                                    <button
                                        type="button"
                                        class="popover__back"
                                        on:click=move |_| detail.set(None)
                                    >
                                        {glyphs::stroke(glyphs::ARROW_LEFT, 14)}
                                        <span>{move || t("topbar.back_to_notices")}</span>
                                    </button>
                                    <h3>{notice.title.clone()}</h3>
                                    <p>{notice.detail.clone()}</p>
                                    <div class="notice-detail__actions">
                                        <button
                                            type="button"
                                            class="button button--primary"
                                            on:click=move |_| {
                                                read.update(|read| {
                                                    read.insert(open_key.clone());
                                                });
                                                detail.set(None);
                                                menu.set(None);
                                                open_hit(workspace, Target::Connection(open_id.clone()));
                                            }
                                        >
                                            {move || t("topbar.open_connection")}
                                        </button>
                                        <button
                                            type="button"
                                            class="button"
                                            on:click=move |_| workspace.refresh()
                                        >
                                            {move || t("common.retry")}
                                        </button>
                                        <button
                                            type="button"
                                            class="button button--ghost"
                                            on:click=move |_| {
                                                read.update(|read| {
                                                    read.insert(mark_key.clone());
                                                });
                                                detail.set(None);
                                            }
                                        >
                                            {move || t("topbar.mark_read")}
                                        </button>
                                    </div>
                                </div>
                            }
                            .into_any();
                        }
                        let list = unread_notices.get();
                        if list.is_empty() {
                            let text = if notices.with(Vec::is_empty) {
                                t("topbar.no_notices")
                            } else {
                                t("topbar.no_unread")
                            };
                            return view! { <p class="popover__empty">{text}</p> }.into_any();
                        }
                        list.into_iter()
                            .map(|notice| {
                                let shown = notice.clone();
                                view! {
                                    <button
                                        type="button"
                                        class="popover__item popover__item--notice"
                                        on:click=move |_| detail.set(Some(shown.clone()))
                                    >
                                        <span class="popover__label">{notice.title}</span>
                                        <span class="popover__detail">{notice.detail}</span>
                                    </button>
                                }
                            })
                            .collect_view()
                            .into_any()
                    }}
                </div>
            </Show>
            <Show when=move || menu.get() == Some(Menu::Profile)>
                <div class="popover topbar__popover" role="menu">
                    <button type="button" role="menuitem" class="popover__item" on:click=move |_| open_settings(Tab::Profile)>
                        {move || t("topbar.edit_profile")}
                    </button>
                    <button type="button" role="menuitem" class="popover__item" on:click=move |_| open_settings(Tab::Assistant)>
                        {move || t("topbar.assistant_settings")}
                    </button>
                </div>
            </Show>
        </header>
    }
}
