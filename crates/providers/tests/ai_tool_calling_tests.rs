use hackstem_providers::{
    AgentMessage, AgentTurnRequest, AiConfig, AiProtocol, AiProtocolKind, HttpMethod, HttpRequest,
    HttpResponse, ProviderError, TokenUsage, ToolCall, ToolDefinition, protocol_for,
};
use serde_json::{Value, json};

const KINDS: [AiProtocolKind; 4] = [
    AiProtocolKind::OpenAiChat,
    AiProtocolKind::OpenAiResponses,
    AiProtocolKind::Anthropic,
    AiProtocolKind::Gemini,
];

fn config(kind: AiProtocolKind) -> AiConfig {
    AiConfig {
        protocol: kind,
        base_url: "https://gateway.example/v1".to_owned(),
        api_key: "fixture-key".to_owned(),
        model: "fixture-model".to_owned(),
        timeout_secs: 15,
        reasoning_effort: String::new(),
    }
}

fn tool() -> ToolDefinition {
    ToolDefinition {
        name: "check_weather".to_owned(),
        description: "Get weather for a site".to_owned(),
        parameters: json!({
            "type": "object",
            "properties": {"site": {"type": "string"}},
            "required": ["site"]
        }),
    }
}

fn call(id: &str, name: &str, site: &str) -> ToolCall {
    ToolCall {
        id: id.to_owned(),
        name: name.to_owned(),
        arguments: json!({"site": site}),
    }
}

fn turn() -> AgentTurnRequest {
    AgentTurnRequest {
        system: "Use tools for facts.".to_owned(),
        messages: vec![AgentMessage::User {
            content: "Check Hardegsen.".to_owned(),
        }],
        tools: vec![tool()],
        max_tokens: 256,
    }
}

fn request_body(request: &HttpRequest) -> Value {
    assert_eq!(request.method, HttpMethod::Post);
    assert!(request.headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("content-type") && value == "application/json"
    }));
    serde_json::from_slice(request.body.as_deref().expect("request JSON body"))
        .expect("valid request JSON")
}

fn response(body: Value) -> HttpResponse {
    HttpResponse {
        status: 200,
        body: body.to_string().into_bytes(),
    }
}

fn fixture_response(kind: AiProtocolKind, body: Value) -> HttpResponse {
    let mut response = response(body);
    if kind == AiProtocolKind::Gemini {
        response.status = 200;
    }
    response
}

fn protocol(kind: AiProtocolKind) -> Box<dyn AiProtocol> {
    protocol_for(kind).expect("cloud protocol")
}

#[test]
fn single_turn_requests_match_each_protocol_wire_format() {
    for kind in KINDS {
        let adapter = protocol(kind);
        let request = adapter
            .build_tool_request(&config(kind), &turn())
            .expect("build tool request");
        let body = request_body(&request);
        let expected = match kind {
            AiProtocolKind::OpenAiChat => json!({
                "model": "fixture-model",
                "messages": [
                    {"role": "system", "content": "Use tools for facts."},
                    {"role": "user", "content": "Check Hardegsen."}
                ],
                "max_tokens": 256,
                "tools": [{"type": "function", "function": {
                    "name": "check_weather", "description": "Get weather for a site",
                    "parameters": tool().parameters
                }}],
                "tool_choice": "auto"
            }),
            AiProtocolKind::OpenAiResponses => json!({
                "model": "fixture-model",
                "instructions": "Use tools for facts.",
                "input": [{"type": "message", "role": "user", "content": "Check Hardegsen."}],
                "max_output_tokens": 256,
                "tools": [{"type": "function", "name": "check_weather",
                    "description": "Get weather for a site", "parameters": tool().parameters}]
            }),
            AiProtocolKind::Anthropic => json!({
                "model": "fixture-model", "max_tokens": 256, "system": "Use tools for facts.",
                "messages": [{"role": "user", "content": "Check Hardegsen."}],
                "tools": [{"name": "check_weather", "description": "Get weather for a site",
                    "input_schema": tool().parameters}]
            }),
            AiProtocolKind::Gemini => json!({
                "systemInstruction": {"parts": [{"text": "Use tools for facts."}]},
                "contents": [{"role": "user", "parts": [{"text": "Check Hardegsen."}]}],
                "generationConfig": {"maxOutputTokens": 256},
                "tools": [{"functionDeclarations": [{"name": "check_weather",
                    "description": "Get weather for a site", "parameters": tool().parameters}]}]
            }),
            AiProtocolKind::Offline => unreachable!(),
        };
        assert_eq!(body, expected, "{kind:?}");
        assert!(request.url.ends_with(match kind {
            AiProtocolKind::OpenAiChat => "/chat/completions",
            AiProtocolKind::OpenAiResponses => "/responses",
            AiProtocolKind::Anthropic => "/messages",
            AiProtocolKind::Gemini => "/models/fixture-model:generateContent",
            AiProtocolKind::Offline => unreachable!(),
        }));
        let auth_name = match kind {
            AiProtocolKind::OpenAiChat | AiProtocolKind::OpenAiResponses => "authorization",
            AiProtocolKind::Anthropic => "x-api-key",
            AiProtocolKind::Gemini => "x-goog-api-key",
            AiProtocolKind::Offline => unreachable!(),
        };
        assert!(request.headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case(auth_name) && value.contains("fixture-key")
        }));
    }
}

#[test]
fn multi_turn_requests_encode_calls_and_group_consecutive_results() {
    let mut request_turn = turn();
    request_turn.messages = vec![
        AgentMessage::User {
            content: "Check two sites.".to_owned(),
        },
        AgentMessage::Assistant {
            text: Some("Checking now.".to_owned()),
            tool_calls: vec![
                call("call-a", "check_weather", "Hardegsen"),
                call("call-b", "check_weather", "Göttingen"),
            ],
        },
        AgentMessage::ToolResult {
            tool_call_id: "call-a".to_owned(),
            name: "check_weather".to_owned(),
            content: "{\"wind\":12}".to_owned(),
        },
        AgentMessage::ToolResult {
            tool_call_id: "call-b".to_owned(),
            name: "check_weather".to_owned(),
            content: "rain".to_owned(),
        },
    ];

    for kind in KINDS {
        let body = request_body(
            &protocol(kind)
                .build_tool_request(&config(kind), &request_turn)
                .expect("multi-turn request"),
        );
        match kind {
            AiProtocolKind::OpenAiChat => {
                assert_eq!(
                    body["messages"][2]["tool_calls"].as_array().unwrap().len(),
                    2
                );
                assert_eq!(
                    body["messages"][2]["tool_calls"][0]["function"]["arguments"],
                    "{\"site\":\"Hardegsen\"}"
                );
                assert_eq!(
                    body["messages"][3],
                    json!({"role": "tool", "tool_call_id": "call-a", "content": "{\"wind\":12}"})
                );
                assert_eq!(
                    body["messages"][4],
                    json!({"role": "tool", "tool_call_id": "call-b", "content": "rain"})
                );
            }
            AiProtocolKind::OpenAiResponses => {
                assert_eq!(
                    body["input"][1],
                    json!({"type": "message", "role": "assistant", "content": "Checking now."})
                );
                assert_eq!(
                    body["input"][2],
                    json!({"type": "function_call", "call_id": "call-a", "name": "check_weather", "arguments": "{\"site\":\"Hardegsen\"}"})
                );
                assert_eq!(
                    body["input"][3],
                    json!({"type": "function_call", "call_id": "call-b", "name": "check_weather", "arguments": "{\"site\":\"Göttingen\"}"})
                );
                assert_eq!(
                    body["input"][4],
                    json!({"type": "function_call_output", "call_id": "call-a", "output": "{\"wind\":12}"})
                );
                assert_eq!(
                    body["input"][5],
                    json!({"type": "function_call_output", "call_id": "call-b", "output": "rain"})
                );
            }
            AiProtocolKind::Anthropic => {
                assert_eq!(body["messages"][1]["content"].as_array().unwrap().len(), 3);
                assert_eq!(
                    body["messages"][1]["content"][1],
                    json!({"type": "tool_use", "id": "call-a", "name": "check_weather", "input": {"site": "Hardegsen"}})
                );
                assert_eq!(body["messages"][2]["role"], "user");
                assert_eq!(body["messages"][2]["content"].as_array().unwrap().len(), 2);
                assert_eq!(
                    body["messages"][2]["content"][0],
                    json!({"type": "tool_result", "tool_use_id": "call-a", "content": "{\"wind\":12}"})
                );
                assert_eq!(body["messages"][2]["content"][1]["tool_use_id"], "call-b");
            }
            AiProtocolKind::Gemini => {
                assert_eq!(body["contents"][1]["role"], "model");
                assert_eq!(body["contents"][1]["parts"].as_array().unwrap().len(), 3);
                assert_eq!(
                    body["contents"][1]["parts"][1],
                    json!({"functionCall": {"name": "check_weather", "args": {"site": "Hardegsen"}}})
                );
                assert_eq!(body["contents"][2]["role"], "user");
                assert_eq!(body["contents"][2]["parts"].as_array().unwrap().len(), 2);
                assert_eq!(
                    body["contents"][2]["parts"][0],
                    json!({"functionResponse": {"name": "check_weather", "response": {"result": {"wind": 12}}}})
                );
                assert_eq!(
                    body["contents"][2]["parts"][1],
                    json!({"functionResponse": {"name": "check_weather", "response": {"result": "rain"}}})
                );
            }
            AiProtocolKind::Offline => unreachable!(),
        }
    }
}

#[test]
fn all_protocols_parse_parallel_calls_mixed_text_and_usage() {
    let expected_calls = vec![
        call("call-a", "check_weather", "Hardegsen"),
        call("call-b", "check_weather", "Göttingen"),
    ];
    for kind in KINDS {
        let body = match kind {
            AiProtocolKind::OpenAiChat => json!({
                "choices": [{"message": {"content": "Checking. ", "tool_calls": [
                    {"id": "call-a", "function": {"name": "check_weather", "arguments": "{\"site\":\"Hardegsen\"}"}},
                    {"id": "call-b", "function": {"name": "check_weather", "arguments": {"site": "Göttingen"}}}
                ]}}],
                "usage": {"prompt_tokens": 9, "completion_tokens": 5, "total_tokens": 14}
            }),
            AiProtocolKind::OpenAiResponses => json!({
                "output_text": "Checking. ",
                "output": [
                    {"type": "function_call", "call_id": "call-a", "name": "check_weather", "arguments": "{\"site\":\"Hardegsen\"}"},
                    {"type": "function_call", "id": "call-b", "name": "check_weather", "arguments": {"site": "Göttingen"}}
                ],
                "usage": {"input_tokens": 9, "output_tokens": 5, "total_tokens": 14}
            }),
            AiProtocolKind::Anthropic => json!({
                "content": [
                    {"type": "text", "text": "Checking. "},
                    {"type": "tool_use", "id": "call-a", "name": "check_weather", "input": {"site": "Hardegsen"}},
                    {"type": "tool_use", "id": "call-b", "name": "check_weather", "input": {"site": "Göttingen"}}
                ],
                "usage": {"input_tokens": 9, "output_tokens": 5}
            }),
            AiProtocolKind::Gemini => json!({
                "candidates": [{"content": {"parts": [
                    {"text": "Checking. "},
                    {"functionCall": {"name": "check_weather", "args": {"site": "Hardegsen"}}},
                    {"functionCall": {"name": "check_weather", "args": {"site": "Göttingen"}}}
                ]}}],
                "usageMetadata": {"promptTokenCount": 9, "candidatesTokenCount": 5, "totalTokenCount": 14}
            }),
            AiProtocolKind::Offline => unreachable!(),
        };
        let parsed = protocol(kind)
            .parse_tool_response(&fixture_response(kind, body))
            .expect("mixed calls response");
        assert_eq!(parsed.text.as_deref(), Some("Checking. "), "{kind:?}");
        let calls = if kind == AiProtocolKind::Gemini {
            vec![
                ToolCall {
                    id: "gemini_call_0".to_owned(),
                    ..expected_calls[0].clone()
                },
                ToolCall {
                    id: "gemini_call_1".to_owned(),
                    ..expected_calls[1].clone()
                },
            ]
        } else {
            expected_calls.clone()
        };
        assert_eq!(parsed.tool_calls, calls, "{kind:?}");
        assert_eq!(
            parsed.usage,
            Some(TokenUsage {
                input_tokens: 9,
                output_tokens: 5,
                total_tokens: 14
            })
        );
    }
}

#[test]
fn all_protocols_parse_final_text_with_token_usage() {
    for kind in KINDS {
        let body = match kind {
            AiProtocolKind::OpenAiChat => {
                json!({"choices": [{"message": {"content": "All clear."}}], "usage": {"prompt_tokens": 11, "completion_tokens": 3, "total_tokens": 14}})
            }
            AiProtocolKind::OpenAiResponses => {
                json!({"output_text": "All clear.", "usage": {"input_tokens": 11, "output_tokens": 3, "total_tokens": 14}})
            }
            AiProtocolKind::Anthropic => {
                json!({"content": [{"type": "text", "text": "All clear."}], "usage": {"input_tokens": 11, "output_tokens": 3}})
            }
            AiProtocolKind::Gemini => {
                json!({"candidates": [{"content": {"parts": [{"text": "All clear."}]}}], "usageMetadata": {"promptTokenCount": 11, "candidatesTokenCount": 3, "totalTokenCount": 14}})
            }
            AiProtocolKind::Offline => unreachable!(),
        };
        let parsed = protocol(kind)
            .parse_tool_response(&fixture_response(kind, body))
            .expect("final text response");
        assert_eq!(parsed.text.as_deref(), Some("All clear."), "{kind:?}");
        assert!(parsed.tool_calls.is_empty());
        assert_eq!(
            parsed.usage,
            Some(TokenUsage {
                input_tokens: 11,
                output_tokens: 3,
                total_tokens: 14
            })
        );
    }
}

#[test]
fn tool_response_parsers_reject_http_errors_invalid_json_and_empty_outputs() {
    for kind in KINDS {
        let adapter = protocol(kind);
        let error = adapter
            .parse_tool_response(&HttpResponse {
                status: 429,
                body: b"busy".to_vec(),
            })
            .expect_err("HTTP errors rejected");
        assert!(matches!(
            error,
            ProviderError::HttpStatus { status: 429, .. }
        ));

        let error = adapter
            .parse_tool_response(&HttpResponse {
                status: 200,
                body: b"{".to_vec(),
            })
            .expect_err("malformed JSON rejected");
        assert!(matches!(error, ProviderError::Parse(_)));

        let error = adapter
            .parse_tool_response(&fixture_response(kind, json!({})))
            .expect_err("empty result rejected");
        assert!(matches!(error, ProviderError::Parse(_)));
    }
}

#[test]
fn openai_protocols_reject_invalid_tool_argument_json() {
    for kind in [AiProtocolKind::OpenAiChat, AiProtocolKind::OpenAiResponses] {
        let body = if kind == AiProtocolKind::OpenAiChat {
            json!({"choices": [{"message": {"tool_calls": [
                {"id": "call-a", "function": {"name": "check_weather", "arguments": "{bad"}}
            ]}}]})
        } else {
            json!({"output": [
                {"type": "function_call", "call_id": "call-a", "name": "check_weather", "arguments": "{bad"}
            ]})
        };
        assert!(matches!(
            protocol(kind).parse_tool_response(&response(body)),
            Err(ProviderError::Parse(_))
        ));
    }
}

#[test]
fn tool_definitions_convert_from_core_descriptors() {
    let descriptor = hackstem_core::tool_types::ToolSpecDescriptor {
        name: "check_weather".to_owned(),
        description: "Get weather for a site".to_owned(),
        parameters_schema: tool().parameters,
    };
    assert_eq!(ToolDefinition::from(&descriptor), tool());
}
