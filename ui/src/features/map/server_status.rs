// SPDX-License-Identifier: GPL-3.0-or-later

//! Estados del mapa de inicio (F-03.4). El estado nunca depende solo del color.

use crate::i18n::t;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServerStatus {
    Online,
    Connecting,
    Querying,
    Idle,
    Slow,
    ReadOnly,
    Error,
    Offline,
    Disabled,
}

impl ServerStatus {
    pub const ALL: [ServerStatus; 9] = [
        ServerStatus::Online,
        ServerStatus::Connecting,
        ServerStatus::Querying,
        ServerStatus::Idle,
        ServerStatus::Slow,
        ServerStatus::ReadOnly,
        ServerStatus::Error,
        ServerStatus::Offline,
        ServerStatus::Disabled,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Online => t("server_status.label.online"),
            Self::Connecting => t("server_status.label.connecting"),
            Self::Querying => t("server_status.label.querying"),
            Self::Idle => t("server_status.label.idle"),
            Self::Slow => t("server_status.label.slow"),
            Self::ReadOnly => t("server_status.label.read_only"),
            Self::Error => t("server_status.label.error"),
            Self::Offline => t("server_status.label.offline"),
            Self::Disabled => t("server_status.label.disabled"),
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Online => t("server_status.description.online"),
            Self::Connecting => t("server_status.description.connecting"),
            Self::Querying => t("server_status.description.querying"),
            Self::Idle => t("server_status.description.idle"),
            Self::Slow => t("server_status.description.slow"),
            Self::ReadOnly => t("server_status.description.read_only"),
            Self::Error => t("server_status.description.error"),
            Self::Offline => t("server_status.description.offline"),
            Self::Disabled => t("server_status.description.disabled"),
        }
    }

    pub fn is_actionable(self) -> bool {
        !matches!(self, Self::Connecting | Self::Offline | Self::Disabled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_03_4_status_labels_never_depend_only_on_color() {
        assert_eq!(ServerStatus::ALL.len(), 9);

        for status in ServerStatus::ALL {
            assert!(!status.label().is_empty());
            assert!(!status.description().is_empty());
        }

        assert_eq!(ServerStatus::Querying.label(), "Consultando");
        assert_eq!(ServerStatus::Error.label(), "Con error");
        assert_eq!(ServerStatus::ReadOnly.label(), "Solo lectura");
    }

    #[test]
    fn f_03_4_transient_or_offline_states_are_not_actionable() {
        assert!(ServerStatus::Online.is_actionable());
        assert!(!ServerStatus::Connecting.is_actionable());
        assert!(!ServerStatus::Offline.is_actionable());
        assert!(!ServerStatus::Disabled.is_actionable());
    }
}
