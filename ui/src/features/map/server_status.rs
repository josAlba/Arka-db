// SPDX-License-Identifier: GPL-3.0-or-later

//! Estados del mapa de inicio (F-03.4). El estado nunca depende solo del color.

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
            Self::Online => "En línea",
            Self::Connecting => "Conectando",
            Self::Querying => "Consultando",
            Self::Idle => "Inactivo",
            Self::Slow => "Lenta",
            Self::ReadOnly => "Solo lectura",
            Self::Error => "Con error",
            Self::Offline => "Sin conexión",
            Self::Disabled => "Deshabilitado",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Online => "Responde y acepta consultas",
            Self::Connecting => "Estableciendo la conexión",
            Self::Querying => "Hay una consulta en curso",
            Self::Idle => "Conectado, sin actividad reciente",
            Self::Slow => "La latencia supera el umbral",
            Self::ReadOnly => "Las escrituras están bloqueadas",
            Self::Error => "La última operación falló",
            Self::Offline => "No se puede alcanzar el servidor",
            Self::Disabled => "La conexión está pausada",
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
