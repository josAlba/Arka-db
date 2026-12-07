// SPDX-License-Identifier: GPL-3.0-or-later

use crate::shared::{AppResult, DomainError};

const MAX_NAME: usize = 60;

fn looks_like_email(email: &str) -> bool {
    let mut parts = email.split('@');
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    !local.is_empty() && domain.contains('.') && !email.contains(char::is_whitespace)
}

/// Perfil local: solo sirve para mostrar nombre y avatar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserProfile {
    display_name: String,
    email: String,
}

impl UserProfile {
    pub fn new(display_name: &str, email: &str) -> AppResult<Self> {
        let display_name = display_name.trim().to_owned();
        if display_name.chars().count() > MAX_NAME {
            return Err(DomainError::new(
                "settings.invalid-name",
                "El nombre admite hasta 60 caracteres",
            ));
        }
        let email = email.trim().to_lowercase();
        if !email.is_empty() && !looks_like_email(&email) {
            return Err(DomainError::new(
                "settings.invalid-email",
                "El correo no tiene un formato válido",
            ));
        }
        Ok(Self {
            display_name,
            email,
        })
    }

    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    pub fn email(&self) -> &str {
        &self.email
    }
}

/// Modelo elegido y su ventana de contexto. La clave vive en el llavero, no aquí.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AiSettings {
    model: Option<String>,
    context_length: Option<u32>,
}

impl AiSettings {
    pub fn new(model: Option<&str>, context_length: Option<u32>) -> AppResult<Self> {
        let model = model.map(str::trim).filter(|model| !model.is_empty());
        if model.is_some_and(|model| model.len() > 200 || model.contains(char::is_whitespace)) {
            return Err(DomainError::new(
                "assistant.invalid-model",
                "El identificador del modelo no es válido",
            ));
        }
        Ok(Self {
            context_length: model.and(context_length),
            model: model.map(str::to_owned),
        })
    }

    pub fn model(&self) -> Option<&str> {
        self.model.as_deref()
    }

    pub fn context_length(&self) -> Option<u32> {
        self.context_length
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    pub profile: UserProfile,
    pub ai: AiSettings,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_11_profile_normalizes_the_email_and_allows_it_to_be_empty() {
        let profile = UserProfile::new("  Ada  ", " Ada@Example.COM ").expect("válido");
        assert_eq!(profile.display_name(), "Ada");
        assert_eq!(profile.email(), "ada@example.com");
        assert_eq!(UserProfile::new("", "").expect("vacío").email(), "");
    }

    #[test]
    fn f_11_profile_rejects_malformed_values() {
        for email in [
            "ada",
            "ada@",
            "@example.com",
            "a b@example.com",
            "a@b@c.com",
        ] {
            let error = UserProfile::new("Ada", email).expect_err(email);
            assert_eq!(error.code(), "settings.invalid-email");
        }
        let error = UserProfile::new(&"x".repeat(61), "").expect_err("largo");
        assert_eq!(error.code(), "settings.invalid-name");
    }

    #[test]
    fn f_11_ai_settings_treat_a_blank_model_as_not_configured() {
        let blank = AiSettings::new(Some("  "), Some(10)).expect("válido");
        assert_eq!((blank.model(), blank.context_length()), (None, None));
        let chosen = AiSettings::new(Some(" vendor/model "), Some(128_000)).expect("válido");
        assert_eq!(chosen.model(), Some("vendor/model"));
        assert_eq!(chosen.context_length(), Some(128_000));
        let error = AiSettings::new(Some("dos palabras"), None).expect_err("espacios");
        assert_eq!(error.code(), "assistant.invalid-model");
    }
}
