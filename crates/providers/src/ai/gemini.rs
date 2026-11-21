use serde_json::{Value, json};

use crate::ai::{
    AgentMessage, AgentTurnRequest, AgentTurnResponse, AiConfig, AiPrompt, AiProtocol,
    AiProtocolKind, TokenUsage, ToolCall,
    tools::{optional_text, token_count},
};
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

    fn build_tool_request(
        &self,
        config: &AiConfig,
        turn: &AgentTurnRequest,
    ) -> Result<HttpRequest, ProviderError> {
        let base_url = config.base_url.trim_end_matches('/');
        validate_config(config, base_url)?;
        let url = endpoint(base_url, &config.model);
        let mut contents = Vec::new();
        let mut index = 0;
        while index < turn.messages.len() {
            match &turn.messages[index] {
                AgentMessage::User { content } => {
                    contents.push(json!({"role": "user", "parts": [{"text": content}]}));
                    index += 1;
                }
                AgentMessage::Assistant { text, tool_calls } => {
                    let mut parts = Vec::new();
                    if let Some(text) = text.as_deref().filter(|text| !text.is_empty()) {
                        parts.push(json!({"text": text}));
                    }
                    parts.extend(tool_calls.iter().map(|call| {
                        json!({
                            "functionCall": {"name": call.name, "args": call.arguments}
                        })
                    }));
                    contents.push(json!({"role": "model", "parts": parts}));
                    index += 1;
                }
                AgentMessage::ToolResult { .. } => {
                    let mut parts = Vec::new();
                    while let Some(AgentMessage::ToolResult { name, content, .. }) =
                        turn.messages.get(index)
                    {
                        let result =
                            serde_json::from_str(content).unwrap_or_else(|_| json!(content));
                        parts.push(json!({
                            "functionResponse": {
                                "name": name,
                                "response": {"result": result}
                            }
                        }));
                        index += 1;
                    }
                    contents.push(json!({"role": "user", "parts": parts}));
                }
            }
        }
        let mut body = json!({
            "systemInstruction": {"parts": [{"text": turn.system}]},
            "contents": contents,
            "generationConfig": {"maxOutputTokens": turn.max_tokens}
        });
        if !turn.tools.is_empty() {
            body["tools"] = json!([{
                "functionDeclarations": turn.tools.iter().map(|tool| json!({
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.parameters
                })).collect::<Vec<_>>()
            }]);
        }
        Ok(HttpRequest::post_json(url, body.to_string().into_bytes())
            .with_header("x-goog-api-key", &config.api_key))
    }

    fn parse_tool_response(
        &self,
        response: &HttpResponse,
    ) -> Result<AgentTurnResponse, ProviderError> {
        if !response.is_success() {
            return Err(ProviderError::HttpStatus {
                status: response.status,
                body: response.body_text(),
            });
        }
        let body: Value = serde_json::from_slice(&response.body)
            .map_err(|error| ProviderError::Parse(error.to_string()))?;
        let mut text = String::new();
        let mut tool_calls = Vec::new();
        if let Some(parts) = body["candidates"][0]["content"]["parts"].as_array() {
            for part in parts {
                if let Some(part_text) = part["text"].as_str() {
                    text.push_str(part_text);
                }
                if let Some(function_call) = part.get("functionCall") {
                    let name = required_string(&function_call["name"], "tool name")?;
                    let arguments = function_call
                        .get("args")
                        .cloned()
                        .unwrap_or_else(|| json!({}));
                    let id = format!("gemini_call_{}", tool_calls.len());
                    tool_calls.push(ToolCall {
                        id,
                        name,
                        arguments,
                    });
                }
            }
        }
        let text = optional_text(text);
        if text.is_none() && tool_calls.is_empty() {
            return Err(ProviderError::Parse(
                "gemini response contains neither text nor tool calls".to_owned(),
            ));
        }
        let usage = &body["usageMetadata"];
        let usage = match (
            token_count(&usage["promptTokenCount"]),
            token_count(&usage["candidatesTokenCount"]),
        ) {
            (Some(input_tokens), Some(output_tokens)) => {
                let total_tokens = token_count(&usage["totalTokenCount"])
                    .or_else(|| input_tokens.checked_add(output_tokens));
                total_tokens.map(|total_tokens| TokenUsage {
                    input_tokens,
                    output_tokens,
                    total_tokens,
                })
            }
            _ => None,
        };
        Ok(AgentTurnResponse {
            text,
            tool_calls,
            usage,
        })
    }
}

fn endpoint(base_url: &str, model: &str) -> String {
    if base_url.ends_with(":generateContent") {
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
        let model = model.strip_prefix("models/").unwrap_or(model);
        format!("{base_url}{version}/models/{model}:generateContent")
    }
}

fn validate_config(config: &AiConfig, base_url: &str) -> Result<(), ProviderError> {
    for (name, value) in [
        ("base_url", base_url),
        ("api_key", config.api_key.as_str()),
        ("model", config.model.as_str()),
    ] {
        if value.trim().is_empty() {
            return Err(ProviderError::Config(format!("{name} must not be empty")));
        }
    }
    Ok(())
}

fn required_string(value: &Value, field: &str) -> Result<String, ProviderError> {
    value
        .as_str()
        .filter(|value| !value.trim().is_empty())
        .map(str::to_owned)
        .ok_or_else(|| ProviderError::Parse(format!("missing or empty {field}")))
}
