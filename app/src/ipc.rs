// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use arka_db_contract::{DispatchRequest, ErrorDto, StreamEvent};
use arka_db_core::shared::{Ctx, DomainError};
use serde_json::Value;
use tauri::ipc::Channel;
use tauri::State;

use crate::events::ChannelSink;
use crate::state::AppState;

pub(crate) fn error_to_dto(error: DomainError) -> ErrorDto {
    let mut dto = ErrorDto::new(error.code(), error.message());
    dto.details = error.details().clone();
    dto
}

/// Despacha un mensaje CQRS sin streaming (comandos y consultas puntuales).
#[tauri::command]
pub async fn dispatch(
    state: State<'_, AppState>,
    request: DispatchRequest,
) -> Result<Value, ErrorDto> {
    let bus = Arc::clone(&state.bus);

    bus.dispatch_json(
        request.kind,
        &request.message_type,
        request.payload,
        Ctx::new(),
    )
    .await
    .map_err(error_to_dto)
}

/// Despacha un mensaje con canal de streaming y token de cancelación.
#[tauri::command]
pub async fn dispatch_stream(
    state: State<'_, AppState>,
    request_id: String,
    request: DispatchRequest,
    on_event: Channel<StreamEvent>,
) -> Result<Value, ErrorDto> {
    let bus = Arc::clone(&state.bus);
    let cancellations = state.cancellations.clone();
    let token = cancellations.register(&request_id);
    let ctx = Ctx::with_cancel_and_sink(token, ChannelSink::new(on_event));

    let result = bus
        .dispatch_json(request.kind, &request.message_type, request.payload, ctx)
        .await;

    cancellations.finish(&request_id);
    result.map_err(error_to_dto)
}

/// Cancela una petición de streaming en curso. Devuelve `false` si ya terminó.
#[tauri::command]
pub fn cancel(state: State<'_, AppState>, request_id: String) -> bool {
    state.cancellations.cancel(&request_id)
}
