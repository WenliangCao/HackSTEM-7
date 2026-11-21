use serde_json::{Value, json};

use crate::ai::{
    AgentMessage, AgentTurnRequest, AgentTurnResponse, AiConfig, AiPrompt, AiProtocol,
    AiProtocolKind, TokenUsage, ToolCall,
    tools::{optional_text, token_count},
};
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

    fn build_tool_request(
        &self,
        config: &AiConfig,
        turn: &AgentTurnRequest,
    ) -> Result<HttpRequest, ProviderError> {
        let base_url = config.base_url.trim_end_matches('/');
        validate_config(config, base_url)?;
        let url = endpoint(base_url);
        let mut messages = Vec::new();
        let mut index = 0;
        while index < turn.messages.len() {
            match &turn.messages[index] {
                AgentMessage::User { content } => {
                    messages.push(json!({"role": "user", "content": content}));
                    index += 1;
                }
                AgentMessage::Assistant { text, tool_calls } => {
                    let mut content = Vec::new();
                    if let Some(text) = text.as_deref().filter(|text| !text.is_empty()) {
                        content.push(json!({"type": "text", "text": text}));
                    }
                    content.extend(tool_calls.iter().map(|call| {
                        json!({
                            "type": "tool_use",
                            "id": call.id,
                            "name": call.name,
                            "input": call.arguments
                        })
                    }));
                    messages.push(json!({"role": "assistant", "content": content}));
                    index += 1;
                }
                AgentMessage::ToolResult { .. } => {
                    let mut content = Vec::new();
                    while let Some(AgentMessage::ToolResult {
                        tool_call_id,
                        content: result,
                        ..
                    }) = turn.messages.get(index)
                    {
                        content.push(json!({
                            "type": "tool_result",
                            "tool_use_id": tool_call_id,
                            "content": result
                        }));
                        index += 1;
                    }
                    messages.push(json!({"role": "user", "content": content}));
                }
            }
        }
        let mut body = json!({
            "model": config.model,
            "max_tokens": turn.max_tokens,
            "system": turn.system,
            "messages": messages
        });
        if !turn.tools.is_empty() {
            body["tools"] = Value::Array(
                turn.tools
                    .iter()
                    .map(|tool| {
                        json!({
                            "name": tool.name,
                            "description": tool.description,
                            "input_schema": tool.parameters
                        })
                    })
                    .collect(),
            );
        }
        Ok(HttpRequest::post_json(url, body.to_string().into_bytes())
            .with_header("x-api-key", &config.api_key)
            .with_header("anthropic-version", "2023-06-01"))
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
        if let Some(blocks) = body["content"].as_array() {
            for block in blocks {
                match block["type"].as_str() {
                    Some("text") => {
                        if let Some(block_text) = block["text"].as_str() {
                            text.push_str(block_text);
                        }
                    }
                    Some("tool_use") => {
                        let id = required_string(&block["id"], "tool call id")?;
                        let name = required_string(&block["name"], "tool name")?;
                        let arguments = block.get("input").cloned().ok_or_else(|| {
                            ProviderError::Parse("missing tool arguments".to_owned())
                        })?;
                        tool_calls.push(ToolCall {
                            id,
                            name,
                            arguments,
                        });
                    }
                    _ => {}
                }
            }
        }
        let text = optional_text(text);
        if text.is_none() && tool_calls.is_empty() {
            return Err(ProviderError::Parse(
                "anthropic response contains neither text nor tool calls".to_owned(),
            ));
        }
        let usage = &body["usage"];
        let usage = match (
            token_count(&usage["input_tokens"]),
            token_count(&usage["output_tokens"]),
        ) {
            (Some(input_tokens), Some(output_tokens)) => Some(TokenUsage {
                input_tokens,
                output_tokens,
                total_tokens: input_tokens.checked_add(output_tokens).ok_or_else(|| {
                    ProviderError::Parse("token usage total exceeds u32".to_owned())
                })?,
            }),
            _ => None,
        };
        Ok(AgentTurnResponse {
            text,
            tool_calls,
            usage,
        })
    }
}

fn endpoint(base_url: &str) -> String {
    if base_url.ends_with("/messages") {
        base_url.to_owned()
    } else if base_url
        .split_once("://")
        .is_some_and(|(_, host)| !host.contains('/'))
    {
        format!("{base_url}/v1/messages")
    } else {
        format!("{base_url}/messages")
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
