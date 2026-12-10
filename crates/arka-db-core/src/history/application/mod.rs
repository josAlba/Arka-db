// SPDX-License-Identifier: GPL-3.0-or-later

mod audit_trail;
mod clear_history;
mod delete_saved;
mod dto;
#[cfg(test)]
pub(crate) mod fakes;
mod list_audit;
mod list_history;
mod list_saved;
mod ports;
mod save_query;

#[cfg(test)]
pub(crate) use audit_trail::test_support as audit_test_support;
pub use audit_trail::{AuditEvent, AuditTrail};
pub use clear_history::ClearHistoryHandler;
pub use delete_saved::DeleteSavedQueryHandler;
pub use dto::{audit_page_to_dto, audit_to_dto, history_page_to_dto, history_to_dto, saved_to_dto};
pub use list_audit::ListAuditHandler;
pub use list_history::ListHistoryHandler;
pub use list_saved::ListSavedQueriesHandler;
pub use ports::{
    AuditReader, AuditWriter, ConnectionHistoryPurger, HistoryReader, HistoryWriter,
    SavedQueryReader, SavedQueryWriter,
};
pub use save_query::SaveQueryHandler;
