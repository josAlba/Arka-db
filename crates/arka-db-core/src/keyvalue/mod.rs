// SPDX-License-Identifier: GPL-3.0-or-later

//! Contexto `keyvalue`: keyspace, inspector de claves y consola Redis.
//!
//! El dominio es Rust puro (sin drivers, async, serde ni reloj). Los adaptadores de
//! `arka-db-engines` implementan los puertos y hablan con el servidor.

pub mod application;
pub mod domain;

pub use application::{
    key_to_dto, key_value_to_dto, page_to_dto, reply_to_dto, KeyValueReader, ReadRedisKeyHandler,
    RedisCommandExecutor, RunRedisCommandHandler, ScanRedisKeysHandler,
};
pub use domain::{
    KeyField, KeyKind, KeyPage, KeyScan, KeyScore, KeyValue, KeyValueEntry, RedisCommand, RedisKey,
    StreamEntry,
};
