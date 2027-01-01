// SPDX-License-Identifier: GPL-3.0-or-later

//! Estado del wizard de conexión (F-01.1): qué pide cada motor y qué falta en cada paso.

use crate::i18n::t;
use arka_db_contract::connection::{
    ConnectionDetailDto, ConnectionDraft, EngineKindDto, EnvironmentDto, Secret, SshAuthDto,
    SshTunnelDto, TlsModeDto,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Engine,
    Server,
    Look,
    Summary,
}

impl Step {
    pub const ALL: [Self; 4] = [Self::Engine, Self::Server, Self::Look, Self::Summary];

    pub fn title(self) -> &'static str {
        match self {
            Self::Engine => t("wizard.step.engine"),
            Self::Server => t("topbar.hit.connection"),
            Self::Look => t("wizard.step.look"),
            Self::Summary => t("wizard.step.summary"),
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|step| *step == self).unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SshMethod {
    #[default]
    Agent,
    Key,
    Password,
}

/// Método SSH tal como lo serializa el contrato (`agent`, `key`, `password`).
fn ssh_method(value: &str) -> SshMethod {
    match value {
        "key" => SshMethod::Key,
        "password" => SshMethod::Password,
        _ => SshMethod::Agent,
    }
}

fn default_port(engine: EngineKindDto) -> u16 {
    match engine {
        EngineKindDto::Postgres => 5432,
        EngineKindDto::Redis => 6379,
        EngineKindDto::Influxdb => 8086,
        _ => 3306,
    }
}

/// Motores cuyo protocolo negocia el cifrado: solo ahí tiene sentido «Si se puede».
pub fn negotiates_tls(engine: EngineKindDto) -> bool {
    matches!(
        engine,
        EngineKindDto::Mysql | EngineKindDto::Mariadb | EngineKindDto::Postgres
    )
}

/// Una conexión nueva cifra si el servidor lo admite, sin fallar si no.
fn default_tls(engine: EngineKindDto) -> TlsModeDto {
    if negotiates_tls(engine) {
        TlsModeDto::Prefer
    } else {
        TlsModeDto::Disable
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Form {
    pub engine: EngineKindDto,
    pub name: String,
    pub environment: EnvironmentDto,
    /// Etiqueta personalizada que sustituye a la insignia del entorno.
    pub environment_label: String,
    /// Política efectiva de solo lectura.
    pub read_only: bool,
    /// `true` si la persona cambió el interruptor; así no se pisa al cambiar de entorno.
    pub read_only_touched: bool,
    pub path: String,
    pub host: String,
    pub port: String,
    pub database: String,
    pub username: String,
    pub password: Secret,
    /// El llavero ya guarda la contraseña del motor; editar sin escribirla la conserva.
    pub has_password: bool,
    pub tls: TlsModeDto,
    /// `true` si la persona eligió el modo TLS; así no se pisa al cambiar de motor.
    pub tls_touched: bool,
    pub ssh: bool,
    pub ssh_host: String,
    pub ssh_port: String,
    pub ssh_user: String,
    pub ssh_method: SshMethod,
    pub ssh_key: String,
    pub ssh_secret: Secret,
    /// El llavero ya guarda el secreto SSH que exige el método actual.
    pub has_ssh_secret: bool,
    pub color: Option<String>,
    pub icon: Option<String>,
    pub group: String,
    pub favorite: bool,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            engine: EngineKindDto::Mysql,
            name: String::new(),
            environment: EnvironmentDto::Dev,
            environment_label: String::new(),
            read_only: false,
            read_only_touched: false,
            path: String::new(),
            host: String::new(),
            port: "3306".to_owned(),
            database: String::new(),
            username: String::new(),
            password: Secret::default(),
            has_password: false,
            tls: default_tls(EngineKindDto::Mysql),
            tls_touched: false,
            ssh: false,
            ssh_host: String::new(),
            ssh_port: "22".to_owned(),
            ssh_user: String::new(),
            ssh_method: SshMethod::Agent,
            ssh_key: String::new(),
            ssh_secret: Secret::default(),
            has_ssh_secret: false,
            color: None,
            icon: None,
            group: String::new(),
            favorite: false,
        }
    }
}

fn port_of(value: &str) -> Option<u16> {
    value.trim().parse().ok().filter(|port| *port > 0)
}

fn blank(value: &str) -> bool {
    value.trim().is_empty()
}

fn optional(value: &str) -> Option<String> {
    (!blank(value)).then(|| value.trim().to_owned())
}

impl Form {
    pub fn choose(&mut self, engine: EngineKindDto) {
        self.choose_with_port(engine, None);
    }

    /// Elige un motor del catálogo y fija el puerto que declara su descriptor.
    ///
    /// Un motor de archivo (SQLite) no toca el puerto: el paso de conexión pide una ruta.
    pub fn choose_with_port(&mut self, engine: EngineKindDto, port: Option<u16>) {
        self.engine = engine;
        if !self.tls_touched || (self.tls == TlsModeDto::Prefer && !negotiates_tls(engine)) {
            self.tls = default_tls(engine);
        }
        if self.is_file() {
            return;
        }
        self.port = port.unwrap_or_else(|| default_port(engine)).to_string();
    }

    /// Producción siempre nace y permanece bloqueada; el desbloqueo es por sesión.
    pub fn locked_by_environment(&self) -> bool {
        self.environment == EnvironmentDto::Prod
    }

    /// Cambia el entorno sin pisar una elección explícita de solo lectura.
    pub fn set_environment(&mut self, environment: EnvironmentDto) {
        self.environment = environment;
        if self.locked_by_environment() {
            self.read_only = true;
        } else if !self.read_only_touched {
            self.read_only = false;
        }
    }

    /// Cambia el interruptor de solo lectura. En producción no se puede desactivar.
    pub fn set_read_only(&mut self, read_only: bool) {
        if self.locked_by_environment() {
            self.read_only = true;
            return;
        }
        self.read_only = read_only;
        self.read_only_touched = true;
    }

    /// Rellena el formulario con el detalle seguro de una conexión guardada.
    ///
    /// Los secretos no viajan en el detalle: `password` y `ssh_secret` quedan vacíos y el motor
    /// conserva los del llavero si no se envían de nuevo.
    pub fn from_detail(detail: &ConnectionDetailDto) -> Self {
        let ssh = detail.ssh.as_ref();
        Self {
            engine: detail.engine,
            name: detail.name.clone(),
            environment: detail.environment,
            environment_label: detail.environment_label.clone().unwrap_or_default(),
            read_only: detail.read_only || detail.environment == EnvironmentDto::Prod,
            read_only_touched: detail.read_only,
            path: detail.path.clone().unwrap_or_default(),
            host: detail.host.clone().unwrap_or_default(),
            port: detail
                .port
                .map(|port| port.to_string())
                .unwrap_or_else(|| default_port(detail.engine).to_string()),
            database: detail.database.clone().unwrap_or_default(),
            username: detail.username.clone().unwrap_or_default(),
            password: Secret::default(),
            has_password: detail.has_password,
            tls: detail.tls,
            tls_touched: true,
            ssh: ssh.is_some(),
            ssh_host: ssh.map(|ssh| ssh.host.clone()).unwrap_or_default(),
            ssh_port: ssh
                .map(|ssh| ssh.port.to_string())
                .unwrap_or_else(|| "22".to_owned()),
            ssh_user: ssh.map(|ssh| ssh.user.clone()).unwrap_or_default(),
            ssh_method: ssh.map(|ssh| ssh_method(&ssh.method)).unwrap_or_default(),
            ssh_key: ssh.and_then(|ssh| ssh.key_path.clone()).unwrap_or_default(),
            ssh_secret: Secret::default(),
            has_ssh_secret: ssh.is_some_and(|ssh| ssh.has_secret),
            color: detail.color.clone(),
            icon: detail.icon.clone(),
            group: detail.group.clone().unwrap_or_default(),
            favorite: detail.favorite,
        }
    }

    pub fn set_tls(&mut self, tls: TlsModeDto) {
        self.tls = tls;
        self.tls_touched = true;
    }

    pub fn is_file(&self) -> bool {
        self.engine == EngineKindDto::Sqlite
    }

    /// Qué impide avanzar desde un paso, en palabras de persona.
    pub fn problem(&self, step: Step) -> Option<&'static str> {
        match step {
            Step::Engine | Step::Summary => None,
            Step::Server if self.is_file() => blank(&self.path).then_some(t("wizard.error.path")),
            Step::Server => {
                if blank(&self.host) {
                    Some(t("wizard.error.host"))
                } else if port_of(&self.port).is_none() {
                    Some(t("wizard.error.port"))
                } else if !self.ssh {
                    None
                } else if blank(&self.ssh_host) || blank(&self.ssh_user) {
                    Some(t("wizard.error.ssh"))
                } else if port_of(&self.ssh_port).is_none() {
                    Some(t("wizard.error.ssh_port"))
                } else if self.ssh_method == SshMethod::Key && blank(&self.ssh_key) {
                    Some(t("wizard.error.ssh_key"))
                } else if self.ssh_method == SshMethod::Password
                    && self.ssh_secret.0.is_empty()
                    && !self.has_ssh_secret
                {
                    Some(t("wizard.error.ssh_password"))
                } else {
                    None
                }
            }
            Step::Look => blank(&self.name).then_some(t("wizard.error.name")),
        }
    }

    pub fn draft(&self) -> ConnectionDraft {
        let secret = |value: &Secret| (!value.0.is_empty()).then(|| value.clone());
        let ssh = (self.ssh && !self.is_file()).then(|| SshTunnelDto {
            host: self.ssh_host.trim().to_owned(),
            port: port_of(&self.ssh_port).unwrap_or(22),
            user: self.ssh_user.trim().to_owned(),
            auth: match self.ssh_method {
                SshMethod::Agent => SshAuthDto::Agent,
                SshMethod::Key => SshAuthDto::Key {
                    path: self.ssh_key.trim().to_owned(),
                    passphrase: secret(&self.ssh_secret),
                },
                SshMethod::Password => SshAuthDto::Password {
                    password: self.ssh_secret.clone(),
                },
            },
        });
        ConnectionDraft {
            name: self.name.trim().to_owned(),
            engine: self.engine,
            environment: self.environment,
            environment_label: optional(&self.environment_label),
            read_only: Some(self.read_only || self.locked_by_environment()),
            path: self.path.trim().to_owned(),
            host: self.host.trim().to_owned(),
            port: port_of(&self.port).unwrap_or_else(|| default_port(self.engine)),
            database: optional(&self.database),
            username: optional(&self.username),
            password: secret(&self.password),
            tls: self.tls,
            ssh,
            color: self.color.clone(),
            icon: self.icon.clone(),
            group: optional(&self.group),
            favorite: self.favorite,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> Form {
        let mut form = Form::default();
        form.choose(EngineKindDto::Postgres);
        form.host = "db.local".to_owned();
        form.name = "Tienda".to_owned();
        form
    }

    #[test]
    fn f_01_1_choosing_an_engine_sets_its_default_port() {
        let mut form = Form::default();
        form.choose(EngineKindDto::Redis);
        assert_eq!(form.port, "6379");
        form.choose(EngineKindDto::Mariadb);
        assert_eq!(form.port, "3306");
    }

    #[test]
    fn f_01_1_new_connections_encrypt_when_the_server_allows_it() {
        let mut form = Form::default();
        assert_eq!(form.tls, TlsModeDto::Prefer);
        form.choose(EngineKindDto::Redis);
        assert_eq!(form.tls, TlsModeDto::Disable, "Redis no negocia");
        form.choose(EngineKindDto::Postgres);
        assert_eq!(form.tls, TlsModeDto::Prefer);

        // La elección de la persona se respeta al cambiar de motor.
        form.set_tls(TlsModeDto::Require);
        form.choose(EngineKindDto::Mariadb);
        assert_eq!(form.tls, TlsModeDto::Require);
        form.set_tls(TlsModeDto::Prefer);
        form.choose(EngineKindDto::Redis);
        assert_eq!(form.tls, TlsModeDto::Disable);
    }

    #[test]
    fn f_19_4_choosing_a_catalog_driver_uses_its_declared_port() {
        let mut form = Form::default();
        form.choose_with_port(EngineKindDto::Influxdb, Some(8086));
        assert_eq!(form.engine, EngineKindDto::Influxdb);
        assert_eq!(form.port, "8086");

        // SQLite es un archivo: el puerto deja de tener sentido y no se pisa por accidente.
        form.choose_with_port(EngineKindDto::Sqlite, None);
        assert_eq!(form.engine, EngineKindDto::Sqlite);
        assert_eq!(form.port, "8086");
    }

    #[test]
    fn f_01_1_each_step_says_what_is_missing() {
        let mut form = server();
        assert_eq!(form.problem(Step::Server), None);
        form.port = "abc".to_owned();
        assert!(form.problem(Step::Server).is_some());

        form.choose(EngineKindDto::Sqlite);
        assert!(form.problem(Step::Server).is_some(), "falta la ruta");
        form.path = "/tmp/a.db".to_owned();
        assert_eq!(form.problem(Step::Server), None);

        form.name = " ".to_owned();
        assert!(form.problem(Step::Look).is_some());
    }

    #[test]
    fn f_01_6_the_draft_only_carries_a_tunnel_when_enabled() {
        let mut form = server();
        form.ssh_host = "bastion".to_owned();
        assert_eq!(form.draft().ssh, None);

        form.ssh = true;
        assert!(form.problem(Step::Server).is_some(), "falta el usuario SSH");
        form.ssh_user = "ana".to_owned();
        assert_eq!(form.draft().ssh.expect("túnel").port, 22);
    }

    fn detail() -> arka_db_contract::connection::ConnectionDetailDto {
        use arka_db_contract::connection::SshSummaryDto;

        arka_db_contract::connection::ConnectionDetailDto {
            id: "c1".to_owned(),
            name: "Tienda".to_owned(),
            engine: EngineKindDto::Postgres,
            environment: EnvironmentDto::Staging,
            environment_label: Some("QA".to_owned()),
            read_only: false,
            path: None,
            host: Some("db.local".to_owned()),
            port: Some(5433),
            database: Some("shop".to_owned()),
            username: Some("ana".to_owned()),
            has_password: true,
            tls: TlsModeDto::Require,
            ssh: Some(SshSummaryDto {
                host: "bastion".to_owned(),
                port: 2222,
                user: "salto".to_owned(),
                method: "key".to_owned(),
                key_path: Some("/home/ana/.ssh/id".to_owned()),
                has_secret: true,
            }),
            color: Some("#FF7A18".to_owned()),
            icon: Some("boxes".to_owned()),
            group: Some("Equipo".to_owned()),
            favorite: true,
        }
    }

    #[test]
    fn f_01_1_from_detail_fills_every_field_without_secrets() {
        let form = Form::from_detail(&detail());

        assert_eq!(form.name, "Tienda");
        assert_eq!(form.engine, EngineKindDto::Postgres);
        assert_eq!(form.environment, EnvironmentDto::Staging);
        assert_eq!(form.environment_label, "QA");
        assert!(!form.read_only);
        assert!(!form.read_only_touched);
        assert_eq!(form.host, "db.local");
        assert_eq!(form.port, "5433");
        assert_eq!(form.database, "shop");
        assert_eq!(form.username, "ana");
        assert_eq!(form.tls, TlsModeDto::Require);
        assert!(form.ssh);
        assert_eq!(form.ssh_host, "bastion");
        assert_eq!(form.ssh_port, "2222");
        assert_eq!(form.ssh_user, "salto");
        assert_eq!(form.ssh_method, SshMethod::Key);
        assert_eq!(form.ssh_key, "/home/ana/.ssh/id");
        assert_eq!(form.group, "Equipo");
        assert!(form.favorite);

        // Los secretos nunca llegan a la UI: el formulario los deja vacíos.
        assert!(form.password.0.is_empty());
        assert!(form.ssh_secret.0.is_empty());

        let draft = form.draft();
        assert_eq!(draft.password, None);
        let expected = SshAuthDto::Key {
            path: "/home/ana/.ssh/id".to_owned(),
            passphrase: None,
        };
        assert_eq!(draft.ssh.expect("túnel").auth, expected);
        assert_eq!(draft.group.as_deref(), Some("Equipo"));
        assert!(draft.favorite);
        assert_eq!(draft.name, "Tienda");
        assert_eq!(draft.environment_label.as_deref(), Some("QA"));
        assert_eq!(draft.read_only, Some(false));
    }

    #[test]
    fn f_01_3_production_locks_read_only_and_restores_the_default_when_left() {
        let mut form = Form::default();
        assert!(!form.read_only);
        assert!(!form.locked_by_environment());

        form.set_environment(EnvironmentDto::Prod);
        assert!(form.read_only);
        assert!(form.locked_by_environment());
        // El interruptor bloqueado no puede desactivar la política de producción.
        form.set_read_only(false);
        assert!(form.read_only);

        form.set_environment(EnvironmentDto::Dev);
        assert!(
            !form.read_only,
            "sin tocar el interruptor vuelve al valor por defecto"
        );
    }

    #[test]
    fn f_01_3_an_explicit_read_only_choice_survives_environment_changes() {
        let mut form = Form::default();
        form.set_read_only(true);
        assert!(form.read_only_touched);

        form.set_environment(EnvironmentDto::Test);
        assert!(form.read_only);

        form.set_environment(EnvironmentDto::Prod);
        assert!(form.read_only);
        form.set_environment(EnvironmentDto::Staging);
        assert!(form.read_only);
    }

    #[test]
    fn f_01_3_draft_sends_trimmed_label_and_effective_read_only() {
        let mut form = server();
        assert_eq!(form.draft().environment_label, None);
        assert_eq!(form.draft().read_only, Some(false));

        form.environment_label = "  Preproducción  ".to_owned();
        form.read_only = true;
        let draft = form.draft();
        assert_eq!(draft.environment_label.as_deref(), Some("Preproducción"));
        assert_eq!(draft.read_only, Some(true));

        form.environment_label = "   ".to_owned();
        form.set_environment(EnvironmentDto::Prod);
        let draft = form.draft();
        assert_eq!(draft.environment_label, None);
        assert_eq!(draft.read_only, Some(true));
    }

    #[test]
    fn f_01_3_from_detail_keeps_a_custom_label_and_production_lock() {
        let mut detail = detail();
        detail.environment = EnvironmentDto::Prod;
        detail.environment_label = Some("Producción UE".to_owned());
        detail.read_only = true;

        let form = Form::from_detail(&detail);

        assert_eq!(form.environment, EnvironmentDto::Prod);
        assert_eq!(form.environment_label, "Producción UE");
        assert!(form.read_only);
        assert!(form.read_only_touched);

        let draft = form.draft();
        assert_eq!(draft.environment_label.as_deref(), Some("Producción UE"));
        assert_eq!(draft.read_only, Some(true));
    }
}
