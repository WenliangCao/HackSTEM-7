use serde_json::{Value, json};

use crate::ai::{AiConfig, AiPrompt, AiProtocol, AiProtocolKind};
use crate::error::ProviderError;
use crate::http::{HttpRequest, HttpResponse};

#[derive(Debug, Clone, Copy, Default)]
pub struct OpenAiResponsesProtocol;

impl AiProtocol for OpenAiResponsesProtocol {
    fn kind(&self) -> AiProtocolKind {
        AiProtocolKind::OpenAiResponses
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
        let url = if base_url.ends_with("/responses") {
            base_url.to_owned()
        } else {
            format!("{base_url}/responses")
        };
        let mut body = json!({
            "model": config.model,
            "instructions": prompt.system,
            "input": prompt.user,
            "max_output_tokens": prompt.max_tokens
        });
        if prompt.expect_json {
            body["text"] = json!({"format": {"type": "json_object"}});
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
        let text = body["output_text"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| {
                body["output"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .flat_map(|output| {
                        output["content"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(move |part| {
                                part["type"] == "output_text"
                                    || output["type"] == "message"
                                    || output["type"].is_null()
                            })
                            .filter_map(|part| part["text"].as_str())
                    })
                    .collect()
            });
        if text.trim().is_empty() {
            return Err(ProviderError::Parse(
                "responses payload contains no text".to_owned(),
            ));
        }
        Ok(text)
    }
}
