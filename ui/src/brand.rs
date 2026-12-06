// SPDX-License-Identifier: GPL-3.0-or-later

//! Assets de marca embebidos. Se crean object URLs para no duplicar binarios en `ui/`.

use std::sync::OnceLock;

static LOGO: OnceLock<String> = OnceLock::new();
static LOGO_MARK: OnceLock<String> = OnceLock::new();

/// Logo completo (1024 × 1024) sobre fondo cálido.
pub fn logo_url() -> &'static str {
    LOGO.get_or_init(|| object_url(include_bytes!("../../docs/brand/logo.png"), "image/png"))
        .as_str()
}

/// Símbolo sin fondo.
pub fn logo_mark_url() -> &'static str {
    LOGO_MARK
        .get_or_init(|| {
            object_url(
                include_bytes!("../../docs/brand/logo-mark.svg"),
                "image/svg+xml",
            )
        })
        .as_str()
}

fn object_url(bytes: &'static [u8], mime: &str) -> String {
    let array = js_sys::Uint8Array::from(bytes);
    let parts = js_sys::Array::new();
    parts.push(array.as_ref());

    let options = web_sys::BlobPropertyBag::new();
    options.set_type(mime);

    match web_sys::Blob::new_with_u8_array_sequence_and_options(parts.as_ref(), &options) {
        Ok(blob) => web_sys::Url::create_object_url_with_blob(&blob).unwrap_or_default(),
        Err(_) => String::new(),
    }
}
