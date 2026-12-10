// SPDX-License-Identifier: GPL-3.0-or-later

//! DDL de una tabla (F-09.1): diálogo con SQL resaltado, copia, descarga y «Abrir en el editor».
//!
//! El SQL lo genera el núcleo con el dialecto del motor y nombres citados; la UI nunca lo
//! compone. Si el objeto no tiene DDL (una vista) o el motor no tiene generador, se explica el
//! código estable del error.

use arka_db_contract::schema::{DdlDto, DialectDto};
use leptos::html::Div;
use leptos::prelude::*;
use wasm_bindgen_futures::spawn_local;

use crate::features::download::{build_filename, download};
use crate::features::map::Workspace;
use crate::features::query::editor::highlight::highlight;
use crate::features::query::editor::SqlDialect;
use crate::features::tree::model::TableRef;
use crate::ipc;

/// Explicación de un error de DDL conocido. `None` si el código no es de esta pantalla.
pub fn ddl_issue(code: &str) -> Option<&'static str> {
    match code {
        "schema.ddl-unsupported" => Some(
            "El catálogo no guarda la definición de la vista, así que no hay DDL que mostrar. \
             Abre su definición en el editor o consulta la vista en la base de datos.",
        ),
        "schema.dialect-unsupported" => Some(
            "Este motor todavía no tiene generador de DDL. Puedes consultar su esquema, pero no \
             pedirle el CREATE TABLE a Arka DB.",
        ),
        "schema.object-not-found" => {
            Some("La tabla o vista ya no existe en el catálogo. Actualiza el esquema y reintenta.")
        }
        _ => None,
    }
}

/// Dialecto visible del DDL devuelto por el núcleo.
pub fn ddl_dialect_label(dialect: DialectDto) -> &'static str {
    match dialect {
        DialectDto::Postgres => "PostgreSQL",
        DialectDto::Mysql => "MySQL",
        DialectDto::Mariadb => "MariaDB",
        DialectDto::Sqlite => "SQLite",
    }
}

fn dialect_of(dialect: DialectDto) -> SqlDialect {
    match dialect {
        DialectDto::Postgres => SqlDialect::Postgres,
        DialectDto::Mysql => SqlDialect::MySql,
        DialectDto::Mariadb => SqlDialect::MariaDb,
        DialectDto::Sqlite => SqlDialect::Sqlite,
    }
}

/// Nombre del archivo DDL: `conexión-base-tabla-ddl-YYYYMMDD-HHMM.sql`.
fn ddl_filename(connection: &str, database: &str, table: &str) -> String {
    build_filename(&[connection, database, table, "ddl"], "sql")
}

fn copy_text(sql: &str) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let _ = window.navigator().clipboard().write_text(sql);
}

/// Diálogo de DDL de la tabla seleccionada en el ERD.
#[component]
pub fn DdlDialog(table: TableRef, on_close: Callback<()>) -> impl IntoView {
    let workspace = expect_context::<Workspace>();
    let dialog_ref = NodeRef::<Div>::new();
    let ddl = RwSignal::new(None::<DdlDto>);
    let loading = RwSignal::new(true);
    let issue = RwSignal::new(None::<(String, String)>);
    let copied = RwSignal::new(false);

    let request = table.clone();
    Effect::new(move |_| {
        let table = request.clone();
        spawn_local(async move {
            match ipc::read_ddl(
                table.db.connection.clone(),
                table.db.database.clone(),
                table.schema.clone(),
                table.table.clone(),
            )
            .await
            {
                Ok(result) => {
                    ddl.set(Some(result));
                    issue.set(None);
                }
                Err(error) => {
                    issue.set(Some((error.code().to_owned(), error.message().to_owned())));
                }
            }
            loading.set(false);
        });
    });

    Effect::new(move |_| {
        request_animation_frame(move || {
            if let Some(dialog) = dialog_ref.get_untracked() {
                let _ = dialog.focus();
            }
        });
    });

    let close = move || on_close.run(());

    let save = {
        let table = table.clone();
        move |_| {
            let Some(sql) = ddl.with_untracked(|ddl| ddl.as_ref().map(|ddl| ddl.sql.clone()))
            else {
                return;
            };
            let filename = ddl_filename(&table.db.connection, &table.db.database, &table.table);
            download(&filename, &sql, "text/plain;charset=utf-8");
        }
    };

    let open_editor = move |_| {
        let Some(sql) = ddl.with_untracked(|ddl| ddl.as_ref().map(|ddl| ddl.sql.clone())) else {
            return;
        };
        workspace.editor_sql.set(Some(sql));
        on_close.run(());
    };

    let highlighted = move || {
        ddl.get().map(|result| {
            let segments = highlight(&result.sql, dialect_of(result.dialect));
            let dialect = ddl_dialect_label(result.dialect);
            view! {
                <div class="schema-sql-view">
                    <div class="schema-sql-view__meta">
                        <span class="schema-chip">{format!("DDL · {dialect}")}</span>
                        <span class="schema-hint">"SQL generado por el dialecto del motor."</span>
                    </div>
                    <pre class="schema-sql" aria-label="DDL de la tabla" tabindex="0">
                        {segments
                            .into_iter()
                            .map(|segment| {
                                let class = segment.css_class();
                                view! { <span class=class>{segment.text}</span> }
                            })
                            .collect_view()}
                    </pre>
                </div>
            }
            .into_any()
        })
    };

    let failure = move || {
        issue.get().map(|(code, message)| {
            let explanation = ddl_issue(&code);
            view! {
                <div class="schema-problem" role="alert">
                    <strong>{message}</strong>
                    <span class="schema-problem__code">{format!("Código: {code}")}</span>
                    {explanation.map(|text| view! { <p>{text}</p> })}
                </div>
            }
            .into_any()
        })
    };

    view! {
        <div class="wz-backdrop schema-backdrop" on:click=move |_| close()>
            <div
                class="schema-dialog ddl-dialog"
                role="dialog"
                aria-modal="true"
                aria-labelledby="ddl-title"
                tabindex="-1"
                node_ref=dialog_ref
                on:keydown=crate::features::wizard::dialog::tab_trap(dialog_ref)
                on:click=move |event| event.stop_propagation()
            >
                <header class="schema-dialog__header">
                    <div>
                        <h2 id="ddl-title">"DDL de la tabla"</h2>
                        <p class="schema-dialog__subtitle">
                            {format!(
                                "{} · {} · {}",
                                table.db.database, table.schema, table.table
                            )}
                        </p>
                    </div>
                    <button
                        type="button"
                        class="icon-button"
                        aria-label="Cerrar DDL"
                        on:click=move |_| close()
                    >
                        {crate::features::wizard::dialog::close_icon()}
                    </button>
                </header>

                <div class="schema-dialog__body">
                    {move || loading.get().then(|| view! {
                        <p class="schema-state" role="status">"Leyendo el DDL…"</p>
                    })}
                    {failure}
                    {highlighted}
                </div>

                <footer class="schema-dialog__footer">
                    <span class="schema-hint" role="status">
                        {move || copied.get().then_some("DDL copiado al portapapeles.")}
                    </span>
                    <button
                        type="button"
                        class="button button--ghost"
                        disabled=move || ddl.get().is_none()
                        on:click=save
                    >
                        "Guardar .sql"
                    </button>
                    <button
                        type="button"
                        class="button button--ghost"
                        disabled=move || ddl.get().is_none()
                        on:click=move |_| {
                            let Some(sql) = ddl.with_untracked(|ddl| {
                                ddl.as_ref().map(|ddl| ddl.sql.clone())
                            }) else {
                                return;
                            };
                            copy_text(&sql);
                            copied.set(true);
                        }
                    >
                        "Copiar"
                    </button>
                    <button
                        type="button"
                        class="button button--primary"
                        disabled=move || ddl.get().is_none()
                        on:click=open_editor
                    >
                        "Abrir en el editor"
                    </button>
                </footer>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use arka_db_contract::schema::DialectDto;

    use super::{ddl_dialect_label, ddl_filename, ddl_issue};

    #[test]
    fn f_09_1_unsupported_objects_get_a_concrete_explanation() {
        assert!(ddl_issue("schema.ddl-unsupported").is_some_and(|text| text.contains("vista")));
        assert!(ddl_issue("schema.dialect-unsupported")
            .is_some_and(|text| text.contains("generador de DDL")));
        assert!(ddl_issue("schema.object-not-found").is_some());
        assert_eq!(ddl_issue("schema.connection-not-found"), None);
    }

    #[test]
    fn f_09_1_ddl_names_and_dialects_are_stable() {
        assert_eq!(ddl_dialect_label(DialectDto::Postgres), "PostgreSQL");
        assert_eq!(ddl_dialect_label(DialectDto::Mysql), "MySQL");
        assert_eq!(ddl_dialect_label(DialectDto::Mariadb), "MariaDB");
        assert_eq!(ddl_dialect_label(DialectDto::Sqlite), "SQLite");

        let name = ddl_filename("shop-prod", "tienda", "public.orders");
        assert!(
            name.starts_with("shop-prod-tienda-public-orders-ddl-"),
            "{name}"
        );
        assert!(name.ends_with(".sql"));
    }
}
