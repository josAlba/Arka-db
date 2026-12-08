// SPDX-License-Identifier: GPL-3.0-or-later

//! Descarga de texto generado en la UI (F-16/F-04.5).
//!
//! La UI nunca escribe en disco: construye un `Blob`, lo expone con una URL de objeto y deja
//! que el navegador abra el diálogo de descarga. No hay JavaScript escrito a mano ni acceso
//! fuera del DOM.

use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Blob, BlobPropertyBag, HtmlAnchorElement, Url};

/// Descarga `content` como archivo con `filename` y tipo MIME.
///
/// La URL de objeto se revoca siempre, incluso si el navegador rechaza el clic: no queda
/// memoria reservada por cada exportación.
pub fn download(filename: &str, content: &str, mime: &str) {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };

    let parts = js_sys::Array::new();
    parts.push(&JsValue::from_str(content));
    let options = BlobPropertyBag::new();
    options.set_type(mime);

    let Ok(blob) = Blob::new_with_str_sequence_and_options(parts.as_ref(), &options) else {
        return;
    };
    let Ok(url) = Url::create_object_url_with_blob(&blob) else {
        return;
    };

    let click = || {
        let Ok(element) = document.create_element("a") else {
            return;
        };
        let Ok(anchor) = element.dyn_into::<HtmlAnchorElement>() else {
            return;
        };
        anchor.set_href(&url);
        anchor.set_download(filename);
        // Firefox solo dispara `click` si el enlace está en el documento.
        let body = document.body();
        if let Some(body) = body.as_ref() {
            let _ = body.append_child(&anchor);
        }
        anchor.click();
        anchor.remove();
    };
    click();

    let _ = Url::revoke_object_url(&url);
}

/// Marca temporal local `YYYYMMDD-HHMM` para el nombre del archivo.
///
/// En el host (tests) no hay reloj del navegador: se usa una marca fija con el mismo formato
/// para poder validar el nombre sin depender del día en que se ejecutan las pruebas.
#[cfg(target_arch = "wasm32")]
pub fn timestamp_stamp() -> String {
    let now = js_sys::Date::new_0();
    format!(
        "{:04}{:02}{:02}-{:02}{:02}",
        now.get_full_year(),
        now.get_month() + 1,
        now.get_date(),
        now.get_hours(),
        now.get_minutes(),
    )
}

#[cfg(not(target_arch = "wasm32"))]
pub fn timestamp_stamp() -> String {
    "19700101-0000".to_owned()
}

/// Fragmento estable para nombres de archivo: minúsculas, alfanuméricos y guiones simples.
///
/// Los acentos y símbolos no ASCII se sustituyen por `-`; nunca se genera una ruta ni un
/// nombre vacío. Es puro para poder probarlo sin DOM.
pub fn slug(text: &str) -> String {
    let mut slug = String::new();
    let mut pending_dash = false;

    for character in text.chars() {
        if character.is_alphanumeric() {
            if pending_dash && !slug.is_empty() {
                slug.push('-');
            }
            pending_dash = false;
            slug.extend(character.to_lowercase());
        } else {
            pending_dash = true;
        }
    }

    if slug.is_empty() {
        "export".to_owned()
    } else {
        slug
    }
}

/// Nombre `parte-parte-YYYYMMDD-HHMM.ext`, con las partes vacías descartadas.
pub fn build_filename(parts: &[&str], extension: &str) -> String {
    let mut name = parts
        .iter()
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .map(slug)
        .collect::<Vec<_>>()
        .join("-");
    if name.is_empty() {
        name = "export".to_owned();
    }
    format!("{name}-{}.{extension}", timestamp_stamp())
}

#[cfg(test)]
mod tests {
    use super::{build_filename, slug};

    #[test]
    fn f_16_slug_keeps_names_filesystem_safe() {
        assert_eq!(slug("Mi Tienda"), "mi-tienda");
        assert_eq!(slug("public.orders"), "public-orders");
        assert_eq!(slug("  --  "), "export");
        assert_eq!(slug("Café"), "café");
        assert_eq!(slug("a___b"), "a-b");
    }

    #[test]
    fn f_16_filename_joins_parts_and_stamp() {
        let name = build_filename(&["Tienda", "shop", "orders"], "csv");
        let stem = name.trim_end_matches(".csv");
        assert!(stem.starts_with("tienda-shop-orders-"));
        let stamp = &stem["tienda-shop-orders-".len()..];
        assert_eq!(stamp.len(), 13, "YYYYMMDD-HHMM: {stamp}");
        assert_eq!(&stamp[8..9], "-");
        assert!(stamp[..8]
            .chars()
            .all(|character| character.is_ascii_digit()));
        assert!(stamp[9..]
            .chars()
            .all(|character| character.is_ascii_digit()));
    }
}
