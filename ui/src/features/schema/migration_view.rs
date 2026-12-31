// SPDX-License-Identifier: GPL-3.0-or-later

//! Diálogos de comparación de esquemas, plan de migración y aplicación segura (F-09.2–F-09.4).
//!
//! La UI solo pide `schema.diff`, `schema.plan` y `schema.apply_migration`; el riesgo, el SQL y
//! el token los calcula el dominio. Aplicar exige revisar la vista previa y, en producción
//! destructiva, escribir el nombre exacto del esquema destino.

use std::collections::BTreeMap;

use crate::features::map::glyphs;
use arka_db_contract::query::QueryPreviewDto;
use arka_db_contract::schema::{
    ChangeKindDto, MigrationOutcomeDto, MigrationPlanDto, MigrationStepDto, RiskDto, SchemaDiffDto,
    SchemaTargetDto,
};
use leptos::html::Div;
use leptos::prelude::*;
use wasm_bindgen_futures::spawn_local;

use crate::features::data::model::confirmation_required;
use crate::features::download::{build_filename, download};
use crate::features::keys::on_document_keydown;
use crate::features::map::Workspace;
use crate::features::schema::migration::{
    apply_blocker, diff_counts, diff_objects, display_sql, expected_confirmation_name, failed_step,
    kind_class, kind_label, kind_symbol, manual_step_orders, ordered_steps, plan_is_destructive,
    plan_summary, prepare_apply, risk_class, risk_label, risk_symbol, script_for_display,
    typed_confirmation_matches, typed_confirmation_required, validate_targets, KindFilter,
    RiskFilter,
};
use crate::i18n::{t, tf};
use crate::ipc;

/// Formulario de un lado de la comparación. El esquema puede quedar vacío en MySQL/MariaDB.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TargetForm {
    connection: String,
    database: String,
    schema: String,
}

impl TargetForm {
    fn dto(&self) -> SchemaTargetDto {
        SchemaTargetDto {
            connection: self.connection.clone(),
            database: self.database.trim().to_owned(),
            schema: self.schema.trim().to_owned(),
        }
    }
}

fn connection_options(workspace: Workspace) -> Vec<(String, String)> {
    let mut options: BTreeMap<String, String> = BTreeMap::new();
    workspace.targets.with(|targets| {
        for target in targets.values() {
            options.insert(target.id.clone(), target.name.clone());
        }
    });
    workspace.map.with(|map| {
        if let Some(map) = map {
            for server in &map.servers {
                options
                    .entry(server.id.clone())
                    .or_insert_with(|| server.name.clone());
            }
        }
    });
    let mut options: Vec<(String, String)> = options.into_iter().collect();
    options.sort_by(|(left_id, left), (right_id, right)| {
        left.to_lowercase()
            .cmp(&right.to_lowercase())
            .then_with(|| left_id.cmp(right_id))
    });
    options
}

fn databases_of(workspace: Workspace, connection: &str) -> Vec<String> {
    workspace.catalogs.with(|catalogs| {
        catalogs
            .get(connection)
            .map(|snapshot| {
                snapshot
                    .databases
                    .iter()
                    .map(|database| database.name.clone())
                    .collect()
            })
            .unwrap_or_default()
    })
}

fn schemas_of(workspace: Workspace, connection: &str, database: &str) -> Vec<String> {
    workspace.catalogs.with(|catalogs| {
        catalogs
            .get(connection)
            .and_then(|snapshot| {
                snapshot
                    .databases
                    .iter()
                    .find(|candidate| candidate.name == database)
            })
            .map(|database| {
                database
                    .schemas
                    .iter()
                    .map(|schema| schema.name.clone())
                    .collect()
            })
            .unwrap_or_default()
    })
}

fn switched_form(workspace: Workspace, connection: String) -> TargetForm {
    let database = databases_of(workspace, &connection)
        .into_iter()
        .next()
        .unwrap_or_default();
    let schema = schemas_of(workspace, &connection, &database)
        .into_iter()
        .next()
        .unwrap_or_default();
    TargetForm {
        connection,
        database,
        schema,
    }
}

fn target_defaults(workspace: Workspace) -> TargetForm {
    let options = connection_options(workspace);
    let open = workspace.open.get_untracked();
    let connection = open
        .as_ref()
        .map(|db| db.connection.clone())
        .filter(|connection| options.iter().any(|(id, _)| id == connection))
        .or_else(|| options.first().map(|(id, _)| id.clone()))
        .unwrap_or_default();

    let database = open
        .as_ref()
        .filter(|db| db.connection == connection)
        .map(|db| db.database.clone())
        .filter(|database| !database.trim().is_empty())
        .or_else(|| databases_of(workspace, &connection).into_iter().next())
        .unwrap_or_default();

    let selected = workspace.selected.with_untracked(|selected| {
        selected
            .as_ref()
            .filter(|table| table.db.connection == connection && table.db.database == database)
            .map(|table| table.schema.clone())
    });
    let schema = selected
        .filter(|schema| !schema.trim().is_empty())
        .or_else(|| {
            schemas_of(workspace, &connection, &database)
                .into_iter()
                .next()
        })
        .unwrap_or_default();

    TargetForm {
        connection,
        database,
        schema,
    }
}

fn connection_name(workspace: Workspace, connection: &str) -> String {
    connection_options(workspace)
        .into_iter()
        .find(|(id, _)| id == connection)
        .map(|(_, name)| name)
        .unwrap_or_else(|| connection.to_owned())
}

fn connection_is_production(workspace: Workspace, connection: &str) -> bool {
    workspace
        .targets
        .with(|targets| {
            targets
                .get(connection)
                .map(|target| confirmation_required(target.environment))
        })
        .or_else(|| {
            workspace.map.with(|map| {
                map.as_ref()?
                    .servers
                    .iter()
                    .find(|server| server.id == connection)
                    .map(|server| confirmation_required(server.environment))
            })
        })
        .unwrap_or(false)
}

fn risk_badge(risk: RiskDto) -> impl IntoView {
    view! {
        <span class=format!("schema-risk schema-risk--{}", risk_class(risk))>
            <span class="schema-risk__symbol" aria-hidden="true">{glyphs::symbol(risk_symbol(risk), 12)}</span>
            <span>{risk_label(risk)}</span>
        </span>
    }
}

fn kind_badge(kind: ChangeKindDto) -> impl IntoView {
    view! {
        <span class=format!("schema-kind schema-kind--{}", kind_class(kind))>
            <span class="schema-kind__symbol" aria-hidden="true">{glyphs::symbol(kind_symbol(kind), 12)}</span>
            <span>{kind_label(kind)}</span>
        </span>
    }
}

fn format_duration(ms: u64) -> String {
    if ms >= 60_000 {
        format!("{} min", ms / 60_000)
    } else if ms >= 1_000 {
        format!("{} s", ms / 1_000)
    } else {
        format!("{ms} ms")
    }
}

/// Campos de un destino: conexión, base y esquema, con sugerencias del catálogo.
#[component]
fn TargetFields(
    form: RwSignal<TargetForm>,
    prefix: &'static str,
    /// Clave i18n del título del grupo.
    legend: &'static str,
) -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let connections = Memo::new(move |_| connection_options(workspace));
    let database_list = format!("{prefix}-databases");
    let schema_list = format!("{prefix}-schemas");

    let connection_change = move |event| {
        let connection = event_target_value(&event);
        workspace.load_catalog(connection.clone());
        form.set(switched_form(workspace, connection));
    };

    view! {
        <fieldset class="schema-target">
            <legend>{move || t(legend)}</legend>
            <label class="schema-field">
                <span>{move || t("topbar.hit.connection")}</span>
                <select
                    class="field"
                    prop:value=move || form.get().connection
                    on:change=connection_change
                >
                    {move || connections.get().into_iter().map(|(id, name)| {
                        view! { <option value=id>{name}</option> }
                    }).collect_view()}
                </select>
            </label>
            <label class="schema-field">
                <span>{move || t("migration.field.database")}</span>
                <input
                    class="field"
                    type="text"
                    list=database_list.clone()
                    autocomplete="off"
                    prop:value=move || form.get().database
                    on:input=move |event| form.update(|form| form.database = event_target_value(&event))
                />
                <datalist id=database_list>
                    {move || databases_of(workspace, &form.get().connection).into_iter().map(|name| {
                        view! { <option value=name></option> }
                    }).collect_view()}
                </datalist>
            </label>
            <label class="schema-field">
                <span>{move || t("schema.tab.schema")}</span>
                <input
                    class="field"
                    type="text"
                    list=schema_list.clone()
                    autocomplete="off"
                    placeholder=move || t("migration.field.schema_hint")
                    prop:value=move || form.get().schema
                    on:input=move |event| form.update(|form| form.schema = event_target_value(&event))
                />
                <datalist id=schema_list>
                    {move || schemas_of(workspace, &form.get().connection, &form.get().database)
                        .into_iter()
                        .map(|name| view! { <option value=name></option> })
                        .collect_view()}
                </datalist>
            </label>
        </fieldset>
    }
}

/// Diálogo de comparación de dos esquemas.
#[component]
pub fn DiffDialog(on_close: Callback<()>, on_plan: Callback<MigrationPlanDto>) -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let dialog_ref = NodeRef::<Div>::new();
    let left = RwSignal::new(target_defaults(workspace));
    let right = RwSignal::new(target_defaults(workspace));
    let diff = RwSignal::new(None::<SchemaDiffDto>);
    let loading = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let plan_busy = RwSignal::new(false);
    let plan_error = RwSignal::new(None::<String>);
    let kind_filter = RwSignal::new(KindFilter::All);
    let risk_filter = RwSignal::new(RiskFilter::All);

    Effect::new(move |_| {
        request_animation_frame(move || {
            if let Some(dialog) = dialog_ref.try_get_untracked().flatten() {
                let _ = dialog.focus();
            }
        });
    });

    let close = move || on_close.run(());

    let compare = move || {
        let left = left.get_untracked().dto();
        let right = right.get_untracked().dto();
        if let Err(reason) = validate_targets(&left, &right) {
            error.set(Some(reason.to_owned()));
            return;
        }
        error.set(None);
        plan_error.set(None);
        diff.set(None);
        loading.set(true);
        spawn_local(async move {
            match ipc::compare_schemas(left, right).await {
                Ok(result) => diff.set(Some(result)),
                Err(failure) => error.set(Some(failure.message().to_owned())),
            }
            loading.set(false);
        });
    };

    let generate_plan = {
        move |_| {
            let Some(result) = diff.get_untracked() else {
                return;
            };
            if result.changes.is_empty() {
                return;
            }
            plan_busy.set(true);
            plan_error.set(None);
            spawn_local(async move {
                let planned = ipc::plan_migration(result).await;
                // Con el diálogo ya cerrado, el plan no debe aparecer solo.
                if plan_busy.try_get_untracked().is_none() {
                    return;
                }
                match planned {
                    Ok(plan) => on_plan.run(plan),
                    Err(failure) => plan_error.set(Some(failure.message().to_owned())),
                }
                plan_busy.set(false);
            });
        }
    };

    let results = move || -> AnyView {
        let Some(result) = diff.get() else {
            return ().into_any();
        };
        let counts = diff_counts(&result);
        if result.changes.is_empty() {
            return view! {
                <div class="schema-empty" role="status">
                    <strong>{move || t("migration.no_changes")}</strong>
                    <p>{move || t("migration.identical")}</p>
                </div>
            }
            .into_any();
        }

        let objects = diff_objects(&result, kind_filter.get(), risk_filter.get());
        let summary = tf(
            "migration.diff.summary",
            &[
                ("objects", &counts.objects.to_string()),
                ("added", &counts.added.to_string()),
                ("removed", &counts.removed.to_string()),
                ("modified", &counts.modified.to_string()),
                ("safe", &counts.safe.to_string()),
                ("warning", &counts.warning.to_string()),
                ("breaking", &counts.breaking.to_string()),
            ],
        );
        let kind_options = KindFilter::ALL
            .into_iter()
            .map(|filter| {
                view! {
                    <option value=filter.key()>{move || filter.label()}</option>
                }
            })
            .collect_view();
        let risk_options = RiskFilter::ALL
            .into_iter()
            .map(|filter| {
                view! {
                    <option value=filter.key()>{move || filter.label()}</option>
                }
            })
            .collect_view();
        let list = if objects.is_empty() {
            view! {
                <p class="schema-empty" role="status">
                    {move || t("migration.no_match")}
                </p>
            }
            .into_any()
        } else {
            objects
                .into_iter()
                .map(|object| {
                    let details = object
                        .details
                        .into_iter()
                        .map(|detail| {
                            let up = display_sql(&detail.up_sql).to_owned();
                            let impact = detail.impact.clone();
                            view! {
                                <li class="schema-change__detail">
                                    <div class="schema-change__line">
                                        {risk_badge(detail.risk)}
                                        <p class="schema-change__description">{detail.description}</p>
                                        {detail.manual.then(|| view! {
                                            <span class="schema-chip schema-chip--manual">{move || t("migration.manual")}</span>
                                        })}
                                    </div>
                                    {(!impact.is_empty()).then(|| view! {
                                        <ul class="schema-impact" aria-label=move || t("migration.impact")>
                                            {impact.into_iter().map(|item| view! {
                                                <li class="schema-impact__item">{item}</li>
                                            }).collect_view()}
                                        </ul>
                                    })}
                                    {(!up.is_empty()).then(|| view! {
                                        <pre class="schema-sql schema-sql--compact">{up}</pre>
                                    })}
                                </li>
                            }
                        })
                        .collect_view();
                    view! {
                        <li class="schema-change">
                            <header class="schema-change__head">
                                {kind_badge(object.kind)}
                                <strong class="schema-change__object">{object.object}</strong>
                                {risk_badge(object.risk)}
                            </header>
                            <ul class="schema-change__details">{details}</ul>
                        </li>
                    }
                })
                .collect_view()
                .into_any()
        };

        view! {
            <section class="schema-diff" aria-label=move || t("migration.diff.aria")>
                <p class="schema-diff__summary" role="status">{summary}</p>
                <div class="schema-filters">
                    <label class="schema-field schema-field--inline">
                        <span>{move || t("migration.filter.kind")}</span>
                        <select
                            class="field"
                            prop:value=move || kind_filter.get().key()
                            on:change=move |event| {
                                kind_filter.set(KindFilter::from_key(&event_target_value(&event)));
                            }
                        >
                            {kind_options}
                        </select>
                    </label>
                    <label class="schema-field schema-field--inline">
                        <span>{move || t("migration.filter.risk")}</span>
                        <select
                            class="field"
                            prop:value=move || risk_filter.get().key()
                            on:change=move |event| {
                                risk_filter.set(RiskFilter::from_key(&event_target_value(&event)));
                            }
                        >
                            {risk_options}
                        </select>
                    </label>
                </div>
                <ul class="schema-changes" aria-label=move || t("migration.diff.objects")>{list}</ul>
            </section>
        }
        .into_any()
    };

    let can_plan =
        move || diff.with(|diff| diff.as_ref().is_some_and(|diff| !diff.changes.is_empty()));

    view! {
        <div class="wz-backdrop schema-backdrop" on:click=move |_| close()>
            <div
                class="schema-dialog schema-dialog--wide"
                role="dialog"
                aria-modal="true"
                aria-labelledby="schema-diff-title"
                tabindex="-1"
                node_ref=dialog_ref
                on:keydown=crate::features::wizard::dialog::tab_trap(dialog_ref)
                on:click=move |event| event.stop_propagation()
            >
                <header class="schema-dialog__header">
                    <div>
                        <h2 id="schema-diff-title">{move || t("migration.diff.title")}</h2>
                        <p class="schema-dialog__subtitle">
                            {move || t("migration.diff.subtitle")}
                        </p>
                    </div>
                    <button
                        type="button"
                        class="icon-button"
                        aria-label=move || t("migration.diff.close")
                        on:click=move |_| close()
                    >
                        {crate::features::wizard::dialog::close_icon()}
                    </button>
                </header>

                <div class="schema-dialog__body">
                    <form
                        class="schema-diff-form"
                        on:submit=move |event| {
                            event.prevent_default();
                            compare();
                        }
                    >
                        <div class="schema-targets">
                            <TargetFields form=left prefix="diff-left" legend="migration.diff.left" />
                            <span class="schema-targets__arrow" aria-hidden="true">"→"</span>
                            <TargetFields form=right prefix="diff-right" legend="migration.diff.right" />
                        </div>
                        <div class="schema-actions">
                            <button
                                type="submit"
                                class="button button--primary"
                                disabled=move || loading.get()
                            >
                                {move || if loading.get() { t("migration.diff.comparing") } else { t("schema.compare") }}
                            </button>
                        </div>
                    </form>

                    {move || error.get().map(|message| view! {
                        <div class="schema-problem" role="alert">
                            <strong>{move || t("migration.diff.failed")}</strong>
                            <p>{message}</p>
                        </div>
                    })}
                    {move || loading.get().then(|| view! {
                        <p class="schema-state" role="status">{move || t("migration.diff.loading")}</p>
                    })}
                    {results}
                </div>

                <footer class="schema-dialog__footer">
                    <span class="schema-hint">
                        {move || t("migration.diff.plan_hint")}
                    </span>
                    <button
                        type="button"
                        class="button button--ghost"
                        disabled=move || plan_busy.get() || !can_plan()
                        on:click=generate_plan
                    >
                        {move || if plan_busy.get() { t("migration.plan.generating") } else { t("migration.plan.title") }}
                    </button>
                    <button type="button" class="button" on:click=move |_| close()>
                        {move || t("common.close")}
                    </button>
                </footer>
                {move || plan_error.get().map(|message| view! {
                    <p class="schema-problem schema-problem--footer" role="alert">{message}</p>
                })}
            </div>
        </div>
    }
}

#[derive(Debug, Clone, PartialEq)]
enum ApplyStage {
    Idle,
    Previewing,
    Confirm,
    Applying,
    Done(MigrationOutcomeDto),
}

fn step_risk(step: &MigrationStepDto) -> impl IntoView {
    view! {
        <div class="schema-step__badges">
            {risk_badge(step.risk)}
            {step.manual.then(|| view! {
                <span class="schema-chip schema-chip--manual">{move || t("migration.manual")}</span>
            })}
        </div>
    }
}

/// Diálogo del plan de migración y su wizard de aplicación.
#[component]
pub fn PlanDialog(plan: MigrationPlanDto, on_close: Callback<()>) -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let dialog_ref = NodeRef::<Div>::new();
    let stage = RwSignal::new(ApplyStage::Idle);
    let preview = RwSignal::new(None::<QueryPreviewDto>);
    let typed = RwSignal::new(String::new());
    let apply_error = RwSignal::new(None::<String>);

    let production = connection_is_production(workspace, &plan.target.connection);
    let target_connection = connection_name(workspace, &plan.target.connection);
    let destructive = plan_is_destructive(&plan);
    let expected_name = expected_confirmation_name(&plan.target).to_owned();
    let blocker_plan = plan.clone();
    let blocker = Memo::new(move |_| apply_blocker(&blocker_plan));
    let summary = Memo::new({
        let plan = plan.clone();
        move |_| plan_summary(&plan)
    });
    let manual_orders = manual_step_orders(&plan);
    let typed_plan = plan.clone();
    let typed_required = Memo::new(move |_| {
        preview.with(|preview| {
            preview.as_ref().is_some_and(|preview| {
                typed_confirmation_required(preview, &typed_plan, production)
            })
        })
    });
    let expected_for_check = expected_name.clone();
    let typed_ok = Memo::new(move |_| {
        !typed_required.get() || typed_confirmation_matches(&expected_for_check, &typed.get())
    });

    Effect::new(move |_| {
        request_animation_frame(move || {
            if let Some(dialog) = dialog_ref.try_get_untracked().flatten() {
                let _ = dialog.focus();
            }
        });
    });

    // Mientras se aplica no se cierra: el resultado de la migración se perdería.
    let applying = move || stage.with_untracked(|stage| *stage == ApplyStage::Applying);
    let close = move || {
        if !applying() {
            on_close.run(());
        }
    };
    on_document_keydown(move |event| {
        if event.key() == "Escape" && !event.default_prevented() {
            event.prevent_default();
            close();
        }
    });

    let review_plan = plan.clone();
    let start_review = move |_| {
        if apply_blocker(&review_plan).is_some() {
            return;
        }
        apply_error.set(None);
        preview.set(None);
        typed.set(String::new());
        stage.set(ApplyStage::Previewing);
        let plan = review_plan.clone();
        spawn_local(async move {
            match ipc::preview_query(
                plan.target.connection.clone(),
                Some(plan.target.database.clone()),
                plan.script.clone(),
            )
            .await
            {
                Ok(result) => {
                    preview.set(Some(result));
                    stage.set(ApplyStage::Confirm);
                }
                Err(error) => {
                    apply_error.set(Some(error.message().to_owned()));
                    stage.set(ApplyStage::Idle);
                }
            }
        });
    };

    let apply_plan = plan.clone();
    let confirm_apply = move |_| {
        let Some(preview_value) = preview.get_untracked() else {
            return;
        };
        let plan = apply_plan.clone();
        match prepare_apply(&preview_value, &plan, production, &typed.get_untracked()) {
            Ok(packet) => {
                apply_error.set(None);
                stage.set(ApplyStage::Applying);
                spawn_local(async move {
                    match ipc::apply_migration(
                        plan.clone(),
                        packet.confirmation,
                        packet.confirm_typed,
                    )
                    .await
                    {
                        Ok(outcome) => {
                            // Catálogo y grafos: también a medias (MySQL confirma cada DDL)
                            // la base ya no es la que se había leído.
                            workspace.refresh_catalog(plan.target.connection.clone());
                            stage.set(ApplyStage::Done(outcome));
                        }
                        Err(error) => {
                            apply_error.set(Some(error.message().to_owned()));
                            stage.set(ApplyStage::Idle);
                        }
                    }
                });
            }
            Err(reason) => apply_error.set(Some(reason.to_owned())),
        }
    };

    let reset_apply = move |_| {
        stage.set(ApplyStage::Idle);
        preview.set(None);
        typed.set(String::new());
        apply_error.set(None);
    };

    let copy_script = {
        let plan = plan.clone();
        move |_| {
            if let Some(window) = web_sys::window() {
                let _ = window.navigator().clipboard().write_text(&plan.script);
            }
        }
    };
    let save_script = {
        let plan = plan.clone();
        move |_| {
            let filename = build_filename(
                &[&plan.target.connection, &plan.target.database, "migracion"],
                "sql",
            );
            download(&filename, &plan.script, "text/plain;charset=utf-8");
        }
    };

    let steps_view = {
        let ordered = ordered_steps(&plan);
        if ordered.is_empty() {
            view! { <p class="schema-empty">{move || t("migration.plan.no_steps")}</p> }.into_any()
        } else {
            view! {
                <ol class="schema-steps" aria-label=move || t("migration.plan.steps")>
                    {ordered.into_iter().map(|step| {
                        let up = display_sql(&step.up_sql).to_owned();
                        let down = step.down_sql.as_ref().map(|sql| display_sql(sql).to_owned());
                        let has_down = down.is_some();
                        let impact = step.impact.clone();
                        view! {
                            <li class=format!("schema-step schema-step--{}", risk_class(step.risk))>
                                <header class="schema-step__head">
                                    <span class="schema-step__order">{tf("migration.step.title", &[("order", &step.order.to_string())])}</span>
                                    {step_risk(step)}
                                </header>
                                {(!impact.is_empty()).then(|| view! {
                                    <p class="schema-step__impact">
                                        <span>{move || t("migration.step.impact")}</span>
                                        {impact.join(", ")}
                                    </p>
                                })}
                                {step.manual.then(|| view! {
                                    <p class="schema-step__manual" role="note">
                                        {move || t("migration.step.manual")}
                                    </p>
                                })}
                                {(!up.is_empty()).then(|| view! {
                                    <pre class="schema-sql schema-sql--compact">{up}</pre>
                                })}
                                {down.map(|sql| view! {
                                    <details class="schema-step__down">
                                        <summary>{move || t("migration.step.down")}</summary>
                                        <pre class="schema-sql schema-sql--compact">{sql}</pre>
                                    </details>
                                })}
                                {(!has_down).then(|| view! {
                                    <p class="schema-hint">{move || t("migration.step.no_down")}</p>
                                })}
                            </li>
                        }
                    }).collect_view()}
                </ol>
            }
            .into_any()
        }
    };

    let outcome_view = {
        let plan = plan.clone();
        move || match stage.get() {
            ApplyStage::Done(outcome) => outcome_view(&plan, &outcome).into_any(),
            _ => ().into_any(),
        }
    };

    view! {
        <div class="wz-backdrop schema-backdrop" on:click=move |_| close()>
            <div
                class="schema-dialog plan-dialog"
                role="dialog"
                aria-modal="true"
                aria-labelledby="schema-plan-title"
                tabindex="-1"
                node_ref=dialog_ref
                on:keydown=crate::features::wizard::dialog::tab_trap(dialog_ref)
                on:click=move |event| event.stop_propagation()
            >
                <header class="schema-dialog__header">
                    <div>
                        <h2 id="schema-plan-title">{move || t("migration.plan.title")}</h2>
                        <p class="schema-dialog__subtitle">
                            {format!(
                                "{} · {} · {}",
                                target_connection,
                                plan.target.database,
                                if plan.target.schema.trim().is_empty() {
                                    t("migration.plan.base")
                                } else {
                                    plan.target.schema.as_str()
                                }
                            )}
                        </p>
                    </div>
                    <button
                        type="button"
                        class="icon-button"
                        aria-label=move || t("migration.plan.close")
                        on:click=move |_| close()
                    >
                        {crate::features::wizard::dialog::close_icon()}
                    </button>
                </header>

                <div class="schema-dialog__body">
                    <div class="schema-plan-summary">
                        {risk_badge(plan.risk)}
                        {destructive.then(|| view! {
                            <span class="schema-chip schema-chip--danger">{move || t("migration.risk.breaking")}</span>
                        })}
                        <span class="schema-hint" role="status">{move || summary.get()}</span>
                    </div>

                    {destructive.then(|| view! {
                        <div class="schema-warning" role="alert">
                            <strong>{move || t("migration.plan.data_loss")}</strong>
                            <p>
                                {move || t("migration.plan.data_loss_hint")}
                            </p>
                        </div>
                    })}

                    {move || blocker.get().map(|reason| view! {
                        <div class="schema-warning" role="alert">
                            <strong>{move || t("migration.plan.cannot_apply")}</strong>
                            <p>{reason}</p>
                            {(!manual_orders.is_empty()).then(|| view! {
                                <p class="schema-hint">
                                    {tf(
                                        "migration.plan.manual_steps",
                                        &[("steps", &manual_orders
                                            .iter()
                                            .map(|order| order.to_string())
                                            .collect::<Vec<_>>()
                                            .join(", "))]
                                    )}
                                </p>
                            })}
                        </div>
                    })}

                    {steps_view}

                    <section class="schema-script" aria-label=move || t("migration.plan.script")>
                        <div class="schema-script__head">
                            <strong>{move || t("migration.plan.script")}</strong>
                            <span class="schema-hint">
                                {move || t("migration.plan.script_hint")}
                            </span>
                        </div>
                        <pre class="schema-sql">{script_for_display(&plan).to_owned()}</pre>
                    </section>

                    <section class="schema-apply" aria-label=move || t("migration.apply")>
                        {move || match stage.get() {
                            ApplyStage::Idle => view! {
                                <div class="schema-apply__idle">
                                    <button
                                        type="button"
                                        class="button button--primary"
                                        disabled=move || blocker.get().is_some()
                                        on:click=start_review.clone()
                                    >
                                        {move || t("migration.apply_ellipsis")}
                                    </button>
                                    <span class="schema-hint">
                                        {move || t("migration.apply_hint")}
                                    </span>
                                </div>
                            }.into_any(),
                            ApplyStage::Previewing => view! {
                                <p class="schema-state" role="status">{move || t("migration.preparing")}</p>
                            }.into_any(),
                            ApplyStage::Confirm => {
                                let preview_value = preview.get();
                                let confirmed = typed_ok.get();
                                view! {
                                    <div class="schema-apply__confirm">
                                        <h3>{move || t("migration.confirm")}</h3>
                                        <p class="schema-hint">
                                            {preview_value.as_ref().map(|preview| tf(
                                                "migration.preview",
                                                &[
                                                    ("statements", &preview.statements.len().to_string()),
                                                    ("expires", &format_duration(preview.expires_in_ms)),
                                                ],
                                            )).unwrap_or_default()}
                                        </p>
                                        {typed_required.get().then(|| view! {
                                            <label class="schema-field schema-field--typed">
                                                <span>
                                                    {tf(
                                                        "migration.typed_prompt",
                                                        &[("name", &expected_name)],
                                                    )}
                                                </span>
                                                <input
                                                    class="field"
                                                    type="text"
                                                    autocomplete="off"
                                                    prop:value=move || typed.get()
                                                    on:input=move |event| typed.set(event_target_value(&event))
                                                />
                                                <span class=if confirmed {
                                                    "schema-typed schema-typed--ok"
                                                } else {
                                                    "schema-typed schema-typed--pending"
                                                }>
                                                    {if confirmed {
                                                        t("migration.confirm_valid")
                                                    } else {
                                                        t("migration.confirm_missing")
                                                    }}
                                                </span>
                                            </label>
                                        })}
                                        <div class="schema-actions">
                                            <button
                                                type="button"
                                                class="button button--ghost"
                                                on:click=reset_apply
                                            >
                                                {move || t("common.cancel")}
                                            </button>
                                            <button
                                                type="button"
                                                class=if destructive || typed_required.get_untracked() {
                                                    "button button--danger"
                                                } else {
                                                    "button button--primary"
                                                }
                                                disabled=move || !typed_ok.get()
                                                on:click=confirm_apply.clone()
                                            >
                                                {move || t("migration.apply")}
                                            </button>
                                        </div>
                                    </div>
                                }.into_any()
                            }
                            ApplyStage::Applying => view! {
                                <p class="schema-state" role="status">{move || t("migration.applying")}</p>
                            }.into_any(),
                            ApplyStage::Done(outcome) if outcome.applied => view! {
                                <div class="schema-actions">
                                    <button type="button" class="button" on:click=move |_| close()>
                                        {move || t("common.close")}
                                    </button>
                                </div>
                            }.into_any(),
                            ApplyStage::Done(_) => view! {
                                <div class="schema-actions">
                                    <button
                                        type="button"
                                        class="button button--ghost"
                                        on:click=reset_apply
                                    >
                                        {move || t("migration.review_again")}
                                    </button>
                                    <button type="button" class="button" on:click=move |_| close()>
                                        {move || t("common.close")}
                                    </button>
                                </div>
                            }.into_any(),
                        }}
                        {move || apply_error.get().map(|message| view! {
                            <div class="schema-problem" role="alert">
                                <strong>{move || t("migration.apply_failed")}</strong>
                                <p>{message}</p>
                            </div>
                        })}
                        {outcome_view}
                    </section>
                </div>

                <footer class="schema-dialog__footer">
                    <span class="schema-hint">
                        {move || t("migration.plan.core_note")}
                    </span>
                    <button type="button" class="button button--ghost" on:click=save_script>
                        {move || t("ddl.save")}
                    </button>
                    <button type="button" class="button button--ghost" on:click=copy_script>
                        {move || t("migration.copy_script")}
                    </button>
                    <button type="button" class="button" on:click=move |_| close()>
                        {move || t("common.close")}
                    </button>
                </footer>
            </div>
        </div>
    }
}

fn outcome_view(plan: &MigrationPlanDto, outcome: &MigrationOutcomeDto) -> AnyView {
    if outcome.applied {
        return view! {
            <div class="schema-outcome schema-outcome--applied" role="status">
                <span class="schema-outcome__symbol" aria-hidden="true">"✓"</span>
                <div>
                    <strong>{move || t("migration.applied")}</strong>
                    <p>{move || t("migration.applied_hint")}</p>
                </div>
            </div>
        }
        .into_any();
    }

    let failed = outcome
        .failed_step
        .and_then(|order| failed_step(plan, order));
    let error = outcome.error.as_ref().map_or_else(
        || {
            view! {
                <p class="schema-outcome__error">
                    {move || t("migration.no_message")}
                </p>
            }
            .into_any()
        },
        |error| {
            view! {
                <p class="schema-outcome__error">
                    <strong>{format!("{}: ", error.code)}</strong>
                    <span>{error.message.clone()}</span>
                </p>
            }
            .into_any()
        },
    );
    let step = failed.map(|step| {
        let up = display_sql(&step.up_sql).to_owned();
        let down = step.down_sql.as_ref().map(|sql| display_sql(sql).to_owned());
        view! {
            <div class="schema-outcome__step">
                <p>
                    <strong>{tf("migration.step.failed", &[("order", &step.order.to_string())])}</strong>
                    {" "}
                    {risk_badge(step.risk)}
                </p>
                {(!up.is_empty()).then(|| view! {
                    <pre class="schema-sql schema-sql--compact">{up}</pre>
                })}
                {match down {
                    Some(sql) => view! {
                        <details class="schema-step__down">
                            <summary>{move || t("migration.down_available")}</summary>
                            <pre class="schema-sql schema-sql--compact">{sql}</pre>
                        </details>
                    }.into_any(),
                    None => view! {
                        <p class="schema-hint">
                            {move || t("migration.no_down_retry")}
                        </p>
                    }.into_any(),
                }}
            </div>
        }
    });

    view! {
        <div class="schema-outcome schema-outcome--failed" role="alert">
            <span class="schema-outcome__symbol" aria-hidden="true">"✕"</span>
            <div>
                <strong>{move || t("migration.partial")}</strong>
                {error}
                {step}
                <p class="schema-hint">
                    {move || t("migration.partial_hint")}
                </p>
            </div>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::TargetForm;

    #[test]
    fn f_09_2_target_form_trims_the_values_it_sends() {
        let form = TargetForm {
            connection: "shop".to_owned(),
            database: "  tienda ".to_owned(),
            schema: " public ".to_owned(),
        };
        let target = form.dto();
        assert_eq!(target.connection, "shop");
        assert_eq!(target.database, "tienda");
        assert_eq!(target.schema, "public");
    }
}
