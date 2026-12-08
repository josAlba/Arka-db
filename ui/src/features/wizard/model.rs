// SPDX-License-Identifier: GPL-3.0-or-later

//! Estado del wizard de conexión (F-01.1): qué pide cada motor y qué falta en cada paso.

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
            Self::Engine => "Motor",
            Self::Server => "Conexión",
            Self::Look => "Aspecto",
            Self::Summary => "Probar y guardar",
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

pub const ENGINES: [EngineKindDto; 6] = [
    EngineKindDto::Mysql,
    EngineKindDto::Mariadb,
    EngineKindDto::Postgres,
    EngineKindDto::Sqlite,
    EngineKindDto::Redis,
    EngineKindDto::Influxdb,
];

fn default_port(engine: EngineKindDto) -> u16 {
    match engine {
        EngineKindDto::Postgres => 5432,
        EngineKindDto::Redis => 6379,
        EngineKindDto::Influxdb => 8086,
        _ => 3306,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Form {
    pub engine: EngineKindDto,
    pub name: String,
    pub environment: EnvironmentDto,
    pub path: String,
    pub host: String,
    pub port: String,
    pub database: String,
    pub username: String,
    pub password: Secret,
    pub tls: TlsModeDto,
    pub ssh: bool,
    pub ssh_host: String,
    pub ssh_port: String,
    pub ssh_user: String,
    pub ssh_method: SshMethod,
    pub ssh_key: String,
    pub ssh_secret: Secret,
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
            path: String::new(),
            host: String::new(),
            port: "3306".to_owned(),
            database: String::new(),
            username: String::new(),
            password: Secret::default(),
            tls: TlsModeDto::Disable,
            ssh: false,
            ssh_host: String::new(),
            ssh_port: "22".to_owned(),
            ssh_user: String::new(),
            ssh_method: SshMethod::Agent,
            ssh_key: String::new(),
            ssh_secret: Secret::default(),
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
        self.engine = engine;
        self.port = default_port(engine).to_string();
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
            path: detail.path.clone().unwrap_or_default(),
            host: detail.host.clone().unwrap_or_default(),
            port: detail
                .port
                .map(|port| port.to_string())
                .unwrap_or_else(|| default_port(detail.engine).to_string()),
            database: detail.database.clone().unwrap_or_default(),
            username: detail.username.clone().unwrap_or_default(),
            password: Secret::default(),
            tls: detail.tls,
            ssh: ssh.is_some(),
            ssh_host: ssh.map(|ssh| ssh.host.clone()).unwrap_or_default(),
            ssh_port: ssh
                .map(|ssh| ssh.port.to_string())
                .unwrap_or_else(|| "22".to_owned()),
            ssh_user: ssh.map(|ssh| ssh.user.clone()).unwrap_or_default(),
            ssh_method: ssh.map(|ssh| ssh_method(&ssh.method)).unwrap_or_default(),
            ssh_key: ssh.and_then(|ssh| ssh.key_path.clone()).unwrap_or_default(),
            ssh_secret: Secret::default(),
            color: detail.color.clone(),
            icon: detail.icon.clone(),
            group: detail.group.clone().unwrap_or_default(),
            favorite: detail.favorite,
        }
    }

    pub fn is_file(&self) -> bool {
        self.engine == EngineKindDto::Sqlite
    }

    /// Qué impide avanzar desde un paso, en palabras de persona.
    pub fn problem(&self, step: Step) -> Option<&'static str> {
        match step {
            Step::Engine | Step::Summary => None,
            Step::Server if self.is_file() => {
                blank(&self.path).then_some("Indica la ruta del archivo")
            }
            Step::Server => {
                if blank(&self.host) {
                    Some("Indica el servidor")
                } else if port_of(&self.port).is_none() {
                    Some("El puerto es un número entre 1 y 65535")
                } else if !self.ssh {
                    None
                } else if blank(&self.ssh_host) || blank(&self.ssh_user) {
                    Some("El túnel necesita servidor y usuario SSH")
                } else if port_of(&self.ssh_port).is_none() {
                    Some("El puerto SSH no es válido")
                } else if self.ssh_method == SshMethod::Key && blank(&self.ssh_key) {
                    Some("Indica la ruta de la clave privada")
                } else if self.ssh_method == SshMethod::Password && self.ssh_secret.0.is_empty() {
                    Some("Indica la contraseña SSH")
                } else {
                    None
                }
            }
            Step::Look => blank(&self.name).then_some("Ponle un nombre a la conexión"),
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
    }
}
