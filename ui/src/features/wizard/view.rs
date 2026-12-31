// SPDX-License-Identifier: GPL-3.0-or-later

//! Diálogo de conexión: wizard de cuatro pasos y editor de color e icono.

use crate::features::map::glyphs;
use arka_db_contract::connection::{EnvironmentDto, Secret, TlsModeDto};
use arka_db_contract::driver::{DriverDescriptorDto, DriverStatusDto, EngineFamilyDto};
use leptos::prelude::*;

use super::catalog;
use super::dialog::{check_icon, close_icon, lock_icon, tab_trap, ConfirmDialog};
use super::model::{negotiates_tls, Form, SshMethod, Step};
use crate::features::icons::{engine, ConnectionIcon, CUSTOM};
use crate::features::keys::on_document_keydown;
use crate::features::logos::{self, Logo};
use crate::features::map::{Dialog, Workspace};
use crate::features::tree::model::display_environment_label;
use crate::i18n::{t, tf};
use crate::ipc;
use wasm_bindgen_futures::spawn_local;

const COLORS: [&str; 8] = [
    "#FF7A18", "#E5484D", "#F5A524", "#2FBF71", "#2FBFD1", "#4C8DFF", "#A66BFF", "#D96B9B",
];

/// Campo de texto ligado a una propiedad del formulario.
fn input(
    form: RwSignal<Form>,
    label: &'static str,
    kind: &'static str,
    placeholder: &'static str,
    get: fn(&Form) -> &str,
    set: fn(&mut Form, String),
) -> impl IntoView {
    view! {
        <label class="wz-field">
            <span>{label}</span>
            <input
                class="field"
                type=kind
                placeholder=placeholder
                autocomplete="off"
                spellcheck="false"
                prop:value=move || form.with(|form| get(form).to_owned())
                on:input=move |event| {
                    let value = event_target_value(&event);
                    form.update(|form| set(form, value));
                }
            />
        </label>
    }
}

fn choice<T: Copy + PartialEq + Send + Sync + 'static>(
    form: RwSignal<Form>,
    options: &'static [(T, &'static str)],
    get: fn(&Form) -> T,
    set: fn(&mut Form, T),
) -> impl IntoView {
    view! {
        <div class="wz-choice" role="radiogroup">
            {options
                .iter()
                .map(|&(value, label)| {
                    let on = move || form.with(|form| get(form) == value);
                    view! {
                        <button
                            type="button"
                            role="radio"
                            aria-checked=move || on().to_string()
                            class:is-on=on
                            on:click=move |_| form.update(|form| set(form, value))
                        >
                            {move || t(label)}
                        </button>
                    }
                })
                .collect_view()}
        </div>
    }
}

const STATUS_FILTERS: [(&str, Option<DriverStatusDto>); 4] = [
    ("wizard.filter.all", None),
    ("wizard.filter.available", Some(DriverStatusDto::Available)),
    ("wizard.status.beta", Some(DriverStatusDto::Beta)),
    ("wizard.filter.planned", Some(DriverStatusDto::Planned)),
];

fn driver_status_key(status: DriverStatusDto) -> &'static str {
    match status {
        DriverStatusDto::Available => "available",
        DriverStatusDto::Beta => "beta",
        DriverStatusDto::Planned => "planned",
    }
}

/// Logo oficial del motor; para los planned sin logo, sus iniciales.
fn driver_icon(driver: &DriverDescriptorDto) -> AnyView {
    let kind = catalog::engine_for_driver(&driver.id);
    let logo = kind
        .and_then(logos::engine_logo)
        .or_else(|| logos::driver_logo(&driver.id));
    if let Some(svg) = logo {
        let color = kind
            .map(|kind| format!("var(--engine-{})", engine(kind).0))
            .unwrap_or_else(|| "var(--brand-300)".to_owned());
        return view! { <Logo svg=Some(svg) size=28 color=color /> }.into_any();
    }
    view! {
        <span class="wz-driver__mark" aria-hidden="true">
            {catalog::initials(&driver.name)}
        </span>
    }
    .into_any()
}

fn driver_card(
    form: RwSignal<Form>,
    inspected: RwSignal<Option<String>>,
    choose: impl Fn(DriverDescriptorDto) + Copy + 'static,
    driver: DriverDescriptorDto,
) -> impl IntoView {
    let id = driver.id.clone();
    let selected_class = {
        let id = id.clone();
        move || catalog::driver_for_engine(form.with(|form| form.engine)) == id.as_str()
    };
    let selected_aria = {
        let id = id.clone();
        move || catalog::driver_for_engine(form.with(|form| form.engine)) == id.as_str()
    };
    let is_inspected = {
        let id = id.clone();
        move || inspected.get().as_deref() == Some(id.as_str())
    };
    let selectable = catalog::is_selectable(driver.status);
    let planned = driver.status == DriverStatusDto::Planned;
    let status_key = driver_status_key(driver.status);
    let status = catalog::driver_status_label(&driver);
    let name = driver.name.clone();
    let family = catalog::family_label(driver.family);
    let protocol = driver.protocol.clone();
    let transports = if driver.transports.is_empty() {
        t("wizard.driver.no_transport").to_owned()
    } else {
        driver.transports.join(", ")
    };
    let version = driver
        .min_version
        .clone()
        .map(|version| tf("wizard.driver.min_version", &[("version", &version)]))
        .unwrap_or_else(|| t("wizard.driver.no_version").to_owned());
    let clickable = driver.clone();

    view! {
        <button
            type="button"
            class="wz-driver"
            class:is-on=selected_class
            class:is-inspected=is_inspected
            class:is-planned=planned
            aria-pressed=move || selected_aria().to_string()
            aria-disabled=move || planned.to_string()
            title=if selectable {
                t("wizard.driver.choose")
            } else {
                t("wizard.driver.planned_title")
            }
            on:click=move |_| choose(clickable.clone())
        >
            <span class="wz-driver__icon">{driver_icon(&driver)}</span>
            <span class="wz-driver__main">
                <span class="wz-driver__title">
                    <strong>{name}</strong>
                    <span
                        class=format!("wz-driver__status wz-driver__status--{status_key}")
                        title=status
                    >
                        {status}
                    </span>
                </span>
                <span class="wz-driver__meta" title=tf(
                    "wizard.driver.meta_title",
                    &[("transports", &transports), ("version", &version)],
                )>
                    {format!("{family} · {protocol}")}
                </span>
                {planned.then(|| view! {
                    <span class="wz-driver__roadmap">{move || t("wizard.driver.roadmap")}</span>
                })}
            </span>
        </button>
    }
}

fn driver_detail(driver: DriverDescriptorDto) -> impl IntoView {
    let status_key = driver_status_key(driver.status);
    let status = catalog::driver_status_label(&driver);
    let family = catalog::family_label(driver.family);
    let protocol = driver.protocol.clone();
    let port = driver
        .default_port
        .map(|port| port.to_string())
        .unwrap_or_else(|| t("wizard.driver.no_port").to_owned());
    let version = driver
        .min_version
        .clone()
        .unwrap_or_else(|| t("wizard.driver.undeclared").to_owned());
    let transports = if driver.transports.is_empty() {
        t("wizard.driver.undeclared").to_owned()
    } else {
        driver.transports.join(", ")
    };
    let auth = if driver.auth.is_empty() {
        t("wizard.driver.undeclared").to_owned()
    } else {
        driver.auth.join(", ")
    };
    let capabilities = driver.capabilities;
    let selectable = catalog::is_selectable(driver.status);
    let name = driver.name.clone();

    view! {
        <aside class="wz-driver-detail" aria-label=move || t("wizard.driver.detail")>
            <div class="wz-driver-detail__head">
                {driver_icon(&driver)}
                <div class="wz-driver-detail__title">
                    <strong>{name}</strong>
                    <span class=format!("wz-driver__status wz-driver__status--{status_key}")>
                        {status}
                    </span>
                    <p class="wz-hint">{format!("{family} · {protocol}")}</p>
                </div>
            </div>
            <dl class="wz-driver-facts">
                <div><dt>{move || t("wizard.field.port")}</dt><dd>{port}</dd></div>
                <div><dt>{move || t("wizard.driver.min_version_label")}</dt><dd>{version}</dd></div>
                <div><dt>{move || t("wizard.driver.transport")}</dt><dd>{transports}</dd></div>
                <div><dt>{move || t("wizard.driver.auth")}</dt><dd>{auth}</dd></div>
            </dl>
            <ul class="wz-caps" aria-label=move || t("wizard.driver.capabilities")>
                {catalog::CAPABILITY_MATRIX
                    .iter()
                    .map(|(label, supported)| {
                        let on = supported(capabilities);
                        view! {
                            <li class=if on { "wz-cap is-on" } else { "wz-cap is-off" }>
                                <span class="wz-cap__dot" aria-hidden="true">
                                    {glyphs::stroke(if on { glyphs::CHECK } else { glyphs::DASH }, 12)}
                                </span>
                                <span>{move || t(label)}</span>
                                <span class="wz-cap__state">{move || if on { t("common.yes") } else { t("common.no") }}</span>
                            </li>
                        }
                    })
                    .collect_view()}
            </ul>
            {(!selectable).then(|| view! {
                <p class="wz-hint wz-hint--warn">
                    {move || t("wizard.driver.planned_hint")}
                </p>
            })}
        </aside>
    }
}

#[component]
fn EngineCatalogStep(form: RwSignal<Form>) -> impl IntoView {
    let drivers = RwSignal::new(None::<Vec<DriverDescriptorDto>>);
    let loading = RwSignal::new(true);
    let load_error = RwSignal::new(None::<String>);
    let query = RwSignal::new(String::new());
    let family = RwSignal::new(None::<EngineFamilyDto>);
    let status = RwSignal::new(None::<DriverStatusDto>);
    let inspected = RwSignal::new(None::<String>);
    let reload = RwSignal::new(0_u64);

    // Al abrir el paso Motor se pide el catálogo estático al motor. Sin Tauri se muestra el
    // aviso y se puede reintentar al volver a la app.
    Effect::new(move |_| {
        let _ = reload.get();
        loading.set(true);
        load_error.set(None);
        if !ipc::is_tauri() {
            loading.set(false);
            load_error.set(Some(t("wizard.catalog.tauri_only").to_owned()));
            return;
        }
        spawn_local(async move {
            match ipc::list_drivers().await {
                Ok(list) => {
                    drivers.set(Some(list));
                    loading.set(false);
                }
                Err(error) => {
                    loading.set(false);
                    load_error.set(Some(error.message().to_owned()));
                }
            }
        });
    });

    let visible = Memo::new(move |_| {
        let needle = query.get();
        let family = family.get();
        let status = status.get();
        drivers.with(|drivers| {
            drivers
                .as_ref()
                .map(|drivers| {
                    catalog::visible(drivers, &needle, family, status)
                        .into_iter()
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    });

    let detail = Memo::new(move |_| {
        let id = inspected.get().unwrap_or_else(|| {
            catalog::driver_for_engine(form.with(|form| form.engine)).to_owned()
        });
        drivers.with(|drivers| {
            drivers
                .as_ref()?
                .iter()
                .find(|driver| driver.id == id)
                .cloned()
        })
    });

    let choose = move |driver: DriverDescriptorDto| {
        inspected.set(Some(driver.id.clone()));
        if !catalog::is_selectable(driver.status) {
            return;
        }
        if let Some(kind) = catalog::engine_for_driver(&driver.id) {
            form.update(|form| form.choose_with_port(kind, driver.default_port));
        }
    };

    let retry = move |_| reload.update(|sequence| *sequence = sequence.wrapping_add(1));

    view! {
        <div class="wz-catalog">
            <div class="wz-catalog__filters">
                <input
                    class="field wz-catalog__search"
                    type="search"
                    placeholder=move || t("wizard.search.placeholder")
                    aria-label=move || t("wizard.search.aria")
                    prop:value=move || query.get()
                    on:input=move |event| query.set(event_target_value(&event))
                />
                <select
                    class="field wz-catalog__family"
                    aria-label=move || t("wizard.filter.family")
                    prop:value=move || {
                        family
                            .get()
                            .map(catalog::family_key)
                            .unwrap_or_default()
                    }
                    on:change=move |event| {
                        family.set(catalog::family_from_key(&event_target_value(&event)));
                    }
                >
                    <option value="">{move || t("wizard.filter.all_families")}</option>
                    {catalog::FAMILIES
                        .iter()
                        .map(|family| {
                            view! {
                                <option value=catalog::family_key(*family)>
                                    {catalog::family_label(*family)}
                                </option>
                            }
                        })
                        .collect_view()}
                </select>
                <div class="wz-status-filter" role="group" aria-label=move || t("wizard.filter.status")>
                    {STATUS_FILTERS
                        .iter()
                        .map(|(label, value)| {
                            let value = *value;
                            let on = move || status.get() == value;
                            view! {
                                <button
                                    type="button"
                                    class="wz-status-filter__item"
                                    class:is-on=on
                                    aria-pressed=move || on().to_string()
                                    on:click=move |_| status.set(value)
                                >
                                    {let label = *label; move || t(label)}
                                </button>
                            }
                        })
                        .collect_view()}
                </div>
            </div>

            <Show when=move || loading.get()>
                <p class="wz-status" role="status">{move || t("wizard.catalog.loading")}</p>
            </Show>
            {move || load_error.get().map(|message| view! {
                <div class="wz-status wz-status--bad" role="alert">
                    <span>{message}</span>
                    <button type="button" class="button button--ghost" on:click=retry>
                        {move || t("common.retry")}
                    </button>
                </div>
            })}

            <div class="wz-driver-grid" role="group" aria-label=move || t("wizard.catalog.aria")>
                {move || visible.get().into_iter().map(|driver| driver_card(
                    form,
                    inspected,
                    choose,
                    driver,
                )).collect_view()}
            </div>

            <Show when=move || {
                !loading.get()
                    && load_error.get().is_none()
                    && visible.get().is_empty()
            }>
                <p class="wz-hint">{move || t("wizard.catalog.empty")}</p>
            </Show>

            {move || detail.get().map(driver_detail)}
        </div>
    }
}

const TLS: &[(TlsModeDto, &str)] = &[
    (TlsModeDto::Disable, "wizard.tls.disabled"),
    (TlsModeDto::Prefer, "wizard.tls.prefer"),
    (TlsModeDto::Require, "wizard.tls.require"),
    (TlsModeDto::VerifyFull, "wizard.tls.verify"),
];

const METHODS: &[(SshMethod, &str)] = &[
    (SshMethod::Agent, "wizard.ssh.agent"),
    (SshMethod::Key, "wizard.ssh.key"),
    (SshMethod::Password, "wizard.field.password"),
];

fn server_step(form: RwSignal<Form>) -> AnyView {
    use arka_db_contract::connection::EngineKindDto as Kind;

    let kind = form.with_untracked(|form| form.engine);
    if kind == Kind::Sqlite {
        return input(
            form,
            t("wizard.field.file"),
            "text",
            t("wizard.field.file_placeholder"),
            |form| &form.path,
            |form, value| form.path = value,
        )
        .into_any();
    }
    let user_label = if kind == Kind::Redis {
        t("wizard.field.user_optional")
    } else {
        t("wizard.field.user")
    };
    let password_label = if kind == Kind::Influxdb {
        t("wizard.field.token")
    } else {
        t("wizard.field.password")
    };
    let database_label = match kind {
        Kind::Redis => t("wizard.field.db_number"),
        Kind::Influxdb => t("wizard.field.bucket"),
        _ => t("wizard.field.database_optional"),
    };
    // «Si se puede» solo tiene sentido donde el protocolo lo negocia.
    let negotiates = negotiates_tls(kind);

    // Memo: los campos solo se recrean al cambiar de método, no en cada tecla.
    let method = Memo::new(move |_| form.with(|form| form.ssh_method));

    view! {
        <div class="wz-row wz-row--host">
            {input(form, t("wizard.field.host"), "text", "db.ejemplo.com", |f| &f.host, |f, v| f.host = v)}
            {input(form, t("wizard.field.port"), "text", "", |f| &f.port, |f, v| f.port = v)}
        </div>
        <div class="wz-row">
            {(kind != Kind::Influxdb).then(|| {
                input(form, user_label, "text", "", |f| &f.username, |f, v| f.username = v)
            })}
            {input(form, password_label, "password", "", |f| &f.password.0, |f, v| {
                f.password = Secret(v);
            })}
        </div>
        {input(form, database_label, "text", "", |f| &f.database, |f, v| f.database = v)}
        <div class="wz-field" class:wz-no-prefer=!negotiates>
            <span>{move || t("wizard.field.tls")}</span>
            {choice(form, TLS, |f| f.tls, Form::set_tls)}
        </div>
        <label class="wz-toggle">
            <input
                type="checkbox"
                prop:checked=move || form.with(|form| form.ssh)
                on:change=move |event| {
                    let on = event_target_checked(&event);
                    form.update(|form| form.ssh = on);
                }
            />
            <span>{move || t("wizard.ssh.enable")}</span>
        </label>
        <Show when=move || form.with(|form| form.ssh)>
            <div class="wz-ssh">
                <p class="wz-hint">
                    {move || t("wizard.ssh.hint")}
                </p>
                <div class="wz-row wz-row--host">
                    {input(form, t("wizard.ssh.host"), "text", "", |f| &f.ssh_host, |f, v| f.ssh_host = v)}
                    {input(form, t("wizard.ssh.port"), "text", "", |f| &f.ssh_port, |f, v| f.ssh_port = v)}
                </div>
                {input(form, t("wizard.ssh.user"), "text", "", |f| &f.ssh_user, |f, v| f.ssh_user = v)}
                {choice(form, METHODS, |f| f.ssh_method, |f, v| {
                    f.ssh_method = v;
                    f.ssh_secret = Secret::default();
                })}
                {move || match method.get() {
                    SshMethod::Agent => view! {
                        <p class="wz-hint">{move || t("wizard.ssh.agent_hint")}</p>
                    }
                    .into_any(),
                    SshMethod::Key => view! {
                        <div class="wz-row">
                            {input(form, t("wizard.ssh.key_path"), "text", "~/.ssh/id_ed25519", |f| &f.ssh_key, |f, v| {
                                f.ssh_key = v;
                            })}
                            {input(form, t("wizard.ssh.passphrase"), "password", "", |f| &f.ssh_secret.0, |f, v| {
                                f.ssh_secret = Secret(v);
                            })}
                        </div>
                    }
                    .into_any(),
                    SshMethod::Password => input(
                        form,
                        t("wizard.ssh.password"),
                        "password",
                        "",
                        |f| &f.ssh_secret.0,
                        |f, v| f.ssh_secret = Secret(v),
                    )
                    .into_any(),
                }}
            </div>
        </Show>
    }
    .into_any()
}

/// Selector de color e icono, compartido por el wizard y el editor.
fn look_fields(form: RwSignal<Form>) -> impl IntoView {
    view! {
        <div class="wz-field">
            <span>{move || t("wizard.field.color")}</span>
            <div class="wz-swatches">
                <button
                    type="button"
                    class="wz-swatch wz-swatch--auto"
                    class:is-on=move || form.with(|form| form.color.is_none())
                    title=move || t("wizard.engine_default")
                    on:click=move |_| form.update(|form| form.color = None)
                >
                    {move || t("wizard.color_auto")}
                </button>
                {COLORS
                    .into_iter()
                    .map(|color| view! {
                        <button
                            type="button"
                            class="wz-swatch"
                            class:is-on=move || form.with(|form| form.color.as_deref() == Some(color))
                            style=format!("background:{color}")
                            aria-label=move || tf("wizard.color_aria", &[("color", color)])
                            on:click=move |_| form.update(|form| form.color = Some(color.to_owned()))
                        ></button>
                    })
                    .collect_view()}
                <input
                    type="color"
                    class="wz-picker"
                    aria-label=move || t("wizard.color_other")
                    prop:value=move || form.with(|form| form.color.clone().unwrap_or_else(|| "#ff7a18".to_owned()))
                    on:input=move |event| {
                        let value = event_target_value(&event);
                        form.update(|form| form.color = Some(value));
                    }
                />
            </div>
        </div>
        <div class="wz-field">
            <span>{move || t("wizard.field.icon")}</span>
            <div class="wz-swatches">
                {std::iter::once(None)
                    .chain(CUSTOM.iter().map(Some))
                    .map(|option| {
                        let key = option.map(|(key, _, _)| (*key).to_owned());
                        let name = option.map_or("wizard.engine_default", |(_, name, _)| *name);
                        let selected = key.clone();
                        let shown = key.clone();
                        view! {
                            <button
                                type="button"
                                class="wz-icon"
                                class:is-on=move || form.with(|form| form.icon == selected)
                                title=move || t(name)
                                on:click=move |_| form.update(|form| form.icon = key.clone())
                            >
                                {move || {
                                    let (kind, color) = form.with(|form| (form.engine, form.color.clone()));
                                    view! {
                                        <ConnectionIcon engine_kind=kind icon=shown.clone() color=color size=26 />
                                    }
                                }}
                            </button>
                        }
                    })
                    .collect_view()}
            </div>
        </div>
    }
}

const ENVIRONMENTS: &[(EnvironmentDto, &str)] = &[
    (EnvironmentDto::Dev, "wizard.env.dev"),
    (EnvironmentDto::Test, "wizard.env.test"),
    (EnvironmentDto::Staging, "wizard.env.staging"),
    (EnvironmentDto::Prod, "wizard.env.prod"),
];

fn look_step(form: RwSignal<Form>) -> impl IntoView {
    let locked = Memo::new(move |_| form.with(|form| form.locked_by_environment()));
    view! {
        {input(form, t("settings.profile.name"), "text", t("wizard.field.name_placeholder"), |f| &f.name, |f, v| f.name = v)}
        <div class="wz-row">
            <div class="wz-field">
                <span>{move || t("wizard.field.environment")}</span>
                {choice(form, ENVIRONMENTS, |f| f.environment, |f, v| f.set_environment(v))}
            </div>
            {input(form, t("wizard.field.label"), "text", t("wizard.field.label_placeholder"), |f| {
                &f.environment_label
            }, |f, v| f.environment_label = v)}
        </div>
        <label class="wz-toggle" class:wz-toggle--locked=move || locked.get()>
            <input
                type="checkbox"
                prop:checked=move || form.with(|form| form.read_only)
                prop:disabled=move || locked.get()
                on:change=move |event| {
                    let on = event_target_checked(&event);
                    form.update(|form| form.set_read_only(on));
                }
            />
            <span>{move || t("sidebar.read_only")}</span>
        </label>
        <Show when=move || locked.get()>
            <p class="wz-hint wz-hint--warn">
                {move || t("wizard.read_only.prod_hint")}
            </p>
        </Show>
        <Show when=move || !locked.get()>
            <p class="wz-hint">
                {move || t("wizard.read_only.hint")}
            </p>
        </Show>
        {input(form, t("wizard.field.group"), "text", t("wizard.field.group_placeholder"), |f| &f.group, |f, v| {
            f.group = v;
        })}
        <label class="wz-toggle">
            <input
                type="checkbox"
                prop:checked=move || form.with(|form| form.favorite)
                on:change=move |event| {
                    let on = event_target_checked(&event);
                    form.update(|form| form.favorite = on);
                }
            />
            <span>{move || t("sidebar.favorite_add")}</span>
        </label>
        {look_fields(form)}
    }
}

fn summary_step(form: RwSignal<Form>) -> impl IntoView {
    let draft = form.with_untracked(Form::draft);
    let target = if draft.path.is_empty() {
        format!("{}:{}", draft.host, draft.port)
    } else {
        draft.path.clone()
    };
    let tunnel = draft
        .ssh
        .as_ref()
        .map(|ssh| format!("{}@{}:{}", ssh.user, ssh.host, ssh.port));
    let has_secret =
        draft.password.is_some() || !form.with_untracked(|f| f.ssh_secret.0.is_empty());

    view! {
        <div class="wz-summary">
            <ConnectionIcon engine_kind=draft.engine icon=draft.icon.clone() color=draft.color.clone() size=48 />
            <div>
                <strong class="wz-summary__name">{draft.name}</strong>
                <p>
                    {engine(draft.engine).1}
                    " · "
                    <span class="wz-summary__target">{target}</span>
                </p>
                <p>{display_environment_label(draft.environment, draft.environment_label.as_deref())}</p>
                {draft.read_only.unwrap_or(false).then(|| view! { <p>{lock_icon()} {move || t("sidebar.read_only")}</p> })}
                {tunnel.map(|tunnel| view! { <p>{tf("wizard.summary.tunnel", &[("tunnel", &tunnel)])}</p> })}
                {has_secret.then(|| view! { <p>{move || t("wizard.summary.keychain")}</p> })}
            </div>
        </div>
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Outcome {
    Busy(&'static str),
    Good(String),
    Bad(String),
}

#[component]
pub fn ConnectionDialog(dialog: Dialog) -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let appearance = match &dialog {
        Dialog::Appearance(id) => Some(id.clone()),
        _ => None,
    };
    let editing = match &dialog {
        Dialog::Edit(id) => Some(id.clone()),
        _ => None,
    };
    let initial = appearance
        .as_ref()
        .or(editing.as_ref())
        .and_then(|id| workspace.targets.with_untracked(|map| map.get(id).cloned()))
        .map(|summary| Form {
            engine: summary.engine,
            name: summary.name,
            environment: summary.environment,
            environment_label: summary.environment_label.unwrap_or_default(),
            read_only: summary.read_only || summary.environment == EnvironmentDto::Prod,
            read_only_touched: summary.read_only,
            color: summary.color,
            icon: summary.icon,
            group: summary.group.unwrap_or_default(),
            favorite: summary.favorite,
            ..Form::default()
        })
        .unwrap_or_default();
    // Lo guardado (o el formulario vacío): si no ha cambiado, cerrar no pierde nada.
    let baseline = StoredValue::new(initial.clone());
    let form = RwSignal::new(initial);
    let step = RwSignal::new(Step::Engine);
    let outcome = RwSignal::new(None::<Outcome>);
    // El detalle seguro llega por IPC: hasta entonces no se puede guardar.
    let loading = RwSignal::new(editing.is_some());
    let loaded = RwSignal::new(editing.is_none());
    let close = move || workspace.dialog.set(None);
    let confirm_close = RwSignal::new(false);
    let saving = StoredValue::new(false);
    // Cada cambio del formulario y cada prueba suben el turno: un resultado tardío se descarta.
    let test_turn = StoredValue::new(0_u64);
    let next_turn = move || {
        test_turn.update_value(|turn| *turn = turn.wrapping_add(1));
        test_turn.get_value()
    };
    // Confirmación al guardar una conexión nueva: nombre guardado mientras se muestra.
    let saved = RwSignal::new(None::<String>);
    let dialog_ref = NodeRef::<leptos::html::Div>::new();
    let done_ref = NodeRef::<leptos::html::Button>::new();

    if let Some(id) = editing.clone() {
        wasm_bindgen_futures::spawn_local(async move {
            match ipc::read_connection(id).await {
                Ok(detail) => {
                    let detail = Form::from_detail(&detail);
                    baseline.set_value(detail.clone());
                    form.set(detail);
                    loaded.set(true);
                }
                Err(error) => {
                    let _ = outcome.try_set(Some(Outcome::Bad(error.message().to_owned())));
                }
            }
            loading.set(false);
        });
    }

    // Un cambio en el formulario deja obsoleto el resultado de la prueba.
    Effect::new(move |previous: Option<()>| {
        form.track();
        if previous.is_some() {
            next_turn();
            if !saving.get_value() {
                outcome.set(None);
            }
        }
    });

    let tested = StoredValue::new(editing.clone());
    let test = move |_| {
        let draft = form.with_untracked(Form::draft);
        let turn = next_turn();
        let connection = tested.get_value();
        outcome.set(Some(Outcome::Busy(t("wizard.testing"))));
        wasm_bindgen_futures::spawn_local(async move {
            let engine_name = engine(draft.engine).1;
            let result = match ipc::test_connection(draft, connection).await {
                Ok(test) => Outcome::Good(tf(
                    "wizard.test.ok",
                    &[
                        ("latency", &test.latency_ms.to_string()),
                        ("engine", engine_name),
                        ("version", &test.server_version),
                        ("databases", &test.databases.to_string()),
                    ],
                )),
                Err(error) => Outcome::Bad(error.message().to_owned()),
            };
            // El diálogo puede haberse cerrado, o el formulario ya no es el que se probó.
            if test_turn.try_get_value() == Some(turn) {
                outcome.set(Some(result));
            }
        });
    };

    let save = {
        let appearance = appearance.clone();
        let editing = editing.clone();
        move |_| {
            let appearance = appearance.clone();
            let editing = editing.clone();
            let draft = form.with_untracked(Form::draft);
            let creating = appearance.is_none() && editing.is_none();
            next_turn();
            saving.set_value(true);
            outcome.set(Some(Outcome::Busy(t("wizard.saving"))));
            let edited = editing.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let result = match (appearance, editing) {
                    (Some(id), _) => ipc::update_appearance(id, draft.color, draft.icon)
                        .await
                        .map(|_| None),
                    (None, Some(id)) => ipc::update_connection(id, draft.clone())
                        .await
                        .map(|_| None),
                    (None, None) => ipc::create_connection(draft.clone()).await.map(Some),
                };
                saving.set_value(false);
                match result {
                    Ok(id) => {
                        // El catálogo leído puede ser de otro servidor u otra base.
                        if let Some(edited) = edited {
                            workspace.forget_connection(&edited);
                        }
                        workspace.refresh();
                        if let (true, Some(id)) = (creating, id) {
                            workspace.add_pending_connection(
                                id,
                                draft.name.clone(),
                                draft.engine,
                                draft.environment,
                            );
                            let _ = outcome.try_set(None);
                            let _ = saved.try_set(Some(draft.name.clone()));
                        } else if saved.try_get_untracked().is_some() {
                            // Solo si este diálogo sigue abierto: podría haber otro.
                            workspace.dialog.set(None);
                        }
                    }
                    Err(error) => {
                        let _ = outcome.try_set(Some(Outcome::Bad(error.message().to_owned())));
                    }
                }
            });
        }
    };

    // Cancelar, Esc y el fondo preguntan antes de tirar lo que se ha escrito.
    let request_close = move || {
        let dirty = saved.with_untracked(Option::is_none)
            && form.with_untracked(|form| baseline.with_value(|baseline| form != baseline));
        if dirty {
            confirm_close.set(true);
        } else {
            close();
        }
    };
    on_document_keydown(move |event| {
        if event.key() == "Escape" && !event.default_prevented() && !confirm_close.get_untracked() {
            event.prevent_default();
            event.stop_propagation();
            request_close();
        }
    });

    let busy = move || loading.get() || matches!(outcome.get(), Some(Outcome::Busy(_)));
    let status = move || {
        if loading.get() {
            return Some(
                view! { <p class="wz-status">{move || t("wizard.loading_connection")}</p> }
                    .into_any(),
            );
        }
        outcome.get().map(|outcome| match outcome {
            Outcome::Busy(text) => view! { <p class="wz-status">{text}</p> }.into_any(),
            Outcome::Good(text) => {
                view! { <p class="wz-status wz-status--good" role="status">{check_icon()} {text}</p> }.into_any()
            }
            Outcome::Bad(text) => {
                view! { <p class="wz-status wz-status--bad" role="alert">{close_icon()} {text}</p> }.into_any()
            }
        })
    };

    let body = if appearance.is_some() {
        view! {
            <header class="wz-header">
                <h2>{move || tf("wizard.look_title", &[("name", &form.with(|f| f.name.clone()))])}</h2>
                <p class="wz-hint">{move || t("wizard.look_hint")}</p>
            </header>
            <div class="wz-body">{look_fields(form)} {status}</div>
            <footer class="wz-footer">
                <button type="button" class="button button--ghost" on:click=move |_| request_close()>{move || t("common.cancel")}</button>
                <button type="button" class="button button--primary" disabled=busy on:click=save>{move || t("common.save")}</button>
            </footer>
        }
        .into_any()
    } else if editing.is_some() {
        // Editar no repite el wizard de alta: toda la configuración en una sola vista (F-01).
        let problem = move || {
            form.with(|form| {
                form.problem(Step::Server)
                    .or_else(|| form.problem(Step::Look))
            })
        };
        view! {
            <header class="wz-header">
                <h2>{move || t("sidebar.edit")}</h2>
                <p class="wz-hint">
                    {move || t("wizard.edit.lead")}
                </p>
                <p class="wz-hint">
                    {move || tf("wizard.edit.engine", &[("engine", engine(form.with(|form| form.engine)).1)])}
                </p>
            </header>
            <div class="wz-body">
                <section class="wz-section">
                    <h3>{move || t("topbar.hit.connection")}</h3>
                    {server_step(form)}
                </section>
                <section class="wz-section">
                    <h3>{move || t("wizard.edit.look")}</h3>
                    {look_step(form)}
                </section>
                {status}
            </div>
            <footer class="wz-footer">
                <button type="button" class="button button--ghost" on:click=move |_| request_close()>{move || t("common.cancel")}</button>
                <span class="wz-footer__hint">{problem}</span>
                <button type="button" class="button" disabled=busy on:click=test>
                    {move || t("wizard.test")}
                </button>
                <button
                    type="button"
                    class="button button--primary"
                    disabled=move || busy() || !loaded.get() || problem().is_some()
                    on:click=save
                >
                    {move || t("wizard.save_changes")}
                </button>
            </footer>
        }
        .into_any()
    } else {
        let problem = move || form.with(|form| form.problem(step.get()));
        let title = if editing.is_some() {
            t("sidebar.edit")
        } else {
            t("action.new_connection")
        };
        let save_label = if editing.is_some() {
            t("wizard.save_changes")
        } else {
            t("common.save")
        };
        view! {
            <header class="wz-header">
                <h2>{title}</h2>
                <ol class="wz-steps" aria-label=move || t("wizard.steps")>
                    {Step::ALL
                        .into_iter()
                        .map(|item| view! {
                            <li
                                class:is-on=move || step.get() == item
                                class:is-done=move || { step.get().index() > item.index() }
                                aria-current=move || (step.get() == item).then_some("step")
                            >
                                <span class="wz-steps__index">{format!("{:02}", item.index() + 1)}</span>
                                <span>{item.title()}</span>
                            </li>
                        })
                        .collect_view()}
                </ol>
            </header>
            <div class="wz-body">
                {move || match step.get() {
                    Step::Engine => view! { <EngineCatalogStep form=form /> }.into_any(),
                    Step::Server => server_step(form),
                    Step::Look => look_step(form).into_any(),
                    Step::Summary => summary_step(form).into_any(),
                }}
                {status}
            </div>
            <footer class="wz-footer">
                <button type="button" class="button button--ghost" on:click=move |_| request_close()>{move || t("common.cancel")}</button>
                <span class="wz-footer__hint">{problem}</span>
                <Show when=move || step.get() != Step::Engine>
                    <button type="button" class="button" on:click=move |_| {
                        outcome.set(None);
                        step.set(Step::ALL[step.get_untracked().index() - 1]);
                    }>{glyphs::stroke(glyphs::ARROW_LEFT, 14)}<span>{move || t("wizard.back")}</span></button>
                </Show>
                {
                    let save = save.clone();
                    move || if step.get() == Step::Summary {
                        view! {
                            <button type="button" class="button" disabled=move || busy() || !loaded.get() on:click=test>{move || t("wizard.test")}</button>
                            <button type="button" class="button button--primary" disabled=move || busy() || !loaded.get() || problem().is_some() on:click=save.clone()>{save_label}</button>
                        }
                        .into_any()
                    } else {
                        view! {
                            <button
                                type="button"
                                class="button button--primary"
                                disabled=move || problem().is_some() || !loaded.get()
                                on:click=move |_| step.set(Step::ALL[step.get_untracked().index() + 1])
                            >
                                <span>{move || t("common.next")}</span>
                                {glyphs::stroke(glyphs::ARROW_RIGHT, 14)}
                            </button>
                        }
                        .into_any()
                    }
                }
            </footer>
        }
        .into_any()
    };

    let compact = appearance.is_some();
    let add_another = move |_| {
        baseline.set_value(Form::default());
        form.set(Form::default());
        step.set(Step::Engine);
        outcome.set(None);
        saved.set(None);
    };
    let saved_view = move || {
        saved.get().map(|name| {
            request_animation_frame(move || {
                if let Some(button) = done_ref.try_get_untracked().flatten() {
                    let _ = button.focus();
                }
            });
            view! {
                <section class="wz-saved" role="status" aria-live="polite">
                    <span class="wz-saved__mark">{check_icon()}</span>
                    <h3>{name}</h3>
                    <p>
                        {move || t("wizard.saved")}
                    </p>
                </section>
                <footer class="wz-footer">
                    <button type="button" class="button button--ghost" on:click=add_another>
                        {move || t("wizard.add_another")}
                    </button>
                    <button type="button" class="button button--primary" node_ref=done_ref
                        on:click=move |_| close()>
                        {move || t("wizard.view_on_chart")}
                    </button>
                </footer>
            }
        })
    };

    // Foco inicial dentro del diálogo para que Tab quede atrapado desde el principio.
    request_animation_frame(move || {
        if let Some(dialog) = dialog_ref.try_get_untracked().flatten() {
            let _ = dialog.focus();
        }
    });

    view! {
        <div class="wz-backdrop" on:click=move |_| {
            if !busy() {
                request_close();
            }
        }>
            <div
                class="wz"
                class:wz--compact=compact
                role="dialog"
                aria-modal="true"
                aria-label=move || t("topbar.hit.connection")
                tabindex="-1"
                node_ref=dialog_ref
                on:keydown=tab_trap(dialog_ref)
                on:click=|event| event.stop_propagation()
            >
                <div class="wz-flow" class:is-hidden=move || saved.with(Option::is_some)>
                    {body}
                </div>
                {saved_view}
            </div>
        </div>
        <Show when=move || confirm_close.get()>
            <ConfirmDialog
                title="wizard.leave.title"
                body="wizard.leave.body"
                confirm="wizard.leave.discard"
                keep="wizard.leave.keep"
                on_confirm=Callback::new(move |_| close())
                on_keep=Callback::new(move |_| confirm_close.set(false))
            />
        </Show>
    }
}
