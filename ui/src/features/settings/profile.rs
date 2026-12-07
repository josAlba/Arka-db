// SPDX-License-Identifier: GPL-3.0-or-later

//! Avatar: Gravatar si hay correo, iniciales si no.

use sha2::{Digest, Sha256};

/// URL de Gravatar con el hash SHA-256 del correo; el correo nunca viaja en claro.
/// `d=404` permite caer a las iniciales cuando no hay foto.
pub fn gravatar_url(email: &str, size: u32) -> Option<String> {
    let email = email.trim().to_lowercase();
    if email.is_empty() {
        return None;
    }
    let hash: String = Sha256::digest(email.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Some(format!(
        "https://www.gravatar.com/avatar/{hash}?s={size}&d=404"
    ))
}

pub fn initials(name: &str) -> String {
    let letters: String = name
        .split_whitespace()
        .take(2)
        .filter_map(|word| word.chars().next())
        .flat_map(char::to_uppercase)
        .collect();
    if letters.is_empty() {
        "?".to_owned()
    } else {
        letters
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_11_gravatar_hashes_the_normalized_email() {
        let url = gravatar_url(" Test@Example.com ", 64).expect("url");

        assert_eq!(
            url,
            "https://www.gravatar.com/avatar/973dfe463ec85785f5f95af5ba3906eedb2d931c24e69824a89ea65dba4e813b?s=64&d=404"
        );
        assert_eq!(gravatar_url("", 64), None);
    }

    #[test]
    fn f_11_initials_use_up_to_two_words() {
        assert_eq!(initials("ada lovelace byron"), "AL");
        assert_eq!(initials("  ñu "), "Ñ");
        assert_eq!(initials(""), "?");
    }
}
