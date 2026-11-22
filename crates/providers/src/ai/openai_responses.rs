use serde_json::{Value, json};

use crate::ai::{
    AgentMessage, AgentTurnRequest, AgentTurnResponse, AiConfig, AiPrompt, AiProtocol,
    AiProtocolKind, TokenUsage, ToolCall,
    tools::{optional_text, parse_json_or_value, token_count},
};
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
        add_reasoning_effort(&mut body, config);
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

    fn build_tool_request(
        &self,
        config: &AiConfig,
        turn: &AgentTurnRequest,
    ) -> Result<HttpRequest, ProviderError> {
        let base_url = config.base_url.trim_end_matches('/');
        validate_config(config, base_url)?;
        let url = if base_url.ends_with("/responses") {
            base_url.to_owned()
        } else {
            format!("{base_url}/responses")
        };
        let mut input = Vec::new();
        for message in &turn.messages {
            match message {
                AgentMessage::User { content } => {
                    input.push(json!({"type": "message", "role": "user", "content": content}));
                }
                AgentMessage::Assistant { text, tool_calls } => {
                    if let Some(text) = text.as_deref().filter(|text| !text.is_empty()) {
                        input
                            .push(json!({"type": "message", "role": "assistant", "content": text}));
                    }
                    input.extend(tool_calls.iter().map(|call| {
                        json!({
                            "type": "function_call",
                            "call_id": call.id,
                            "name": call.name,
                            "arguments": call.arguments.to_string()
                        })
                    }));
                }
                AgentMessage::ToolResult {
                    tool_call_id,
                    content,
                    ..
                } => {
                    input.push(json!({
                        "type": "function_call_output",
                        "call_id": tool_call_id,
                        "output": content
                    }));
                }
            }
        }
        let mut body = json!({
            "model": config.model,
            "instructions": turn.system,
            "max_output_tokens": turn.max_tokens,
            "input": input
        });
        add_reasoning_effort(&mut body, config);
        if !turn.tools.is_empty() {
            body["tools"] = Value::Array(
                turn.tools
                    .iter()
                    .map(|tool| {
                        json!({
                            "type": "function",
                            "name": tool.name,
                            "description": tool.description,
                            "parameters": tool.parameters
                        })
                    })
                    .collect(),
            );
        }
        Ok(HttpRequest::post_json(url, body.to_string().into_bytes())
            .with_header("Authorization", format!("Bearer {}", config.api_key)))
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
        let mut tool_calls = Vec::new();
        let mut output_text = String::new();
        if let Some(items) = body["output"].as_array() {
            for item in items {
                if item["type"] == "function_call" {
                    let id = item["call_id"]
                        .as_str()
                        .or_else(|| item["id"].as_str())
                        .filter(|id| !id.trim().is_empty())
                        .ok_or_else(|| {
                            ProviderError::Parse("missing or empty tool call id".to_owned())
                        })?
                        .to_owned();
                    let name = required_string(&item["name"], "tool name")?;
                    let arguments = parse_json_or_value(&item["arguments"], "tool arguments")
                        .map_err(ProviderError::Parse)?;
                    tool_calls.push(ToolCall {
                        id,
                        name,
                        arguments,
                    });
                }
                if (item["type"] == "message" || item["type"].is_null())
                    && let Some(parts) = item["content"].as_array()
                {
                    for part in parts {
                        if (part["type"] == "output_text" || part["type"].is_null())
                            && let Some(text) = part["text"].as_str()
                        {
                            output_text.push_str(text);
                        }
                    }
                }
            }
        }
        let text = optional_text(
            body["output_text"]
                .as_str()
                .filter(|text| !text.trim().is_empty())
                .unwrap_or(&output_text)
                .to_owned(),
        );
        if text.is_none() && tool_calls.is_empty() {
            return Err(ProviderError::Parse(
                "responses payload contains neither text nor tool calls".to_owned(),
            ));
        }
        let usage = &body["usage"];
        let usage = match (
            token_count(&usage["input_tokens"]),
            token_count(&usage["output_tokens"]),
            token_count(&usage["total_tokens"]),
        ) {
            (Some(input_tokens), Some(output_tokens), Some(total_tokens)) => Some(TokenUsage {
                input_tokens,
                output_tokens,
                total_tokens,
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

fn add_reasoning_effort(body: &mut Value, config: &AiConfig) {
    let effort = config.reasoning_effort.trim();
    if !effort.is_empty() {
        body["reasoning"] = json!({"effort": effort});
    }
}
