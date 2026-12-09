// SPDX-License-Identifier: GPL-3.0-or-later

mod apply_changes;
mod dto;
mod ports;
mod read_page;

pub use apply_changes::ApplyDataChangesHandler;
pub use dto::{apply_result_to_dto, cell_from_dto, change_from_dto, page_to_dto};
pub use ports::{DataReader, DataWriter};
pub use read_page::ReadDataPageHandler;
