use serde_json::{Value, json};

use crate::ai::{AiConfig, AiPrompt, AiProtocol, AiProtocolKind};
use crate::error::ProviderError;
use crate::http::{HttpRequest, HttpResponse};

#[derive(Debug, Clone, Copy, Default)]
pub struct OpenAiChatProtocol;

impl AiProtocol for OpenAiChatProtocol {
    fn kind(&self) -> AiProtocolKind {
        AiProtocolKind::OpenAiChat
    }

    fn build_request(
        &self,
        config: &AiConfig,
        prompt: &AiPrompt,
    ) -> Result<HttpRequest, ProviderError> {
        let base_url = config.base_url.trim_end_matches('/');
        for (name, value) in [
            ("base_url", base_url),
            ("api_key", config.api_key.as_str()),
            ("model", config.model.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(ProviderError::Config(format!("{name} must not be empty")));
            }
        }
        let url = if base_url.ends_with("/chat/completions") {
            base_url.to_owned()
        } else {
            format!("{base_url}/chat/completions")
        };
        let mut body = json!({
            "model": config.model,
            "messages": [
                {"role": "system", "content": prompt.system},
                {"role": "user", "content": prompt.user}
            ],
            "max_tokens": prompt.max_tokens
        });
        if prompt.expect_json {
            body["response_format"] = json!({"type": "json_object"});
        }
        Ok(HttpRequest::post_json(url, body.to_string().into_bytes())
            .with_header("Authorization", format!("Bearer {}", config.api_key)))
    }

    fn parse_response(&self, response: &HttpResponse) -> Result<String, ProviderError> {
        if !response.is_success() {
            return Err(ProviderError::HttpStatus {
                status: response.status,
                body: response.body_text(),
            });
        }
        let body: Value = serde_json::from_slice(&response.body)
            .map_err(|error| ProviderError::Parse(error.to_string()))?;
        let text = match &body["choices"][0]["message"]["content"] {
            Value::String(text) => text.clone(),
            Value::Array(parts) => parts
                .iter()
                .filter_map(|part| part["text"].as_str())
                .collect(),
            _ => String::new(),
        };
        if text.trim().is_empty() {
            return Err(ProviderError::Parse(
                "chat response contains no text".to_owned(),
            ));
        }
        Ok(text)
    }
}
