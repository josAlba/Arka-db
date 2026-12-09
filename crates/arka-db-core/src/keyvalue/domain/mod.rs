// SPDX-License-Identifier: GPL-3.0-or-later

//! Modelo del keyspace Redis.

mod command;
mod key;
mod scan;
mod value;

pub use command::RedisCommand;
pub use key::{validate_key_name, KeyKind, RedisKey};
pub use scan::{KeyPage, KeyScan};
pub use value::{KeyField, KeyScore, KeyValue, KeyValueEntry, StreamEntry};
