// SPDX-License-Identifier: GPL-3.0-or-later

//! Prueba contra servidores reales. Cada motor se activa con `ARKA_LIVE_<MOTOR>=puerto`:
//! `cargo test -p arka-db-engines --test live -- --ignored --nocapture`.
//! Usuario `arka`, contraseña `arka-secret` (en InfluxDB, el token `arka-token`).

use std::sync::Arc;

use arka_db_core::catalog::application::CatalogReader;
use arka_db_core::connections::{
    ConnectionId, ConnectionName, ConnectionProfile, ConnectionSecrets, Environment, ServerTarget,
    SshAuth, SshTunnel, TlsMode,
};
use arka_db_core::shared::{Clock, Timestamp};
use arka_db_engines::tunnel::TunnelSettings;
use arka_db_engines::CatalogReaderRouter;

struct FixedClock;
impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(1)
    }
}

type Build = fn(
    ConnectionId,
    ConnectionName,
    ServerTarget,
    Environment,
) -> arka_db_core::shared::AppResult<ConnectionProfile>;

fn profile(
    build: Build,
    port: u16,
    database: Option<&str>,
    user: Option<&str>,
) -> ConnectionProfile {
    let target = ServerTarget::new(
        "127.0.0.1",
        port,
        database.map(str::to_owned),
        user.map(str::to_owned),
    )
    .expect("destino");
    build(
        ConnectionId::new("live").expect("id"),
        ConnectionName::new("live").expect("nombre"),
        target,
        Environment::Dev,
    )
    .expect("perfil")
}

fn password(value: &str) -> ConnectionSecrets {
    ConnectionSecrets {
        password: Some(value.to_owned()),
        ..Default::default()
    }
}

fn router() -> CatalogReaderRouter {
    CatalogReaderRouter::new(Arc::new(FixedClock))
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime")
}

async fn check(label: &str, profile: ConnectionProfile, secret: &str) {
    let snapshot = router()
        .snapshot(&profile, &password(secret))
        .await
        .unwrap_or_else(|error| panic!("{label}: {error:?}"));
    let summary: Vec<String> = snapshot
        .databases()
        .iter()
        .map(|database| {
            let tables = database.schemas().iter().flat_map(|schema| schema.tables());
            let keys: usize = tables.clone().map(|t| t.foreign_keys().len()).sum();
            format!("{}: {} tablas, {keys} FK", database.name(), tables.count())
        })
        .collect();
    println!("{label} {} → {summary:?}", snapshot.server_version());

    let wrong = router()
        .snapshot(&profile, &password("incorrecta"))
        .await
        .expect_err("contraseña incorrecta");
    assert_eq!(
        wrong.message(),
        "Autenticación rechazada",
        "{label}: {wrong:?}"
    );
}

fn port(variable: &str) -> Option<u16> {
    std::env::var(variable).ok()?.parse().ok()
}

#[test]
#[ignore = "necesita servidores reales"]
fn f_01_2_connects_to_every_server_engine() {
    runtime().block_on(async {
        let arka = Some("arka");
        if let Some(p) = port("ARKA_LIVE_MARIADB") {
            check(
                "MariaDB",
                profile(ConnectionProfile::mariadb, p, None, arka),
                "arka-secret",
            )
            .await;
        }
        if let Some(p) = port("ARKA_LIVE_MYSQL") {
            let base = profile(ConnectionProfile::mysql, p, None, arka);
            check("MySQL", base.clone(), "arka-secret").await;
            check("MySQL TLS", base.with_tls(TlsMode::Require), "arka-secret").await;
        }
        if let Some(p) = port("ARKA_LIVE_POSTGRES") {
            let base = profile(ConnectionProfile::postgres, p, Some("shop"), arka);
            check("PostgreSQL", base, "arka-secret").await;
        }
        if let Some(p) = port("ARKA_LIVE_REDIS") {
            check(
                "Redis",
                profile(ConnectionProfile::redis, p, None, None),
                "arka-secret",
            )
            .await;
        }
        if let Some(p) = port("ARKA_LIVE_INFLUXDB") {
            check(
                "InfluxDB",
                profile(ConnectionProfile::influxdb, p, None, None),
                "arka-token",
            )
            .await;
        }
    });
}

/// `ARKA_LIVE_SSH=puerto,usuario,clave,passphrase,known_hosts,askpass` + `ARKA_LIVE_MARIADB`.
#[test]
#[ignore = "necesita sshd y un servidor real"]
fn f_01_6_connects_through_an_ssh_tunnel_with_a_passphrase() {
    let (Some(db), Ok(ssh)) = (port("ARKA_LIVE_MARIADB"), std::env::var("ARKA_LIVE_SSH")) else {
        return;
    };
    let parts: Vec<&str> = ssh.split(',').collect();
    let tunnel = SshTunnel::new(
        "127.0.0.1",
        parts[0].parse().expect("puerto ssh"),
        parts[1],
        SshAuth::KeyFile(parts[2].to_owned()),
    )
    .expect("túnel");
    let reader = router().with_tunnel_settings(TunnelSettings {
        known_hosts: Some(parts[4].into()),
        askpass: Some(parts[5].into()),
    });
    let profile =
        profile(ConnectionProfile::mariadb, db, None, Some("arka")).with_ssh(Some(tunnel));
    let secrets = ConnectionSecrets {
        ssh_passphrase: Some(parts[3].to_owned()),
        ..password("arka-secret")
    };

    runtime().block_on(async {
        let snapshot = reader
            .snapshot(&profile, &secrets)
            .await
            .expect("por túnel");
        println!("túnel SSH → MariaDB {}", snapshot.server_version());

        let wrong = ConnectionSecrets {
            ssh_passphrase: Some("mala".to_owned()),
            ..secrets
        };
        let error = reader
            .snapshot(&profile, &wrong)
            .await
            .expect_err("passphrase");
        assert_eq!(error.code(), "ssh.tunnel-failed");
    });
}
