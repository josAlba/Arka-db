// SPDX-License-Identifier: GPL-3.0-or-later

mod assemble;
mod create;
mod create_sqlite;
mod dto;
#[cfg(test)]
pub(crate) mod fakes;
mod list;
mod manage;
mod repo;
mod session;
mod unlock;

pub use create::{CreateConnectionHandler, TestConnectionHandler, UpdateAppearanceHandler};
pub use create_sqlite::CreateSqliteConnectionHandler;
pub use list::ListConnectionsHandler;
pub use manage::{
    DeleteConnectionHandler, DuplicateConnectionHandler, ReadConnectionHandler,
    SetConnectionGroupHandler, SetFavoriteHandler, UpdateConnectionHandler,
};
pub use repo::{
    ConnectionReader, ConnectionRepository, ConnectionWriter, SecretReader, SecretStore,
    SecretWriter,
};
pub use session::SessionUnlocks;
pub use unlock::UnlockConnectionHandler;

pub use dto::{
    engine_to_dto, environment_from_dto, environment_to_dto, summary_to_dto, tls_to_dto,
};
