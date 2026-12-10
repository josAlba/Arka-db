// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use arka_db_contract::{DispatchRequest, ErrorDto, StreamEvent};
use arka_db_core::shared::{CancellationRegistry, Ctx, DomainError};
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
///
/// El alta del token vive en `registration`: se retira al terminar y también si Tauri descarta
/// este futuro (ventana cerrada), así que no quedan tokens huérfanos (#50).
#[tauri::command]
pub async fn dispatch_stream(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    request_id: String,
    request: DispatchRequest,
    on_event: Channel<StreamEvent>,
) -> Result<Value, ErrorDto> {
    let bus = Arc::clone(&state.bus);
    let registration = state
        .cancellations
        .register(CancellationRegistry::scoped_id(window.label(), &request_id))
        .map_err(error_to_dto)?;
    let ctx = Ctx::with_cancel_and_sink(registration.token(), ChannelSink::new(on_event));

    let result = bus
        .dispatch_json(request.kind, &request.message_type, request.payload, ctx)
        .await;

    drop(registration);
    result.map_err(error_to_dto)
}

/// Cancela una petición de streaming en curso. Devuelve `false` si ya terminó.
#[tauri::command]
pub fn cancel(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    request_id: String,
) -> bool {
    state.cancellations.cancel(&CancellationRegistry::scoped_id(
        window.label(),
        &request_id,
    ))
}
