// SPDX-License-Identifier: GPL-3.0-or-later

//! Contrato de seguridad compartido por los adaptadores de keyspace/consola.
//!
//! Estos casos no necesitan un servidor: comprueban que el adaptador rechaza motores sin
//! soporte, conexiones bloqueadas, comandos prohibidos y destructivos sin confirmación antes
//! de abrir una conexión. Cualquier motor futuro de `KeyValueReader` debe pasarlos.

use std::sync::Arc;

use arka_db_core::connections::{
    ConnectionId, ConnectionName, ConnectionProfile, ConnectionSecrets, Environment,
    ReadOnlyPolicy, ServerTarget, TlsMode,
};
use arka_db_core::keyvalue::application::{KeyValueReader, RedisCommandExecutor};
use arka_db_core::keyvalue::domain::{KeyScan, RedisCommand};
use arka_db_core::shared::{CancelToken, Ctx};
use arka_db_engines::KeyValueRouter;

fn postgres() -> ConnectionProfile {
    let target = ServerTarget::new("127.0.0.1", 5432, None, None).expect("destino");
    ConnectionProfile::postgres(
        ConnectionId::new("conn-1").expect("id"),
        ConnectionName::new("Tienda").expect("nombre"),
        target,
        Environment::Dev,
    )
    .expect("perfil")
}

fn redis(environment: Environment) -> ConnectionProfile {
    let target = ServerTarget::new("127.0.0.1", 6379, None, None).expect("destino");
    ConnectionProfile::redis(
        ConnectionId::new("conn-1").expect("id"),
        ConnectionName::new("Cache").expect("nombre"),
        target,
        environment,
    )
    .expect("perfil")
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime")
}

#[test]
fn f_10_1_engines_without_a_keyspace_adapter_report_a_stable_code() {
    runtime().block_on(async {
        let error = KeyValueRouter::new()
            .scan(
                &postgres(),
                &ConnectionSecrets::default(),
                &KeyScan::new(0, None, 100),
                &Ctx::new(),
            )
            .await
            .expect_err("PostgreSQL no es Redis");

        assert_eq!(error.code(), "redis.engine-unsupported");
        assert_eq!(
            error.details().get("engine").map(String::as_str),
            Some("PostgreSQL")
        );
    });
}

#[test]
fn f_10_3_locked_profiles_block_writes_before_connecting() {
    runtime().block_on(async {
        let profile = redis(Environment::Prod).with_read_only(ReadOnlyPolicy::Locked);
        let command = RedisCommand::parse("SET k v").expect("comando");

        let error = KeyValueRouter::new()
            .run(
                &profile,
                &ConnectionSecrets::default(),
                &command,
                false,
                &Ctx::new(),
            )
            .await
            .expect_err("bloqueado");

        assert_eq!(error.code(), "redis.read-only");
    });
}

#[test]
fn f_10_3_forbidden_commands_are_rejected_before_connecting() {
    runtime().block_on(async {
        let command = RedisCommand::parse("EVAL 'return 1' 0").expect("comando");

        let error = KeyValueRouter::new()
            .run(
                &redis(Environment::Dev),
                &ConnectionSecrets::default(),
                &command,
                false,
                &Ctx::new(),
            )
            .await
            .expect_err("scripting prohibido");

        assert_eq!(error.code(), "redis.command-not-allowed");
    });
}

#[test]
fn f_10_3_destructive_commands_require_confirmation_before_connecting() {
    runtime().block_on(async {
        let command = RedisCommand::parse("FLUSHALL").expect("comando");

        let error = KeyValueRouter::new()
            .run(
                &redis(Environment::Dev),
                &ConnectionSecrets::default(),
                &command,
                false,
                &Ctx::new(),
            )
            .await
            .expect_err("sin confirmación");

        assert_eq!(error.code(), "redis.confirmation-required");
    });
}

#[test]
fn f_10_1_cancelled_reads_fail_with_a_stable_code_before_connecting() {
    runtime().block_on(async {
        let cancel = CancelToken::new();
        cancel.cancel();

        let error = KeyValueRouter::new()
            .scan(
                &redis(Environment::Dev),
                &ConnectionSecrets::default(),
                &KeyScan::new(0, None, 100),
                &Ctx::with_cancel(cancel),
            )
            .await
            .expect_err("cancelado");

        assert_eq!(error.code(), "redis.cancelled");
    });
}

#[test]
fn f_10_6_ssh_with_verify_full_is_rejected_before_opening_the_tunnel() {
    runtime().block_on(async {
        let ssh = arka_db_core::connections::SshTunnel::new(
            "bastion.internal",
            22,
            "arka",
            arka_db_core::connections::SshAuth::Agent,
        )
        .expect("ssh");
        let profile = redis(Environment::Dev)
            .with_ssh(Some(ssh))
            .with_tls(TlsMode::VerifyFull);

        let error = KeyValueRouter::new()
            .scan(
                &profile,
                &ConnectionSecrets::default(),
                &KeyScan::new(0, None, 100),
                &Ctx::new(),
            )
            .await
            .expect_err("verify-full con SSH");

        assert_eq!(error.code(), "ssh.tls-verify-unsupported");
    });
}

#[test]
fn f_10_1_the_router_can_be_used_as_both_read_and_console_ports() {
    // Garantiza que el composition root puede inyectar un único Arc en los dos puertos.
    let router = Arc::new(KeyValueRouter::new());
    let reader: Arc<dyn KeyValueReader> = router.clone();
    let console: Arc<dyn RedisCommandExecutor> = router;
    drop((reader, console));
}
