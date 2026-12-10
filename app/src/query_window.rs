// SPDX-License-Identifier: GPL-3.0-or-later

//! Ventanas independientes de consulta (F-06).
//!
//! El SQL nunca viaja por la URL: se deja en [`PendingQuerySql`] con la etiqueta de la ventana
//! y la propia ventana lo retira por IPC. La etiqueta incluye un hash estable del par
//! conexión/base para que dos pares distintos nunca compartan ventana aunque se saneen igual.

use std::collections::HashMap;
use std::sync::Mutex;

use sha2::{Digest, Sha256};

/// Prefijo y longitud máxima de la etiqueta de una ventana de consulta (límite de Tauri).
pub const QUERY_WINDOW_PREFIX: &str = "query-";
pub const QUERY_WINDOW_LABEL_MAX: usize = 64;
/// Dígitos hexadecimales del hash que desambigua la etiqueta.
const LABEL_HASH_HEX: usize = 12;

/// Evento DOM que la ventana escucha para retirar el SQL pendiente al reabrirse.
pub const QUERY_SQL_DOM_EVENT: &str = "arka-query-sql";

fn sanitize_label_char(ch: char) -> char {
    if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
        ch
    } else {
        '_'
    }
}

/// Hash estable del par: la longitud de la conexión hace inequívoca la frontera entre ambos.
fn label_hash(connection: &str, database: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(connection.len().to_le_bytes());
    hasher.update(connection.as_bytes());
    hasher.update(database.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        .chars()
        .take(LABEL_HASH_HEX)
        .collect()
}

/// Etiqueta estable y segura: `query-<conexión>-<base>-<hash>`.
///
/// Solo usa `[A-Za-z0-9_-]`, nunca supera 64 caracteres y es determinista: abrir dos veces la
/// misma conexión y base reutiliza la ventana. El hash evita colisiones entre pares que el
/// saneado o el truncado dejarían iguales (`a b`/`a_b`, `a-b`+`c`/`a`+`b-c`).
pub fn query_window_label(connection: &str, database: &str) -> String {
    let readable_max = QUERY_WINDOW_LABEL_MAX - QUERY_WINDOW_PREFIX.len() - 1 - LABEL_HASH_HEX;
    let readable: String = format!("{connection}-{database}")
        .chars()
        .map(sanitize_label_char)
        .take(readable_max)
        .collect();
    format!(
        "{QUERY_WINDOW_PREFIX}{readable}-{}",
        label_hash(connection, database)
    )
}

fn encode(value: &str) -> String {
    urlencoding::encode(value).into_owned()
}

/// Ruta de la ventana: solo conexión y base. El SQL va por [`PendingQuerySql`].
pub fn query_window_path(connection: &str, database: &str) -> String {
    format!(
        "index.html?detached=query&connection={}&database={}",
        encode(connection),
        encode(database),
    )
}

/// SQL pendiente de entregar a cada ventana de consulta, indexado por etiqueta.
///
/// Se consume una sola vez: retirar el SQL lo borra para que no quede en memoria ni se aplique
/// dos veces.
#[derive(Debug, Default)]
pub struct PendingQuerySql {
    pending: Mutex<HashMap<String, String>>,
}

impl PendingQuerySql {
    /// Deja el SQL para la ventana; un SQL vacío retira el anterior sin sustituirlo.
    pub fn put(&self, label: &str, sql: Option<String>) {
        let Ok(mut pending) = self.pending.lock() else {
            return;
        };
        match sql.filter(|sql| !sql.trim().is_empty()) {
            Some(sql) => {
                pending.insert(label.to_owned(), sql);
            }
            None => {
                pending.remove(label);
            }
        }
    }

    /// Retira el SQL pendiente de una ventana.
    pub fn take(&self, label: &str) -> Option<String> {
        self.pending.lock().ok()?.remove(label)
    }

    pub fn len(&self) -> usize {
        self.pending
            .lock()
            .map(|pending| pending.len())
            .unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Script que avisa a una ventana ya abierta de que tiene SQL nuevo que retirar.
pub fn notify_script() -> String {
    format!("window.dispatchEvent(new Event('{QUERY_SQL_DOM_EVENT}'));")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_safe(label: &str) -> bool {
        label
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    }

    #[test]
    fn f_06_1_query_window_label_is_stable_and_readable() {
        let label = query_window_label("prod-1", "shop");
        assert!(label.starts_with("query-prod-1-shop-"));
        assert_eq!(label, query_window_label("prod-1", "shop"));
    }

    #[test]
    fn f_06_1_query_window_label_sanitizes_unsafe_characters() {
        let label = query_window_label("prod 1/ñ", "shop:dev");
        assert!(label.starts_with("query-prod_1__-shop_dev-"));
        assert!(is_safe(&label));
    }

    #[test]
    fn f_06_1_query_window_label_never_exceeds_tauri_limit() {
        let long = "x".repeat(120);
        let label = query_window_label(&long, &long);
        assert_eq!(label.chars().count(), QUERY_WINDOW_LABEL_MAX);
        assert!(label.starts_with(QUERY_WINDOW_PREFIX));
        assert!(is_safe(&label));
    }

    /// #49: pares que se sanean o truncan igual abren ventanas distintas.
    #[test]
    fn f_06_1_query_window_labels_do_not_collide_after_sanitizing() {
        assert_ne!(
            query_window_label("a b", "c"),
            query_window_label("a_b", "c")
        );
        assert_ne!(
            query_window_label("a-b", "c"),
            query_window_label("a", "b-c")
        );
        let prefix = "x".repeat(80);
        assert_ne!(
            query_window_label(&format!("{prefix}1"), "db"),
            query_window_label(&format!("{prefix}2"), "db"),
        );
    }

    /// #49: el SQL no aparece en la URL de la ventana.
    #[test]
    fn f_06_1_query_window_path_never_carries_sql() {
        let path = query_window_path("prod 1", "shop&co");
        assert_eq!(
            path,
            "index.html?detached=query&connection=prod%201&database=shop%26co"
        );
        assert!(!path.contains("sql"));
    }

    /// #49: el SQL se entrega una sola vez y reabrir sustituye el anterior.
    #[test]
    fn f_06_1_pending_sql_is_taken_once_and_replaced_on_reopen() {
        let pending = PendingQuerySql::default();
        pending.put("query-a", Some("select 1".to_owned()));
        pending.put("query-a", Some("select 2".to_owned()));
        assert_eq!(pending.take("query-a").as_deref(), Some("select 2"));
        assert_eq!(pending.take("query-a"), None);
        assert!(pending.is_empty());
    }

    #[test]
    fn f_06_1_blank_sql_clears_the_pending_entry() {
        let pending = PendingQuerySql::default();
        pending.put("query-a", Some("select 1".to_owned()));
        pending.put("query-a", Some("   ".to_owned()));
        assert_eq!(pending.take("query-a"), None);
    }

    #[test]
    fn f_06_1_notify_script_dispatches_the_dom_event() {
        assert!(notify_script().contains(QUERY_SQL_DOM_EVENT));
    }

    /// La ventana escucha exactamente el evento que la app despacha.
    #[test]
    fn f_06_1_ui_listens_to_the_same_dom_event() {
        let ui = include_str!("../../ui/src/detached.rs");
        assert!(ui.contains(&format!("\"{QUERY_SQL_DOM_EVENT}\"")));
        assert!(ui.contains("take_query_window_sql"));
    }
}
