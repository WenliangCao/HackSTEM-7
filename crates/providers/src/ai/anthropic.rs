use serde_json::{Value, json};

use crate::ai::{AiConfig, AiPrompt, AiProtocol, AiProtocolKind};
use crate::error::ProviderError;
use crate::http::{HttpRequest, HttpResponse};

#[derive(Debug, Clone, Copy, Default)]
pub struct AnthropicProtocol;

impl AiProtocol for AnthropicProtocol {
    fn kind(&self) -> AiProtocolKind {
        AiProtocolKind::Anthropic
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
        let url = if base_url.ends_with("/messages") {
            base_url.to_owned()
        } else if base_url
            .split_once("://")
            .is_some_and(|(_, host)| !host.contains('/'))
        {
            format!("{base_url}/v1/messages")
        } else {
            format!("{base_url}/messages")
        };
        let body = json!({
            "model": config.model,
            "max_tokens": prompt.max_tokens,
            "system": prompt.system,
            "messages": [{"role": "user", "content": prompt.user}]
        });
        Ok(HttpRequest::post_json(url, body.to_string().into_bytes())
            .with_header("x-api-key", &config.api_key)
            .with_header("anthropic-version", "2023-06-01"))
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
        let text: String = body["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|part| part["type"] == "text")
            .filter_map(|part| part["text"].as_str())
            .collect();
        if text.trim().is_empty() {
            return Err(ProviderError::Parse(
                "anthropic response contains no text".to_owned(),
            ));
        }
        Ok(text)
    }
}
