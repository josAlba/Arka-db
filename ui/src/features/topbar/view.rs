// SPDX-License-Identifier: GPL-3.0-or-later

//! Barra superior: búsqueda (Ctrl/⌘ K), asistente (Ctrl/⌘ I), avisos, ajustes y perfil.

use arka_db_contract::map::ServerStatusDto;
use leptos::prelude::*;

use super::model::{self, Hit, Target};
use crate::features::map::Workspace;
use crate::features::settings::{Avatar, Shell, Tab};
use crate::features::tree::model as tree;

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

fn open_hit(workspace: Workspace, target: Target) {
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

#[component]
fn Search() -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let query = RwSignal::new(String::new());
    let focused = RwSignal::new(false);
    let active = RwSignal::new(0_usize);
    let input = NodeRef::<leptos::html::Input>::new();

    let hits = Memo::new(move |_| {
        workspace.map.with(|map| {
            let servers = map
                .as_ref()
                .map(|map| map.servers.as_slice())
                .unwrap_or(&[]);
            workspace
                .catalogs
                .with(|catalogs| query.with(|query| model::search(servers, catalogs, query)))
        })
    });

    let shortcut = window_event_listener(leptos::ev::keydown, move |event| {
        if (event.ctrl_key() || event.meta_key()) && event.key().eq_ignore_ascii_case("k") {
            event.prevent_default();
            if let Some(input) = input.get_untracked() {
                let _ = input.focus();
            }
        }
    });
    on_cleanup(move || shortcut.remove());

    // Las tablas se buscan en los catálogos: se cargan al entrar en la búsqueda.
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

    let choose = move |hit: Hit| {
        query.set(String::new());
        if let Some(input) = input.get_untracked() {
            let _ = input.blur();
        }
        open_hit(workspace, hit.target);
    };

    let keys = move |event: leptos::ev::KeyboardEvent| {
        let count = hits.with(Vec::len);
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
                if let Some(hit) = hits.with(|hits| hits.get(active.get_untracked()).cloned()) {
                    choose(hit);
                }
            }
            "Escape" => {
                // Que el grafo no interprete este Escape.
                event.stop_propagation();
                query.set(String::new());
                if let Some(input) = input.get_untracked() {
                    let _ = input.blur();
                }
            }
            _ => {}
        }
    };

    view! {
        <div class="global-search">
            <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true">
                <circle cx="11" cy="11" r="7" /><path d="m21 21-5-5" />
            </svg>
            <input
                node_ref=input
                type="search"
                autocomplete="off"
                aria-label="Buscar conexiones, bases y tablas"
                placeholder="Buscar conexiones, bases y tablas…"
                prop:value=move || query.get()
                on:input=move |event| {
                    active.set(0);
                    query.set(event_target_value(&event));
                }
                on:focus=move |_| {
                    focused.set(true);
                    load_catalogs();
                }
                on:blur=move |_| focused.set(false)
                on:keydown=keys
            />
            <kbd>{if is_mac() { "⌘ K" } else { "Ctrl K" }}</kbd>
            <Show when=move || focused.get() && query.with(|query| !query.trim().is_empty())>
                <div class="popover global-search__results" role="listbox">
                    {move || {
                        let list = hits.get();
                        if list.is_empty() {
                            return view! { <p class="popover__empty">"Sin resultados"</p> }.into_any();
                        }
                        list.into_iter()
                            .enumerate()
                            .map(|(index, hit)| {
                                let kind = match hit.target {
                                    Target::Connection(_) => "connection",
                                    Target::Database(_) => "database",
                                    Target::Table(_) => "table",
                                };
                                let (label, detail) = (hit.label.clone(), hit.detail.clone());
                                view! {
                                    <button
                                        type="button"
                                        role="option"
                                        class="popover__item"
                                        aria-selected=move || (active.get() == index).to_string()
                                        // mousedown: antes de que el input pierda el foco.
                                        on:mousedown=move |event| {
                                            event.prevent_default();
                                            choose(hit.clone());
                                        }
                                    >
                                        <span class=format!("tree-icon tree-icon--{kind}") aria-hidden="true"></span>
                                        <span class="popover__label">{label}</span>
                                        <span class="popover__detail">{detail}</span>
                                    </button>
                                }
                            })
                            .collect_view()
                            .into_any()
                    }}
                </div>
            </Show>
        </div>
    }
}

#[component]
pub fn TopBar() -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let shell = expect_context::<Shell>();
    let menu = RwSignal::new(None::<Menu>);

    let notices = Memo::new(move |_| {
        workspace.map.with(|map| {
            map.as_ref()
                .map(|map| model::notices(&map.servers))
                .unwrap_or_default()
        })
    });
    let toggle = move |target: Menu| {
        menu.update(|menu| *menu = (*menu != Some(target)).then_some(target));
    };
    let open_settings = move |tab: Tab| {
        menu.set(None);
        shell.dialog.set(Some(tab));
    };

    let shortcut = window_event_listener(leptos::ev::keydown, move |event| {
        if (event.ctrl_key() || event.meta_key()) && event.key().eq_ignore_ascii_case("i") {
            event.prevent_default();
            shell.assistant_open.update(|open| *open = !*open);
        }
    });
    on_cleanup(move || shortcut.remove());

    let display_name = move || {
        let name = shell.settings.get().display_name;
        if name.is_empty() {
            "Tu perfil".to_owned()
        } else {
            name
        }
    };

    view! {
        <header class="topbar">
            <Search />
            <div class="topbar__actions">
                <button
                    type="button"
                    class="icon-button"
                    title="Historial, consultas guardadas y auditoría"
                    aria-label="Historial de consultas"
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
                    title="Salud y consultas del motor"
                    aria-label="Salud del motor"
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
                    title="Optimizar la base abierta"
                    aria-label="Optimizar base de datos"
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
                    title="Asistente IA"
                    aria-label="Asistente IA"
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
                    title="Avisos"
                    aria-label=move || format!("Avisos: {}", notices.with(Vec::len))
                    aria-expanded=move || (menu.get() == Some(Menu::Notices)).to_string()
                    on:click=move |_| toggle(Menu::Notices)
                >
                    <svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true">
                        <path d="M6 16V11a6 6 0 0 1 12 0v5l2 2H4zM10 21h4" />
                    </svg>
                    {move || {
                        let count = notices.with(Vec::len);
                        (count > 0).then(|| view! { <span class="icon-button__badge">{count}</span> })
                    }}
                </button>
                <button
                    type="button"
                    class="icon-button"
                    title="Configuración"
                    aria-label="Configuración"
                    on:click=move |_| open_settings(Tab::Profile)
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
                    <span aria-hidden="true">"⌄"</span>
                </button>
            </div>

            <Show when=move || menu.get().is_some()>
                <div class="popover-dismiss" on:click=move |_| menu.set(None)></div>
            </Show>
            <Show when=move || menu.get() == Some(Menu::Notices)>
                <div class="popover topbar__popover" aria-label="Avisos">
                    <p class="popover__title">"Avisos"</p>
                    {move || {
                        let list = notices.get();
                        if list.is_empty() {
                            return view! { <p class="popover__empty">"Todo responde."</p> }.into_any();
                        }
                        list.into_iter()
                            .map(|notice| {
                                let id = notice.connection.clone();
                                view! {
                                    <button
                                        type="button"
                                        class="popover__item popover__item--notice"
                                        on:click=move |_| {
                                            menu.set(None);
                                            open_hit(workspace, Target::Connection(id.clone()));
                                        }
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
                        "Editar perfil"
                    </button>
                    <button type="button" role="menuitem" class="popover__item" on:click=move |_| open_settings(Tab::Assistant)>
                        "Asistente IA"
                    </button>
                </div>
            </Show>
        </header>
    }
}
