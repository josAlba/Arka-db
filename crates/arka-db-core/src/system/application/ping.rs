// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use arka_db_contract::{Message, MessageKind, PingOutput, QueryMessage, CONTRACT_VERSION};
use serde::{Deserialize, Serialize};

use crate::shared::{AppResult, Clock, Ctx, Handler};

/// Tipo IPC de la consulta de vida del motor.
pub const PING_TYPE: &str = "system.ping";

/// Consulta de vida: no muta nada y devuelve la versión del motor y del contrato.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct PingQuery;

impl Message for PingQuery {
    const TYPE: &'static str = PING_TYPE;
    const KIND: MessageKind = MessageKind::Query;
    type Output = PingOutput;
}

impl QueryMessage for PingQuery {}

/// Handler de `system.ping`. La UI lo usa para confirmar que el IPC responde.
pub struct PingHandler {
    app: String,
    version: String,
    instance_id: String,
    implemented_engines: usize,
    clock: Arc<dyn Clock>,
}

impl PingHandler {
    pub fn new(
        app: impl Into<String>,
        version: impl Into<String>,
        instance_id: impl Into<String>,
        implemented_engines: usize,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            app: app.into(),
            version: version.into(),
            instance_id: instance_id.into(),
            implemented_engines,
            clock,
        }
    }
}

#[async_trait::async_trait]
impl Handler<PingQuery> for PingHandler {
    async fn handle(&self, _message: PingQuery, _ctx: &Ctx) -> AppResult<PingOutput> {
        Ok(PingOutput {
            app: self.app.clone(),
            version: self.version.clone(),
            contract: CONTRACT_VERSION.to_owned(),
            instance_id: self.instance_id.clone(),
            now_unix_ms: self.clock.now().as_unix_millis(),
            implemented_engines: self.implemented_engines,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::Timestamp;

    struct FixedClock;

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_unix_millis(42)
        }
    }

    #[test]
    fn f_00_xi_ping_reports_contract_instance_clock_and_engines() {
        let handler = PingHandler::new("Arka DB", "0.1.0", "instance-1", 0, Arc::new(FixedClock));

        let output = pollster::block_on(handler.handle(PingQuery, &Ctx::new()))
            .expect("la consulta de vida no falla");

        assert_eq!(output.app, "Arka DB");
        assert_eq!(output.version, "0.1.0");
        assert_eq!(output.contract, CONTRACT_VERSION);
        assert_eq!(output.instance_id, "instance-1");
        assert_eq!(output.now_unix_ms, 42);
        assert_eq!(output.implemented_engines, 0);
    }
}
