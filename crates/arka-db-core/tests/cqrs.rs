// SPDX-License-Identifier: GPL-3.0-or-later

//! Verifica las reglas CQRS bloqueantes:
//! - commands mutan y devuelven `()`/id;
//! - queries no mutan;
//! - un handler por mensaje;
//! - la clase del mensaje se valida en registro y en despacho.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use arka_db_contract::{CommandMessage, Message, MessageKind, QueryMessage};
use arka_db_core::shared::{AppResult, Bus, Ctx, Handler};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Deserialize, Serialize)]
struct Increment {
    amount: u32,
}

impl Message for Increment {
    const TYPE: &'static str = "test.increment";
    const KIND: MessageKind = MessageKind::Command;
    type Output = ();
}

impl CommandMessage for Increment {}

struct IncrementHandler {
    counter: Arc<AtomicU32>,
}

#[async_trait::async_trait]
impl Handler<Increment> for IncrementHandler {
    async fn handle(&self, message: Increment, _ctx: &Ctx) -> AppResult<()> {
        self.counter.fetch_add(message.amount, Ordering::SeqCst);
        Ok(())
    }
}

#[derive(Debug, Deserialize, Serialize)]
struct GetCount;

impl Message for GetCount {
    const TYPE: &'static str = "test.count";
    const KIND: MessageKind = MessageKind::Query;
    type Output = u32;
}

impl QueryMessage for GetCount {}

struct GetCountHandler {
    counter: Arc<AtomicU32>,
}

#[async_trait::async_trait]
impl Handler<GetCount> for GetCountHandler {
    async fn handle(&self, _message: GetCount, _ctx: &Ctx) -> AppResult<u32> {
        Ok(self.counter.load(Ordering::SeqCst))
    }
}

/// Mensaje mal clasificado a propósito: declara `Query` pero se registra como comando.
#[derive(Debug, Deserialize, Serialize)]
struct Mislabelled;

impl Message for Mislabelled {
    const TYPE: &'static str = "test.mislabelled";
    const KIND: MessageKind = MessageKind::Query;
    type Output = ();
}

impl CommandMessage for Mislabelled {}

struct MislabelledHandler;

#[async_trait::async_trait]
impl Handler<Mislabelled> for MislabelledHandler {
    async fn handle(&self, _message: Mislabelled, _ctx: &Ctx) -> AppResult<()> {
        Ok(())
    }
}

fn bus_with_counter() -> (Bus, Arc<AtomicU32>) {
    let counter = Arc::new(AtomicU32::new(0));
    let mut bus = Bus::new();

    bus.register_command::<Increment, _>(IncrementHandler {
        counter: Arc::clone(&counter),
    })
    .expect("comando válido");
    bus.register_query::<GetCount, _>(GetCountHandler {
        counter: Arc::clone(&counter),
    })
    .expect("consulta válida");

    (bus, counter)
}

#[test]
fn f_00_xi_commands_mutate_and_queries_only_read() {
    let (bus, counter) = bus_with_counter();
    let ctx = Ctx::new();

    let before = pollster::block_on(bus.dispatch_json(
        MessageKind::Query,
        "test.count",
        Value::Null,
        ctx.clone(),
    ))
    .expect("consulta válida");
    assert_eq!(before, json!(0));

    let command_result = pollster::block_on(bus.dispatch_json(
        MessageKind::Command,
        "test.increment",
        json!({ "amount": 2 }),
        ctx.clone(),
    ))
    .expect("comando válido");
    assert_eq!(command_result, Value::Null, "un comando devuelve ()");
    assert_eq!(counter.load(Ordering::SeqCst), 2);

    let after =
        pollster::block_on(bus.dispatch_json(MessageKind::Query, "test.count", Value::Null, ctx))
            .expect("consulta válida");
    assert_eq!(after, json!(2), "la consulta observa el cambio sin mutar");
    assert_eq!(counter.load(Ordering::SeqCst), 2, "la consulta no muta");
}

#[test]
fn f_00_xi_duplicate_handlers_are_rejected() {
    let (mut bus, _) = bus_with_counter();

    let error = bus
        .register_query::<GetCount, _>(GetCountHandler {
            counter: Arc::new(AtomicU32::new(0)),
        })
        .expect_err("un mensaje no puede tener dos handlers");

    assert_eq!(error.code(), "cqrs.duplicate-message");
}

#[test]
fn f_00_xi_kind_is_validated_at_registration_and_dispatch() {
    let mut bus = Bus::new();

    let registration = bus
        .register_command::<Mislabelled, _>(MislabelledHandler)
        .expect_err("la clase declarada debe coincidir con la del registro");
    assert_eq!(registration.code(), "cqrs.kind-mismatch");

    let (bus, _) = bus_with_counter();
    let dispatch = pollster::block_on(bus.dispatch_json(
        MessageKind::Command,
        "test.count",
        Value::Null,
        Ctx::new(),
    ))
    .expect_err("una query no se despacha como comando");
    assert_eq!(dispatch.code(), "cqrs.kind-mismatch");
}

#[test]
fn f_00_xi_unknown_messages_and_invalid_payloads_fail_with_stable_codes() {
    let (bus, _) = bus_with_counter();

    let unknown = pollster::block_on(bus.dispatch_json(
        MessageKind::Query,
        "test.missing",
        Value::Null,
        Ctx::new(),
    ))
    .expect_err("el mensaje no existe");
    assert_eq!(unknown.code(), "cqrs.unknown-message");

    let invalid = pollster::block_on(bus.dispatch_json(
        MessageKind::Command,
        "test.increment",
        json!({ "amount": "dos" }),
        Ctx::new(),
    ))
    .expect_err("el payload no cumple el esquema");
    assert_eq!(invalid.code(), "cqrs.invalid-payload");
}
