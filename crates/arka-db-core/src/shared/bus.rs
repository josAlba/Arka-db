// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use arka_db_contract::{CommandMessage, Message, MessageKind, QueryMessage};
use serde_json::Value;

use crate::shared::{AppResult, Ctx, DomainError};

/// Un handler por mensaje. La firma recibe `&Ctx` para cancelar y emitir streaming.
#[async_trait::async_trait]
pub trait Handler<M: Message>: Send + Sync {
    async fn handle(&self, message: M, ctx: &Ctx) -> AppResult<M::Output>;
}

type BoxFuture = Pin<Box<dyn Future<Output = AppResult<Value>> + Send>>;
type Invoke = Arc<dyn Fn(Value, Ctx) -> BoxFuture + Send + Sync>;

struct Route {
    kind: MessageKind,
    invoke: Invoke,
}

/// Bus CQRS en proceso. Es la única entrada desde el IPC.
///
/// `register_command` y `register_query` impiden registrar un mensaje con la clase equivocada;
/// `dispatch_json` vuelve a validarlo en tiempo de ejecución.
#[derive(Default)]
pub struct Bus {
    routes: HashMap<&'static str, Route>,
}

impl Bus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_command<M, H>(&mut self, handler: H) -> AppResult<()>
    where
        M: CommandMessage,
        H: Handler<M> + 'static,
    {
        self.insert_route::<M, H>(handler, MessageKind::Command)
    }

    pub fn register_query<M, H>(&mut self, handler: H) -> AppResult<()>
    where
        M: QueryMessage,
        H: Handler<M> + 'static,
    {
        self.insert_route::<M, H>(handler, MessageKind::Query)
    }

    pub fn contains(&self, message_type: &str) -> bool {
        self.routes.contains_key(message_type)
    }

    pub fn message_types(&self) -> Vec<&'static str> {
        let mut types: Vec<&'static str> = self.routes.keys().copied().collect();
        types.sort_unstable();
        types
    }

    pub fn len(&self) -> usize {
        self.routes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.routes.is_empty()
    }

    pub async fn dispatch_json(
        &self,
        kind: MessageKind,
        message_type: &str,
        payload: Value,
        ctx: Ctx,
    ) -> AppResult<Value> {
        let route = self.routes.get(message_type).ok_or_else(|| {
            DomainError::new(
                "cqrs.unknown-message",
                "El mensaje no está registrado en el bus",
            )
            .with_detail("type", message_type)
        })?;

        if route.kind != kind {
            return Err(DomainError::new(
                "cqrs.kind-mismatch",
                "La clase del mensaje no coincide con la registrada",
            )
            .with_detail("type", message_type)
            .with_detail("expected", route.kind.as_str())
            .with_detail("received", kind.as_str()));
        }

        (route.invoke)(payload, ctx).await
    }

    fn insert_route<M, H>(&mut self, handler: H, expected: MessageKind) -> AppResult<()>
    where
        M: Message,
        H: Handler<M> + 'static,
    {
        if M::KIND != expected {
            return Err(DomainError::new(
                "cqrs.kind-mismatch",
                "El mensaje declara una clase CQRS distinta de la del registro",
            )
            .with_detail("type", M::TYPE)
            .with_detail("expected", expected.as_str())
            .with_detail("declared", M::KIND.as_str()));
        }

        if self.routes.contains_key(M::TYPE) {
            return Err(DomainError::new(
                "cqrs.duplicate-message",
                "Solo puede existir un handler por mensaje",
            )
            .with_detail("type", M::TYPE));
        }

        let handler = Arc::new(handler);
        let invoke: Invoke = Arc::new(move |payload: Value, ctx: Ctx| -> BoxFuture {
            let handler = Arc::clone(&handler);
            Box::pin(async move {
                let message: M = serde_json::from_value(payload).map_err(|error| {
                    DomainError::new(
                        "cqrs.invalid-payload",
                        "El payload no corresponde al mensaje",
                    )
                    .with_detail("type", M::TYPE)
                    .with_detail("cause", error.to_string())
                })?;

                let output = handler.handle(message, &ctx).await?;

                serde_json::to_value(output).map_err(|error| {
                    DomainError::new(
                        "cqrs.serialization-failed",
                        "No se pudo serializar la respuesta",
                    )
                    .with_detail("type", M::TYPE)
                    .with_detail("cause", error.to_string())
                })
            })
        });

        self.routes.insert(
            M::TYPE,
            Route {
                kind: M::KIND,
                invoke,
            },
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Este test solo comprueba la API pública del bus; el comportamiento CQRS completo
    // vive en `tests/cqrs.rs`.
    #[test]
    fn f_00_xi_empty_bus_has_no_routes() {
        let bus = Bus::new();
        assert!(bus.is_empty());
        assert_eq!(bus.len(), 0);
        assert!(bus.message_types().is_empty());
    }
}
