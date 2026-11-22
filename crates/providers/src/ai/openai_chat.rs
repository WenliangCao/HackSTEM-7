use serde_json::{Value, json};

use crate::ai::{
    AgentMessage, AgentTurnRequest, AgentTurnResponse, AiConfig, AiPrompt, AiProtocol,
    AiProtocolKind, TokenUsage, ToolCall,
    tools::{optional_text, parse_json_or_value, token_count},
};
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
        add_reasoning_effort(&mut body, config);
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

    fn build_tool_request(
        &self,
        config: &AiConfig,
        turn: &AgentTurnRequest,
    ) -> Result<HttpRequest, ProviderError> {
        let base_url = config.base_url.trim_end_matches('/');
        validate_config(config, base_url)?;
        let url = if base_url.ends_with("/chat/completions") {
            base_url.to_owned()
        } else {
            format!("{base_url}/chat/completions")
        };

        let mut messages = vec![json!({"role": "system", "content": turn.system})];
        for message in &turn.messages {
            messages.push(match message {
                AgentMessage::User { content } => json!({"role": "user", "content": content}),
                AgentMessage::Assistant { text, tool_calls } => {
                    let mut assistant = json!({"role": "assistant", "content": text});
                    if !tool_calls.is_empty() {
                        assistant["tool_calls"] = Value::Array(tool_calls.iter().map(|call| json!({
                            "id": call.id,
                            "type": "function",
                            "function": {"name": call.name, "arguments": call.arguments.to_string()}
                        })).collect());
                    }
                    assistant
                }
                AgentMessage::ToolResult {
                    tool_call_id,
                    content,
                    ..
                } => json!({
                    "role": "tool", "tool_call_id": tool_call_id, "content": content
                }),
            });
        }

        let mut body = json!({
            "model": config.model,
            "messages": messages,
            "max_tokens": turn.max_tokens
        });
        add_reasoning_effort(&mut body, config);
        if !turn.tools.is_empty() {
            body["tools"] = Value::Array(
                turn.tools
                    .iter()
                    .map(|tool| {
                        json!({
                            "type": "function",
                            "function": {
                                "name": tool.name,
                                "description": tool.description,
                                "parameters": tool.parameters
                            }
                        })
                    })
                    .collect(),
            );
            body["tool_choice"] = json!("auto");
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
        let message = &body["choices"][0]["message"];
        let text = match &message["content"] {
            Value::String(text) => optional_text(text.clone()),
            Value::Array(parts) => optional_text(
                parts
                    .iter()
                    .filter_map(|part| part["text"].as_str())
                    .collect(),
            ),
            _ => None,
        };
        let mut tool_calls = Vec::new();
        if let Some(calls) = message["tool_calls"].as_array() {
            for call in calls {
                let id = required_string(&call["id"], "tool call id")?;
                let name = required_string(&call["function"]["name"], "tool name")?;
                let arguments =
                    parse_json_or_value(&call["function"]["arguments"], "tool arguments")
                        .map_err(ProviderError::Parse)?;
                tool_calls.push(ToolCall {
                    id,
                    name,
                    arguments,
                });
            }
        }
        if text.is_none() && tool_calls.is_empty() {
            return Err(ProviderError::Parse(
                "chat response contains neither text nor tool calls".to_owned(),
            ));
        }
        let usage = &body["usage"];
        let usage = match (
            token_count(&usage["prompt_tokens"]),
            token_count(&usage["completion_tokens"]),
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
        body["reasoning_effort"] = json!(effort);
    }
}
