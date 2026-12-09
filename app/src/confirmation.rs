// SPDX-License-Identifier: GPL-3.0-or-later

//! Firma HMAC-SHA256 de tokens de confirmación de SQL destructivo (F-07.8).
//!
//! El token incluye la caducidad en claro y una firma sobre `conexión + caducidad + SQL exacto`.
//! No contiene el SQL ni secretos y no se puede reutilizar para otra conexión o sentencia.

use std::sync::Arc;

use arka_db_core::connections::application::ConnectionReader as ConnectionsReader;
use arka_db_core::connections::domain::{ConnectionId, ConnectionProfile};
use arka_db_core::query::{ConfirmationSigner, ConnectionReader};
use arka_db_core::shared::{AppResult, Clock, DomainError};
use hmac::{Hmac, Mac};
use sha2::Sha256;

const TOKEN_VERSION: &str = "v1";
const MAC_BYTES: usize = 32;

/// Firmante con clave aleatoria de 32 bytes generada al arrancar.
///
/// La clave vive solo en memoria: reiniciar la app invalida los tokens pendientes.
pub struct HmacConfirmationSigner {
    key: [u8; MAC_BYTES],
    clock: Arc<dyn Clock>,
}

impl HmacConfirmationSigner {
    pub fn new(clock: Arc<dyn Clock>) -> AppResult<Self> {
        let mut key = [0u8; MAC_BYTES];
        getrandom::fill(&mut key).map_err(|error| {
            DomainError::new(
                "query.confirmation-key",
                "No se pudo generar la clave de confirmación",
            )
            .with_detail("cause", error.to_string())
        })?;
        Ok(Self { key, clock })
    }

    #[cfg(test)]
    fn with_key(clock: Arc<dyn Clock>, key: [u8; MAC_BYTES]) -> Self {
        Self { key, clock }
    }

    fn mac(&self, payload: &[u8]) -> AppResult<Hmac<Sha256>> {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.key).map_err(|error| {
            DomainError::new(
                "query.confirmation-key",
                "La clave de confirmación no es válida",
            )
            .with_detail("cause", error.to_string())
        })?;
        mac.update(payload);
        Ok(mac)
    }
}

impl ConfirmationSigner for HmacConfirmationSigner {
    fn issue(&self, connection: &str, sql: &str, expires_ms: u64) -> AppResult<String> {
        let now = self.clock.now().as_unix_millis();
        let expiry = now.saturating_add(i64::try_from(expires_ms).unwrap_or(i64::MAX));
        let payload = payload(connection, expiry, sql);
        let signature = self.mac(&payload)?.finalize().into_bytes();
        Ok(format!("{TOKEN_VERSION}.{expiry}.{}", to_hex(&signature)))
    }

    fn verify(&self, token: &str, connection: &str, sql: &str) -> AppResult<bool> {
        let mut parts = token.split('.');
        let (Some(version), Some(expiry), Some(signature), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Ok(false);
        };
        if version != TOKEN_VERSION {
            return Ok(false);
        }
        let Ok(expiry) = expiry.parse::<i64>() else {
            return Ok(false);
        };
        if expiry < self.clock.now().as_unix_millis() {
            return Ok(false);
        }
        let Some(signature) = from_hex(signature) else {
            return Ok(false);
        };

        let payload = payload(connection, expiry, sql);
        // `verify_slice` compara en tiempo constante y falla si la longitud no coincide.
        Ok(self.mac(&payload)?.verify_slice(&signature).is_ok())
    }
}

/// Serialización sin ambigüedad: cada campo lleva su longitud en bytes.
fn payload(connection: &str, expiry: i64, sql: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(connection.len() + sql.len() + 32);
    push_field(&mut bytes, connection.as_bytes());
    push_field(&mut bytes, expiry.to_string().as_bytes());
    push_field(&mut bytes, sql.as_bytes());
    bytes
}

fn push_field(output: &mut Vec<u8>, field: &[u8]) {
    output.extend_from_slice(&(field.len() as u64).to_be_bytes());
    output.extend_from_slice(field);
}

fn to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;

    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(output, "{byte:02x}");
    }
    output
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    text.as_bytes()
        .chunks(2)
        .map(|pair| {
            let [high, low] = pair else {
                return None;
            };
            Some((hex_value(*high)? << 4) | hex_value(*low)?)
        })
        .collect()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Adaptador mínimo del lector de perfiles para las queries del contexto `query`.
pub struct RepositoryConnectionReader {
    repository: Arc<dyn ConnectionsReader>,
}

impl RepositoryConnectionReader {
    pub fn new(repository: Arc<dyn ConnectionsReader>) -> Self {
        Self { repository }
    }
}

impl ConnectionReader for RepositoryConnectionReader {
    fn find(&self, id: &ConnectionId) -> AppResult<Option<ConnectionProfile>> {
        self.repository.find(id)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicI64, Ordering};

    use arka_db_core::shared::Timestamp;

    use super::*;

    struct MovingClock(AtomicI64);

    impl MovingClock {
        fn at(millis: i64) -> Self {
            Self(AtomicI64::new(millis))
        }

        fn advance(&self, millis: i64) {
            self.0.fetch_add(millis, Ordering::SeqCst);
        }
    }

    impl Clock for MovingClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_unix_millis(self.0.load(Ordering::SeqCst))
        }
    }

    fn signer(millis: i64) -> (HmacConfirmationSigner, Arc<MovingClock>) {
        let clock = Arc::new(MovingClock::at(millis));
        let signer = HmacConfirmationSigner::with_key(clock.clone(), [7u8; MAC_BYTES]);
        (signer, clock)
    }

    #[test]
    fn f_07_8_issued_token_verifies_only_for_the_same_connection_and_sql() {
        let (signer, _clock) = signer(1_000);
        let sql = "DROP TABLE customers";
        let token = signer.issue("conn-1", sql, 300_000).expect("token");

        assert!(!token.contains("DROP"), "el token no contiene el SQL");
        assert!(signer.verify(&token, "conn-1", sql).expect("verify"));
        assert!(!signer.verify(&token, "conn-2", sql).expect("otra conexión"));
        assert!(!signer
            .verify(&token, "conn-1", "DROP TABLE orders")
            .expect("otro SQL"));
        assert!(!signer
            .verify(&token, "conn-1", "DROP TABLE customers ")
            .expect("otro SQL"));
    }

    #[test]
    fn f_07_8_expired_and_malformed_tokens_are_rejected_without_panicking() {
        let (signer, clock) = signer(1_000);
        let token = signer
            .issue("conn-1", "DROP TABLE customers", 5_000)
            .expect("token");

        clock.advance(5_000);
        assert!(
            signer
                .verify(&token, "conn-1", "DROP TABLE customers")
                .expect("límite"),
            "en el instante exacto de caducidad todavía vale"
        );

        clock.advance(1);
        assert!(
            !signer
                .verify(&token, "conn-1", "DROP TABLE customers")
                .expect("caducado"),
            "un token caducado no vale"
        );

        for malformed in [
            "",
            "v1",
            "v1.123",
            "v2.9999999999999.00",
            "v1.no-numero.00",
            "v1.9999999999999.zz",
            "v1.9999999999999.0000.extra",
        ] {
            assert!(
                !signer
                    .verify(malformed, "conn-1", "DROP TABLE customers")
                    .expect("malformado"),
                "token malformado: {malformed:?}"
            );
        }
    }

    #[test]
    fn f_07_8_tokens_are_not_transferable_between_keys() {
        let clock = Arc::new(MovingClock::at(1_000));
        let first = HmacConfirmationSigner::with_key(clock.clone(), [1u8; MAC_BYTES]);
        let second = HmacConfirmationSigner::with_key(clock, [2u8; MAC_BYTES]);
        let token = first
            .issue("conn-1", "DROP TABLE customers", 300_000)
            .expect("token");

        assert!(!second
            .verify(&token, "conn-1", "DROP TABLE customers")
            .expect("otra clave"));
    }
}
