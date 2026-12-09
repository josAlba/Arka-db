// SPDX-License-Identifier: GPL-3.0-or-later

//! Router de datos: elige el adaptador por motor y abre el túnel SSH si hace falta.

use arka_db_core::connections::{
    ConnectionProfile, ConnectionSecrets, EngineKind, ServerTarget, TlsMode,
};
use arka_db_core::data::{
    DataApplyRequest, DataApplyResult, DataPage, DataReader, DataWriter, PageRequest,
};
use arka_db_core::shared::{AppResult, Ctx, DomainError};

use crate::mysql::MySqlData;
use crate::postgres::PostgresData;
use crate::sqlite::SqliteData;
use crate::tunnel::{Tunnel, TunnelSettings};

/// Selecciona el adaptador de datos según el motor y redirige por el túnel SSH.
pub struct DataRouter {
    sqlite: SqliteData,
    mysql: MySqlData,
    postgres: PostgresData,
    tunnels: TunnelSettings,
}

impl DataRouter {
    pub fn new() -> Self {
        Self {
            sqlite: SqliteData::new(),
            mysql: MySqlData::new(),
            postgres: PostgresData::new(),
            tunnels: TunnelSettings::default(),
        }
    }

    pub fn with_tunnel_settings(mut self, tunnels: TunnelSettings) -> Self {
        self.tunnels = tunnels;
        self
    }

    async fn direct_page(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        request: &PageRequest,
        ctx: &Ctx,
    ) -> AppResult<DataPage> {
        match profile.engine() {
            EngineKind::Sqlite => self.sqlite.page(profile, secrets, request, ctx).await,
            EngineKind::MySql | EngineKind::MariaDb => {
                self.mysql.page(profile, secrets, request, ctx).await
            }
            EngineKind::Postgres => self.postgres.page(profile, secrets, request, ctx).await,
            engine => Err(unsupported(engine)),
        }
    }

    async fn direct_apply(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        request: &DataApplyRequest,
        ctx: &Ctx,
    ) -> AppResult<DataApplyResult> {
        match profile.engine() {
            EngineKind::Sqlite => self.sqlite.apply(profile, secrets, request, ctx).await,
            EngineKind::MySql | EngineKind::MariaDb => {
                self.mysql.apply(profile, secrets, request, ctx).await
            }
            EngineKind::Postgres => self.postgres.apply(profile, secrets, request, ctx).await,
            engine => Err(unsupported(engine)),
        }
    }
}

impl Default for DataRouter {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl DataReader for DataRouter {
    async fn page(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        request: &PageRequest,
        ctx: &Ctx,
    ) -> AppResult<DataPage> {
        let (Some(ssh), Some(target)) = (profile.ssh(), profile.location().server_target()) else {
            return self.direct_page(profile, secrets, request, ctx).await;
        };
        reject_verify_full(profile)?;
        let tunnel =
            Tunnel::open(ssh, target.host(), target.port(), secrets, &self.tunnels).await?;
        let local = local_target(target, tunnel.local_port)?;
        self.direct_page(&profile.clone().redirected(local), secrets, request, ctx)
            .await
    }
}

#[async_trait::async_trait]
impl DataWriter for DataRouter {
    async fn apply(
        &self,
        profile: &ConnectionProfile,
        secrets: &ConnectionSecrets,
        request: &DataApplyRequest,
        ctx: &Ctx,
    ) -> AppResult<DataApplyResult> {
        crate::data_sql::guard_write(profile, request)?;
        let (Some(ssh), Some(target)) = (profile.ssh(), profile.location().server_target()) else {
            return self.direct_apply(profile, secrets, request, ctx).await;
        };
        reject_verify_full(profile)?;
        let tunnel =
            Tunnel::open(ssh, target.host(), target.port(), secrets, &self.tunnels).await?;
        let local = local_target(target, tunnel.local_port)?;
        self.direct_apply(&profile.clone().redirected(local), secrets, request, ctx)
            .await
    }
}

fn reject_verify_full(profile: &ConnectionProfile) -> AppResult<()> {
    if profile.tls() == TlsMode::VerifyFull {
        return Err(DomainError::new(
            "ssh.tls-verify-unsupported",
            "«Verificar certificado» no funciona aún con túnel SSH: usa «Obligatorio»",
        ));
    }
    Ok(())
}

fn local_target(target: &ServerTarget, port: u16) -> AppResult<ServerTarget> {
    ServerTarget::new(
        "127.0.0.1",
        port,
        target.database().map(str::to_owned),
        target.username().map(str::to_owned),
    )
}

fn unsupported(engine: EngineKind) -> DomainError {
    DomainError::new(
        "data.engine-unsupported",
        "Este motor todavía no tiene adaptador de datos",
    )
    .with_detail("engine", engine.display_name())
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_core::connections::{
        ConnectionId, ConnectionName, Environment, SshAuth, SshTunnel,
    };
    use arka_db_core::data::{CellEdit, RowPatch};
    use arka_db_core::query::CellValue;

    #[tokio::test]
    async fn f_08_1_engines_without_data_report_a_stable_code() {
        let target = ServerTarget::new("127.0.0.1", 6379, None, None).expect("destino");
        let profile = ConnectionProfile::redis(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Cache").expect("nombre"),
            target,
            Environment::Dev,
        )
        .expect("perfil");
        let request = PageRequest::new("", "", "keys", 10, 0, None, false).expect("página");

        let error = DataRouter::new()
            .page(
                &profile,
                &ConnectionSecrets::default(),
                &request,
                &Ctx::new(),
            )
            .await
            .expect_err("Redis no pagina datos relacionales");

        assert_eq!(error.code(), "data.engine-unsupported");
        assert_eq!(
            error.details().get("engine").map(String::as_str),
            Some("Redis")
        );
    }

    #[tokio::test]
    async fn f_08_1_ssh_with_verify_full_is_rejected_before_opening_the_tunnel() {
        let target =
            ServerTarget::new("db.internal", 5432, Some("shop".to_owned()), None).expect("destino");
        let ssh = SshTunnel::new("bastion.internal", 22, "arka", SshAuth::Agent).expect("ssh");
        let profile = ConnectionProfile::postgres(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            target,
            Environment::Dev,
        )
        .expect("perfil")
        .with_ssh(Some(ssh))
        .with_tls(TlsMode::VerifyFull);
        let request = PageRequest::new("", "", "customers", 10, 0, None, false).expect("página");

        let error = DataRouter::new()
            .page(
                &profile,
                &ConnectionSecrets::default(),
                &request,
                &Ctx::new(),
            )
            .await
            .expect_err("verify-full con SSH");

        assert_eq!(error.code(), "ssh.tls-verify-unsupported");
    }

    #[tokio::test]
    async fn f_08_4_locked_profiles_are_rejected_before_the_engine() {
        let directory = tempfile::tempdir().expect("dir");
        let path = directory.path().join("locked.db");
        let connection = rusqlite::Connection::open(&path).expect("abrir");
        connection
            .execute_batch("CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT);")
            .expect("tabla");
        drop(connection);

        let profile = ConnectionProfile::sqlite(
            ConnectionId::new("conn-1").expect("id"),
            ConnectionName::new("Tienda").expect("nombre"),
            arka_db_core::connections::SqlitePath::new(path.display().to_string()).expect("ruta"),
            Environment::Prod,
        )
        .expect("perfil");
        let patch = RowPatch::new(
            vec![CellEdit::new("id", CellValue::Int(1)).expect("id")],
            vec![CellEdit::new("name", CellValue::Text("Ana".to_owned())).expect("nombre")],
        )
        .expect("fila");
        let request =
            DataApplyRequest::new("", "main", "customers", vec![patch], None).expect("petición");

        let error = DataRouter::new()
            .apply(
                &profile,
                &ConnectionSecrets::default(),
                &request,
                &Ctx::new(),
            )
            .await
            .expect_err("solo lectura");

        assert_eq!(error.code(), "data.read-only");
    }
}
