use serde_json::{Value, json};

use crate::ai::{AiConfig, AiPrompt, AiProtocol, AiProtocolKind};
use crate::error::ProviderError;
use crate::http::{HttpRequest, HttpResponse};

#[derive(Debug, Clone, Copy, Default)]
pub struct GeminiProtocol;

impl AiProtocol for GeminiProtocol {
    fn kind(&self) -> AiProtocolKind {
        AiProtocolKind::Gemini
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
        let url = if base_url.ends_with(":generateContent") {
            base_url.to_owned()
        } else if base_url.contains("/models/") {
            format!("{base_url}:generateContent")
        } else {
            let base_url = base_url.strip_suffix("/models").unwrap_or(base_url);
            let version = if base_url
                .split_once("://")
                .is_some_and(|(_, host)| !host.contains('/'))
            {
                "/v1beta"
            } else {
                ""
            };
            let model = config
                .model
                .strip_prefix("models/")
                .unwrap_or(&config.model);
            format!("{base_url}{version}/models/{model}:generateContent")
        };
        let mut body = json!({
            "systemInstruction": {"parts": [{"text": prompt.system}]},
            "contents": [{"role": "user", "parts": [{"text": prompt.user}]}],
            "generationConfig": {"maxOutputTokens": prompt.max_tokens}
        });
        if prompt.expect_json {
            body["generationConfig"]["responseMimeType"] = json!("application/json");
        }
        Ok(HttpRequest::post_json(url, body.to_string().into_bytes())
            .with_header("x-goog-api-key", &config.api_key))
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
        let text: String = body["candidates"][0]["content"]["parts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|part| part["text"].as_str())
            .collect();
        if text.trim().is_empty() {
            return Err(ProviderError::Parse(
                "gemini response contains no text".to_owned(),
            ));
        }
        Ok(text)
    }
}
