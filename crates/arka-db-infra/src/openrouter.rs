// SPDX-License-Identifier: GPL-3.0-or-later

//! Proveedor OpenRouter (API compatible con Chat Completions).

use std::time::Duration;

use arka_db_core::assistant::application::{
    AiModel, AiProvider, ChatRole, Completion, CompletionRequest,
};
use arka_db_core::shared::{AppResult, DomainError};
use serde_json::{json, Value};

const BASE_URL: &str = "https://openrouter.ai/api/v1";
const TIMEOUT: Duration = Duration::from_secs(120);
const MAX_ANSWER_TOKENS: u32 = 4096;

pub struct OpenRouterProvider {
    base_url: String,
    client: reqwest::Client,
}

impl Default for OpenRouterProvider {
    fn default() -> Self {
        Self::with_base_url(BASE_URL)
    }
}

impl OpenRouterProvider {
    fn with_base_url(base_url: &str) -> Self {
        Self {
            base_url: base_url.to_owned(),
            client: reqwest::Client::new(),
        }
    }

    /// Envía con la clave y las cabeceras de atribución; traduce los errores HTTP.
    async fn send(&self, builder: reqwest::RequestBuilder, api_key: &str) -> AppResult<Value> {
        let response = builder
            .bearer_auth(api_key)
            .header("HTTP-Referer", "https://github.com/josAlba/Arka-db")
            .header("X-Title", "Arka DB")
            .timeout(TIMEOUT)
            .send()
            .await
            .map_err(transport)?;
        let status = response.status().as_u16();
        let body: Value = response.json().await.unwrap_or(Value::Null);
        let cause = body["error"]["message"].as_str();
        if (200..300).contains(&status) && cause.is_none() && !body.is_null() {
            return Ok(body);
        }
        let (code, message) = match status {
            401 | 403 => ("assistant.auth", "OpenRouter rechazó la clave de API"),
            402 | 429 => (
                "assistant.quota",
                "Sin saldo o límite de peticiones alcanzado",
            ),
            404 => ("assistant.model", "El modelo no está disponible"),
            _ => ("assistant.provider", "OpenRouter no pudo responder"),
        };
        let error = DomainError::new(code, message);
        Err(match cause {
            Some(cause) => error.with_detail("cause", cause),
            None => error.with_detail("cause", format!("HTTP {status}")),
        })
    }
}

fn transport(error: reqwest::Error) -> DomainError {
    let message = if error.is_timeout() {
        "OpenRouter tardó demasiado en responder"
    } else {
        "No se pudo conectar con OpenRouter"
    };
    DomainError::new("assistant.network", message)
        .with_detail("cause", error.without_url().to_string())
}

fn number(value: &Value) -> Option<u32> {
    value.as_u64().and_then(|value| u32::try_from(value).ok())
}

#[async_trait::async_trait]
impl AiProvider for OpenRouterProvider {
    async fn complete(&self, request: CompletionRequest, api_key: &str) -> AppResult<Completion> {
        let mut messages = vec![json!({ "role": "system", "content": request.system })];
        messages.extend(request.messages.iter().map(|message| {
            let role = match message.role {
                ChatRole::User => "user",
                ChatRole::Assistant => "assistant",
            };
            json!({ "role": role, "content": message.content })
        }));
        let builder = self
            .client
            .post(format!("{}/chat/completions", self.base_url))
            .json(&json!({
                "model": request.model,
                "messages": messages,
                "max_tokens": MAX_ANSWER_TOKENS,
            }));
        let body = self.send(builder, api_key).await?;
        let text = body["choices"][0]["message"]["content"]
            .as_str()
            .ok_or_else(|| DomainError::new("assistant.provider", "El modelo no devolvió texto"))?;
        Ok(Completion {
            text: text.to_owned(),
            prompt_tokens: number(&body["usage"]["prompt_tokens"]),
            completion_tokens: number(&body["usage"]["completion_tokens"]),
        })
    }

    async fn models(&self, api_key: &str) -> AppResult<Vec<AiModel>> {
        let builder = self.client.get(format!("{}/models", self.base_url));
        let body = self.send(builder, api_key).await?;
        let mut models: Vec<AiModel> = body["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|model| {
                let id = model["id"].as_str()?;
                Some(AiModel {
                    id: id.to_owned(),
                    name: model["name"].as_str().unwrap_or(id).to_owned(),
                    context_length: number(&model["context_length"]),
                })
            })
            .collect();
        models.sort_by_key(|model| model.name.to_lowercase());
        Ok(models)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    use arka_db_core::assistant::application::PromptMessage;

    use super::*;

    /// Servidor de una sola petición: devuelve `body` y entrega lo recibido.
    fn fake(
        status: &'static str,
        body: &'static str,
    ) -> (OpenRouterProvider, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("puerto");
        let url = format!("http://{}", listener.local_addr().expect("dirección"));
        let (send, receive) = mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("conexión");
            let mut data = Vec::new();
            let mut buffer = [0_u8; 4096];
            loop {
                let read = stream.read(&mut buffer).expect("leer");
                data.extend_from_slice(&buffer[..read]);
                let text = String::from_utf8_lossy(&data).to_lowercase();
                if let Some(end) = text.find("\r\n\r\n") {
                    let length = text
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|value| value.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if data.len() >= end + 4 + length || read == 0 {
                        break;
                    }
                }
            }
            send.send(String::from_utf8_lossy(&data).into_owned())
                .expect("enviar");
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .expect("responder");
        });
        (OpenRouterProvider::with_base_url(&url), receive)
    }

    fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(future)
    }

    fn request() -> CompletionRequest {
        CompletionRequest {
            model: "vendor/model".to_owned(),
            system: "sistema".to_owned(),
            messages: vec![PromptMessage {
                role: ChatRole::User,
                content: "hola".to_owned(),
            }],
        }
    }

    #[test]
    fn f_11_completes_with_the_key_the_system_prompt_and_the_usage() {
        let (provider, received) = fake(
            "200 OK",
            r#"{"choices":[{"message":{"content":"SELECT 1"}}],"usage":{"prompt_tokens":7,"completion_tokens":3}}"#,
        );

        let completion = block_on(provider.complete(request(), "clave")).expect("respuesta");

        assert_eq!(completion.text, "SELECT 1");
        assert_eq!(
            (completion.prompt_tokens, completion.completion_tokens),
            (Some(7), Some(3))
        );
        let sent = received.recv().expect("petición");
        assert!(sent.starts_with("POST /chat/completions"), "{sent}");
        assert!(sent.to_lowercase().contains("authorization: bearer clave"));
        assert!(sent.contains(r#""content":"sistema""#));
        assert!(sent.contains(r#""role":"system""#));
    }

    #[test]
    fn f_11_lists_models_with_their_context_window() {
        let (provider, received) = fake(
            "200 OK",
            r#"{"data":[{"id":"z/b","name":"Beta","context_length":8000},{"id":"a/a","name":"Alfa"}]}"#,
        );

        let models = block_on(provider.models("clave")).expect("modelos");

        assert_eq!(models[0].name, "Alfa");
        assert_eq!(models[0].context_length, None);
        assert_eq!(models[1].context_length, Some(8000));
        assert!(received
            .recv()
            .expect("petición")
            .starts_with("GET /models"));
    }

    #[test]
    fn f_11_explains_http_errors_without_echoing_the_key() {
        for (status, code) in [
            ("401 Unauthorized", "assistant.auth"),
            ("402 Payment Required", "assistant.quota"),
            ("429 Too Many Requests", "assistant.quota"),
            ("404 Not Found", "assistant.model"),
            ("500 Internal Server Error", "assistant.provider"),
        ] {
            let (provider, _received) = fake(status, r#"{"error":{"message":"detalle"}}"#);

            let error = block_on(provider.complete(request(), "clave-secreta")).expect_err(status);

            assert_eq!(error.code(), code);
            assert_eq!(
                error.details().get("cause").map(String::as_str),
                Some("detalle")
            );
            assert!(!format!("{error:?}").contains("clave-secreta"));
        }
    }
}
