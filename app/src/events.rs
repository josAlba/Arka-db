// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use arka_db_contract::StreamEvent;
use arka_db_core::shared::EventSink;

/// Puente entre el canal de streaming de Tauri y el puerto [`EventSink`].
pub struct ChannelSink {
    channel: tauri::ipc::Channel<StreamEvent>,
}

impl ChannelSink {
    pub fn new(channel: tauri::ipc::Channel<StreamEvent>) -> Arc<ChannelSink> {
        Arc::new(Self { channel })
    }
}

impl EventSink for ChannelSink {
    fn emit(&self, event: StreamEvent) {
        // Si la ventana se cerró, no hay a quién entregar el evento; la ejecución sigue.
        let _ = self.channel.send(event);
    }
}
