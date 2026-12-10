// SPDX-License-Identifier: GPL-3.0-or-later

//! Diálogo de conexión: wizard de cuatro pasos y editor de color e icono.

use arka_db_contract::connection::{EnvironmentDto, Secret, TlsModeDto};
use arka_db_contract::driver::{DriverDescriptorDto, DriverStatusDto, EngineFamilyDto};
use leptos::prelude::*;

use super::catalog;
use super::dialog::{check_icon, close_icon, lock_icon, tab_trap};
use super::model::{Form, SshMethod, Step};
use crate::features::icons::{engine, ConnectionIcon, CUSTOM};
use crate::features::logos::{self, Logo};
use crate::features::map::{Dialog, Workspace};
use crate::features::tree::model::display_environment_label;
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
                            {label}
                        </button>
                    }
                })
                .collect_view()}
        </div>
    }
}

const STATUS_FILTERS: [(&str, Option<DriverStatusDto>); 4] = [
    ("Todos", None),
    ("Disponibles", Some(DriverStatusDto::Available)),
    ("Beta", Some(DriverStatusDto::Beta)),
    ("Previstos", Some(DriverStatusDto::Planned)),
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
        "sin transporte declarado".to_owned()
    } else {
        driver.transports.join(", ")
    };
    let version = driver
        .min_version
        .clone()
        .map(|version| format!("v{version} o superior"))
        .unwrap_or_else(|| "versión sin declarar".to_owned());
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
                "Elegir este motor"
            } else {
                "Previsto: aún no se puede conectar"
            }
            on:click=move |_| choose(clickable.clone())
        >
            <span class="wz-driver__icon">{driver_icon(&driver)}</span>
            <span class="wz-driver__main">
                <span class="wz-driver__title">
                    <strong>{name}</strong>
                    <span class=format!("wz-driver__status wz-driver__status--{status_key}")>
                        {status}
                    </span>
                </span>
                <span class="wz-driver__meta" title=format!("Transporte: {transports} · Requiere {version}")>
                    {format!("{family} · {protocol}")}
                </span>
                {planned.then(|| view! {
                    <span class="wz-driver__roadmap">"Hoja de ruta · aún no conectable"</span>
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
        .unwrap_or_else(|| "No usa puerto".to_owned());
    let version = driver
        .min_version
        .clone()
        .unwrap_or_else(|| "Sin declarar".to_owned());
    let transports = if driver.transports.is_empty() {
        "Sin declarar".to_owned()
    } else {
        driver.transports.join(", ")
    };
    let auth = if driver.auth.is_empty() {
        "Sin declarar".to_owned()
    } else {
        driver.auth.join(", ")
    };
    let capabilities = driver.capabilities;
    let selectable = catalog::is_selectable(driver.status);
    let name = driver.name.clone();

    view! {
        <aside class="wz-driver-detail" aria-label="Ficha del motor">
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
                <div><dt>"Puerto"</dt><dd>{port}</dd></div>
                <div><dt>"Versión mínima"</dt><dd>{version}</dd></div>
                <div><dt>"Transporte"</dt><dd>{transports}</dd></div>
                <div><dt>"Autenticación"</dt><dd>{auth}</dd></div>
            </dl>
            <ul class="wz-caps" aria-label="Capacidades declaradas">
                {catalog::CAPABILITY_MATRIX
                    .iter()
                    .map(|(label, supported)| {
                        let on = supported(capabilities);
                        view! {
                            <li class=if on { "wz-cap is-on" } else { "wz-cap is-off" }>
                                <span class="wz-cap__dot" aria-hidden="true">
                                    {if on { "✓" } else { "—" }}
                                </span>
                                <span>{*label}</span>
                                <span class="wz-cap__state">{if on { "Sí" } else { "No" }}</span>
                            </li>
                        }
                    })
                    .collect_view()}
            </ul>
            {(!selectable).then(|| view! {
                <p class="wz-hint wz-hint--warn">
                    "Previsto: aparece en la hoja de ruta, pero aún no se puede elegir para una conexión."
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
            load_error.set(Some(
                "El catálogo solo está disponible dentro de la app Tauri.".to_owned(),
            ));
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
                    placeholder="Buscar por nombre o protocolo"
                    aria-label="Buscar motor"
                    prop:value=move || query.get()
                    on:input=move |event| query.set(event_target_value(&event))
                />
                <select
                    class="field wz-catalog__family"
                    aria-label="Filtrar por familia"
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
                    <option value="">"Todas las familias"</option>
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
                <div class="wz-status-filter" role="group" aria-label="Filtrar por estado">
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
                                    {*label}
                                </button>
                            }
                        })
                        .collect_view()}
                </div>
            </div>

            <Show when=move || loading.get()>
                <p class="wz-status" role="status">"Cargando catálogo de motores…"</p>
            </Show>
            {move || load_error.get().map(|message| view! {
                <div class="wz-status wz-status--bad" role="alert">
                    <span>{message}</span>
                    <button type="button" class="button button--ghost" on:click=retry>
                        "Reintentar"
                    </button>
                </div>
            })}

            <div class="wz-driver-grid" role="group" aria-label="Catálogo de motores">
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
                <p class="wz-hint">"Ningún motor coincide con la búsqueda o los filtros."</p>
            </Show>

            {move || detail.get().map(driver_detail)}
        </div>
    }
}

const TLS: &[(TlsModeDto, &str)] = &[
    (TlsModeDto::Disable, "Sin cifrar"),
    (TlsModeDto::Prefer, "Si se puede"),
    (TlsModeDto::Require, "Obligatorio"),
    (TlsModeDto::VerifyFull, "Verificar certificado"),
];

const METHODS: &[(SshMethod, &str)] = &[
    (SshMethod::Agent, "Agente SSH"),
    (SshMethod::Key, "Clave privada"),
    (SshMethod::Password, "Contraseña"),
];

fn server_step(form: RwSignal<Form>) -> AnyView {
    use arka_db_contract::connection::EngineKindDto as Kind;

    let kind = form.with_untracked(|form| form.engine);
    if kind == Kind::Sqlite {
        return input(
            form,
            "Archivo de la base de datos",
            "text",
            "/ruta/a/mi-base.db",
            |form| &form.path,
            |form, value| form.path = value,
        )
        .into_any();
    }
    let user_label = if kind == Kind::Redis {
        "Usuario (opcional)"
    } else {
        "Usuario"
    };
    let password_label = if kind == Kind::Influxdb {
        "Token de API"
    } else {
        "Contraseña"
    };
    let database_label = match kind {
        Kind::Redis => "Número de base (opcional)",
        Kind::Influxdb => "Bucket (opcional)",
        _ => "Base de datos (opcional)",
    };
    // «Si se puede» solo tiene sentido donde el protocolo lo negocia.
    let negotiates = matches!(kind, Kind::Mysql | Kind::Mariadb | Kind::Postgres);

    // Memo: los campos solo se recrean al cambiar de método, no en cada tecla.
    let method = Memo::new(move |_| form.with(|form| form.ssh_method));

    view! {
        <div class="wz-row wz-row--host">
            {input(form, "Servidor", "text", "db.ejemplo.com", |f| &f.host, |f, v| f.host = v)}
            {input(form, "Puerto", "text", "", |f| &f.port, |f, v| f.port = v)}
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
            <span>"Cifrado TLS"</span>
            {choice(form, TLS, |f| f.tls, |f, v| f.tls = v)}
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
            <span>"Conectar a través de un túnel SSH"</span>
        </label>
        <Show when=move || form.with(|form| form.ssh)>
            <div class="wz-ssh">
                <p class="wz-hint">
                    "El «Servidor» de arriba es el que ve la máquina SSH (a menudo 127.0.0.1)."
                </p>
                <div class="wz-row wz-row--host">
                    {input(form, "Servidor SSH", "text", "", |f| &f.ssh_host, |f, v| f.ssh_host = v)}
                    {input(form, "Puerto SSH", "text", "", |f| &f.ssh_port, |f, v| f.ssh_port = v)}
                </div>
                {input(form, "Usuario SSH", "text", "", |f| &f.ssh_user, |f, v| f.ssh_user = v)}
                {choice(form, METHODS, |f| f.ssh_method, |f, v| {
                    f.ssh_method = v;
                    f.ssh_secret = Secret::default();
                })}
                {move || match method.get() {
                    SshMethod::Agent => view! {
                        <p class="wz-hint">"Se usan tu agente SSH y tus claves habituales."</p>
                    }
                    .into_any(),
                    SshMethod::Key => view! {
                        <div class="wz-row">
                            {input(form, "Ruta de la clave", "text", "~/.ssh/id_ed25519", |f| &f.ssh_key, |f, v| {
                                f.ssh_key = v;
                            })}
                            {input(form, "Frase de la clave (si tiene)", "password", "", |f| &f.ssh_secret.0, |f, v| {
                                f.ssh_secret = Secret(v);
                            })}
                        </div>
                    }
                    .into_any(),
                    SshMethod::Password => input(
                        form,
                        "Contraseña SSH",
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
            <span>"Color"</span>
            <div class="wz-swatches">
                <button
                    type="button"
                    class="wz-swatch wz-swatch--auto"
                    class:is-on=move || form.with(|form| form.color.is_none())
                    title="El del motor"
                    on:click=move |_| form.update(|form| form.color = None)
                >
                    "Auto"
                </button>
                {COLORS
                    .into_iter()
                    .map(|color| view! {
                        <button
                            type="button"
                            class="wz-swatch"
                            class:is-on=move || form.with(|form| form.color.as_deref() == Some(color))
                            style=format!("background:{color}")
                            aria-label=format!("Color {color}")
                            on:click=move |_| form.update(|form| form.color = Some(color.to_owned()))
                        ></button>
                    })
                    .collect_view()}
                <input
                    type="color"
                    class="wz-picker"
                    aria-label="Otro color"
                    prop:value=move || form.with(|form| form.color.clone().unwrap_or_else(|| "#ff7a18".to_owned()))
                    on:input=move |event| {
                        let value = event_target_value(&event);
                        form.update(|form| form.color = Some(value));
                    }
                />
            </div>
        </div>
        <div class="wz-field">
            <span>"Icono"</span>
            <div class="wz-swatches">
                {std::iter::once(None)
                    .chain(CUSTOM.iter().map(Some))
                    .map(|option| {
                        let key = option.map(|(key, _, _)| (*key).to_owned());
                        let name = option.map_or("El del motor", |(_, name, _)| *name);
                        let selected = key.clone();
                        let shown = key.clone();
                        view! {
                            <button
                                type="button"
                                class="wz-icon"
                                class:is-on=move || form.with(|form| form.icon == selected)
                                title=name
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
    (EnvironmentDto::Dev, "Development"),
    (EnvironmentDto::Test, "Test"),
    (EnvironmentDto::Staging, "Staging"),
    (EnvironmentDto::Prod, "Production"),
];

fn look_step(form: RwSignal<Form>) -> impl IntoView {
    let locked = Memo::new(move |_| form.with(|form| form.locked_by_environment()));
    view! {
        {input(form, "Nombre", "text", "Mi tienda", |f| &f.name, |f, v| f.name = v)}
        <div class="wz-row">
            <div class="wz-field">
                <span>"Entorno"</span>
                {choice(form, ENVIRONMENTS, |f| f.environment, |f, v| f.set_environment(v))}
            </div>
            {input(form, "Etiqueta personalizada (opcional)", "text", "p. ej. Preproducción", |f| {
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
            <span>"Solo lectura"</span>
        </label>
        <Show when=move || locked.get()>
            <p class="wz-hint wz-hint--warn">
                "Producción siempre es de solo lectura. El desbloqueo pide confirmación tipada por sesión."
            </p>
        </Show>
        <Show when=move || !locked.get()>
            <p class="wz-hint">
                "Con solo lectura se puede consultar, pero no modificar datos. Puedes cambiarlo cuando quieras."
            </p>
        </Show>
        {input(form, "Grupo (opcional)", "text", "Equipo, proyecto…", |f| &f.group, |f, v| {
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
            <span>"Marcar como favorito"</span>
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
                {draft.read_only.unwrap_or(false).then(|| view! { <p>{lock_icon()}"Solo lectura"</p> })}
                {tunnel.map(|tunnel| view! { <p>{format!("Túnel SSH: {tunnel}")}</p> })}
                {has_secret.then(|| view! { <p>"Las contraseñas se guardan en el llavero del sistema."</p> })}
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
    let form = RwSignal::new(initial);
    let step = RwSignal::new(Step::Engine);
    let outcome = RwSignal::new(None::<Outcome>);
    // El detalle seguro llega por IPC: hasta entonces no se puede guardar.
    let loading = RwSignal::new(editing.is_some());
    let loaded = RwSignal::new(editing.is_none());
    let close = move || workspace.dialog.set(None);
    // Confirmación al guardar una conexión nueva: nombre guardado mientras se muestra.
    let saved = RwSignal::new(None::<String>);
    let dialog_ref = NodeRef::<leptos::html::Div>::new();
    let done_ref = NodeRef::<leptos::html::Button>::new();

    if let Some(id) = editing.clone() {
        wasm_bindgen_futures::spawn_local(async move {
            match ipc::read_connection(id).await {
                Ok(detail) => {
                    form.set(Form::from_detail(&detail));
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
            outcome.set(None);
        }
    });

    let test = move |_| {
        let draft = form.with_untracked(Form::draft);
        outcome.set(Some(Outcome::Busy("Probando…")));
        wasm_bindgen_futures::spawn_local(async move {
            let engine_name = engine(draft.engine).1;
            let result = match ipc::test_connection(draft).await {
                Ok(test) => Outcome::Good(format!(
                    "Conectado en {} ms · {engine_name} {} · {} bases",
                    test.latency_ms, test.server_version, test.databases
                )),
                Err(error) => Outcome::Bad(error.message().to_owned()),
            };
            // El diálogo puede haberse cerrado mientras tanto.
            let _ = outcome.try_set(Some(result));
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
            outcome.set(Some(Outcome::Busy("Guardando…")));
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
                match result {
                    Ok(id) => {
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
                        } else {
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

    let escape = window_event_listener(leptos::ev::keydown, move |event| {
        if event.key() == "Escape" {
            close();
        }
    });
    on_cleanup(move || escape.remove());

    let busy = move || loading.get() || matches!(outcome.get(), Some(Outcome::Busy(_)));
    let status = move || {
        if loading.get() {
            return Some(view! { <p class="wz-status">"Cargando conexión…"</p> }.into_any());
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
                <h2>{move || format!("Color e icono de {}", form.with(|f| f.name.clone()))}</h2>
                <p class="wz-hint">"El color y el icono identifican la placa; nunca indican su estado."</p>
            </header>
            <div class="wz-body">{look_fields(form)} {status}</div>
            <footer class="wz-footer">
                <button type="button" class="button button--ghost" on:click=move |_| close()>"Cancelar"</button>
                <button type="button" class="button button--primary" disabled=busy on:click=save>"Guardar"</button>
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
                <h2>"Editar conexión"</h2>
                <p class="wz-hint">
                    "Cambia cualquier ajuste y guarda. Las contraseñas guardadas se conservan si no escribes otra."
                </p>
                <p class="wz-hint">
                    {move || format!("Motor: {}", engine(form.with(|form| form.engine)).1)}
                </p>
            </header>
            <div class="wz-body">
                <section class="wz-section">
                    <h3>"Conexión"</h3>
                    {server_step(form)}
                </section>
                <section class="wz-section">
                    <h3>"Apariencia y entorno"</h3>
                    {look_step(form)}
                </section>
                {status}
            </div>
            <footer class="wz-footer">
                <button type="button" class="button button--ghost" on:click=move |_| close()>"Cancelar"</button>
                <span class="wz-footer__hint">{problem}</span>
                <button type="button" class="button" disabled=busy on:click=test>
                    "Probar conexión"
                </button>
                <button
                    type="button"
                    class="button button--primary"
                    disabled=move || busy() || !loaded.get() || problem().is_some()
                    on:click=save
                >
                    "Guardar cambios"
                </button>
            </footer>
        }
        .into_any()
    } else {
        let problem = move || form.with(|form| form.problem(step.get()));
        let title = if editing.is_some() {
            "Editar conexión"
        } else {
            "Nueva conexión"
        };
        let save_label = if editing.is_some() {
            "Guardar cambios"
        } else {
            "Guardar"
        };
        view! {
            <header class="wz-header">
                <h2>{title}</h2>
                <ol class="wz-steps" aria-label="Pasos">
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
                <button type="button" class="button button--ghost" on:click=move |_| close()>"Cancelar"</button>
                <span class="wz-footer__hint">{problem}</span>
                <Show when=move || step.get() != Step::Engine>
                    <button type="button" class="button" on:click=move |_| {
                        outcome.set(None);
                        step.set(Step::ALL[step.get_untracked().index() - 1]);
                    }>"Atrás"</button>
                </Show>
                {
                    let save = save.clone();
                    move || if step.get() == Step::Summary {
                        view! {
                            <button type="button" class="button" disabled=move || busy() || !loaded.get() on:click=test>"Probar conexión"</button>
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
                                "Siguiente →"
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
        form.set(Form::default());
        step.set(Step::Engine);
        outcome.set(None);
        saved.set(None);
    };
    let saved_view = move || {
        saved.get().map(|name| {
            request_animation_frame(move || {
                if let Some(button) = done_ref.get_untracked() {
                    let _ = button.focus();
                }
            });
            view! {
                <section class="wz-saved" role="status" aria-live="polite">
                    <span class="wz-saved__mark">{check_icon()}</span>
                    <h3>{name}</h3>
                    <p>
                        "Conexión guardada. Ya aparece en la carta y en la columna de servidores; "
                        "las contraseñas quedan en el llavero del sistema."
                    </p>
                </section>
                <footer class="wz-footer">
                    <button type="button" class="button button--ghost" on:click=add_another>
                        "Añadir otra"
                    </button>
                    <button type="button" class="button button--primary" node_ref=done_ref
                        on:click=move |_| close()>
                        "Ver en la carta"
                    </button>
                </footer>
            }
        })
    };

    // Foco inicial dentro del diálogo para que Tab quede atrapado desde el principio.
    request_animation_frame(move || {
        if let Some(dialog) = dialog_ref.get_untracked() {
            let _ = dialog.focus();
        }
    });

    view! {
        <div class="wz-backdrop" on:click=move |_| {
            if !busy() {
                close();
            }
        }>
            <div
                class="wz"
                class:wz--compact=compact
                role="dialog"
                aria-modal="true"
                aria-label="Conexión"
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
    }
}
