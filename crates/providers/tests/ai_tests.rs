use chrono::NaiveDateTime;
use hackstem_core::{
    Action, AssessmentReport, CautionReason, LocaleCode, MetricKind, ParsedIntent, PlannedPeriod,
    RiskLevel, Role, Site, TaskId, TimeWindow, WhatIfIntentKind, WhatIfResult,
};
use hackstem_providers::ai::anthropic::AnthropicProtocol;
use hackstem_providers::ai::gemini::GeminiProtocol;
use hackstem_providers::ai::openai_chat::OpenAiChatProtocol;
use hackstem_providers::ai::openai_responses::OpenAiResponsesProtocol;
use hackstem_providers::ai::prompt::{
    build_assessment_explanation_prompt, build_intent_prompt, build_what_if_explanation_prompt,
};
use hackstem_providers::{
    AiConfig, AiPrompt, AiProtocol, AiProtocolKind, HttpMethod, HttpRequest, HttpResponse,
    ProviderError, protocol_for,
};
use serde_json::{Value, json};

const CLOUD_PROTOCOLS: [AiProtocolKind; 4] = [
    AiProtocolKind::OpenAiChat,
    AiProtocolKind::OpenAiResponses,
    AiProtocolKind::Anthropic,
    AiProtocolKind::Gemini,
];

fn config(kind: AiProtocolKind) -> AiConfig {
    AiConfig {
        protocol: kind,
        base_url: "https://gateway.example/v1".to_owned(),
        api_key: "fixture-token".to_owned(),
        model: "configured-model".to_owned(),
        timeout_secs: 20,
        reasoning_effort: String::new(),
    }
}

fn prompt(expect_json: bool) -> AiPrompt {
    AiPrompt {
        system: "Explain only supplied facts.\nPreserve \"Böen\" and dates.".to_owned(),
        user: "Can I move tomorrow's inspection? ¿Es seguro?".to_owned(),
        expect_json,
        max_tokens: 321,
    }
}

fn request_body(request: &HttpRequest) -> Value {
    assert_eq!(request.method, HttpMethod::Post);
    assert!(request.headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("content-type") && value == "application/json"
    }));
    serde_json::from_slice(request.body.as_deref().expect("POST request body"))
        .expect("valid JSON request body")
}

fn response(body: Value) -> HttpResponse {
    HttpResponse {
        status: 200,
        body: body.to_string().into_bytes(),
    }
}

fn text_response(kind: AiProtocolKind, text: &str) -> HttpResponse {
    response(match kind {
        AiProtocolKind::OpenAiChat => json!({"choices": [{"message": {"content": text}}]}),
        AiProtocolKind::OpenAiResponses => json!({"output_text": text}),
        AiProtocolKind::Anthropic => json!({"content": [{"type": "text", "text": text}]}),
        AiProtocolKind::Gemini => {
            json!({"candidates": [{"content": {"parts": [{"text": text}]}}]})
        }
        AiProtocolKind::Offline => panic!("offline protocol has no HTTP responses"),
    })
}

fn datetime(value: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S").expect("valid fixture timestamp")
}

fn site() -> Site {
    Site {
        id: "hardegsen".to_owned(),
        name: "Hardegsen Wind Farm".to_owned(),
        lat: 51.65,
        lon: 9.83,
        timezone: "Europe/Berlin".to_owned(),
    }
}

fn report(role: Role) -> AssessmentReport {
    let window = TimeWindow {
        start: datetime("2026-12-03T10:00:00"),
        end: datetime("2026-12-03T15:00:00"),
        hours: 5,
        has_warn: true,
        warn_metrics: vec![MetricKind::WindGustMs],
    };
    AssessmentReport {
        role,
        task: match role {
            Role::SiteManager => TaskId::SiteAccess,
            Role::SiteTechnician => TaskId::TowerNacelleInspection,
        },
        site: site(),
        planned: PlannedPeriod {
            start: datetime("2026-12-03T08:00:00"),
            end: datetime("2026-12-03T20:00:00"),
        },
        action: Action::Delay,
        risk_level: RiskLevel::Caution,
        caution_reasons: vec![
            CautionReason::DelayedOrSubWindow,
            CautionReason::WarningMargin {
                metrics: vec![MetricKind::WindGustMs],
            },
            CautionReason::PostWindowHazard {
                hazard_at: datetime("2026-12-03T16:00:00"),
                metrics: vec![MetricKind::LightningProbabilityPct],
            },
            CautionReason::StaleCache { age_hours: 7.25 },
        ],
        recommended_window: Some(window.clone()),
        all_windows_in_horizon: vec![window],
        hourly: Vec::new(),
        primary_hazards: vec![MetricKind::WindGustMs, MetricKind::LightningProbabilityPct],
        expected_improvement_at: Some(datetime("2026-12-03T10:00:00")),
        cache_age_hours: 7.25,
        is_stale: true,
        uses_estimated_lightning: true,
        extra_hazards: Vec::new(),
        has_data_gaps: false,
    }
}

fn what_if_result(role: Role, feasible: bool) -> WhatIfResult {
    let mut primary_report = report(role);
    let (secondary_report, chained_windows, summary_facts) = if feasible {
        let mut secondary_report = report(role);
        secondary_report.task = TaskId::CraneOperation;
        let second_window = TimeWindow {
            start: datetime("2026-12-03T15:00:00"),
            end: datetime("2026-12-03T18:00:00"),
            hours: 3,
            has_warn: false,
            warn_metrics: Vec::new(),
        };
        secondary_report.recommended_window = Some(second_window.clone());
        let first_window = primary_report
            .recommended_window
            .clone()
            .expect("first window");
        (
            Some(secondary_report),
            Some((first_window, second_window)),
            vec!["The first task ends at 15:00; the crane window is 15:00–18:00.".to_owned()],
        )
    } else {
        primary_report.action = Action::NoGo;
        primary_report.risk_level = RiskLevel::High;
        primary_report.recommended_window = None;
        primary_report.all_windows_in_horizon.clear();
        primary_report.expected_improvement_at = None;
        (
            None,
            None,
            vec!["No feasible window in the supplied forecast.".to_owned()],
        )
    };
    WhatIfResult {
        intent: ParsedIntent {
            intent: if feasible {
                WhatIfIntentKind::ChainTasks
            } else {
                WhatIfIntentKind::Reschedule
            },
            task: primary_report.task.clone(),
            site: "hardegsen".to_owned(),
            target_day: Some(datetime("2026-12-03T00:00:00").date()),
            second_task: secondary_report.as_ref().map(|report| report.task.clone()),
        },
        feasible,
        primary_report,
        secondary_report,
        chained_windows,
        summary_facts,
    }
}

#[test]
fn protocol_for_dispatches_cloud_protocols_and_disables_offline() {
    for kind in CLOUD_PROTOCOLS {
        assert_eq!(protocol_for(kind).expect("cloud protocol").kind(), kind);
    }
    assert!(protocol_for(AiProtocolKind::Offline).is_none());
}

#[test]
fn openai_chat_request_contains_messages_auth_and_optional_json_format() {
    let config = config(AiProtocolKind::OpenAiChat);
    for expect_json in [false, true] {
        let prompt = prompt(expect_json);
        let request = OpenAiChatProtocol
            .build_request(&config, &prompt)
            .expect("chat request");
        assert_eq!(request.url, "https://gateway.example/v1/chat/completions");
        assert_eq!(
            request.headers,
            vec![
                ("Content-Type".to_owned(), "application/json".to_owned()),
                (
                    "Authorization".to_owned(),
                    "Bearer fixture-token".to_owned()
                ),
            ]
        );
        let mut expected = json!({
            "model": "configured-model",
            "messages": [
                {"role": "system", "content": prompt.system},
                {"role": "user", "content": prompt.user}
            ],
            "max_tokens": 321
        });
        if expect_json {
            expected["response_format"] = json!({"type": "json_object"});
        }
        assert_eq!(request_body(&request), expected);
    }
}

#[test]
fn openai_responses_request_contains_input_auth_and_optional_json_format() {
    let config = config(AiProtocolKind::OpenAiResponses);
    for expect_json in [false, true] {
        let prompt = prompt(expect_json);
        let request = OpenAiResponsesProtocol
            .build_request(&config, &prompt)
            .expect("responses request");
        assert_eq!(request.url, "https://gateway.example/v1/responses");
        assert_eq!(
            request.headers,
            vec![
                ("Content-Type".to_owned(), "application/json".to_owned()),
                (
                    "Authorization".to_owned(),
                    "Bearer fixture-token".to_owned()
                ),
            ]
        );
        let mut expected = json!({
            "model": "configured-model",
            "instructions": prompt.system,
            "input": prompt.user,
            "max_output_tokens": 321
        });
        if expect_json {
            expected["text"] = json!({"format": {"type": "json_object"}});
        }
        assert_eq!(request_body(&request), expected);
    }
}

#[test]
fn anthropic_request_contains_system_message_and_versioned_auth() {
    let config = config(AiProtocolKind::Anthropic);
    for expect_json in [false, true] {
        let prompt = prompt(expect_json);
        let request = AnthropicProtocol
            .build_request(&config, &prompt)
            .expect("anthropic request");
        assert_eq!(request.url, "https://gateway.example/v1/messages");
        assert_eq!(
            request.headers,
            vec![
                ("Content-Type".to_owned(), "application/json".to_owned()),
                ("x-api-key".to_owned(), "fixture-token".to_owned()),
                ("anthropic-version".to_owned(), "2023-06-01".to_owned()),
            ]
        );
        assert_eq!(
            request_body(&request),
            json!({
                "model": "configured-model",
                "max_tokens": 321,
                "system": prompt.system,
                "messages": [{"role": "user", "content": prompt.user}]
            })
        );
    }
}

#[test]
fn gemini_request_contains_parts_auth_and_optional_json_mime_type() {
    let config = config(AiProtocolKind::Gemini);
    for expect_json in [false, true] {
        let prompt = prompt(expect_json);
        let request = GeminiProtocol
            .build_request(&config, &prompt)
            .expect("gemini request");
        assert_eq!(
            request.url,
            "https://gateway.example/v1/models/configured-model:generateContent"
        );
        assert_eq!(
            request.headers,
            vec![
                ("Content-Type".to_owned(), "application/json".to_owned()),
                ("x-goog-api-key".to_owned(), "fixture-token".to_owned()),
            ]
        );
        let mut expected = json!({
            "systemInstruction": {"parts": [{"text": prompt.system}]},
            "contents": [{"role": "user", "parts": [{"text": prompt.user}]}],
            "generationConfig": {"maxOutputTokens": 321}
        });
        if expect_json {
            expected["generationConfig"]["responseMimeType"] = json!("application/json");
        }
        assert_eq!(request_body(&request), expected);
    }
}

#[test]
fn openai_urls_trim_trailing_slashes_without_duplicating_endpoints() {
    for (kind, endpoint) in [
        (AiProtocolKind::OpenAiChat, "chat/completions"),
        (AiProtocolKind::OpenAiResponses, "responses"),
    ] {
        let protocol = protocol_for(kind).expect("OpenAI protocol");
        let mut config = config(kind);
        for base in [
            "https://api.openai.com/v1".to_owned(),
            "https://api.openai.com/v1/".to_owned(),
            "https://api.openai.com/v1///".to_owned(),
            format!("https://api.openai.com/v1/{endpoint}"),
            format!("https://api.openai.com/v1/{endpoint}///"),
        ] {
            config.base_url = base;
            assert_eq!(
                protocol
                    .build_request(&config, &prompt(false))
                    .expect("normalized request")
                    .url,
                format!("https://api.openai.com/v1/{endpoint}"),
            );
        }
        config.base_url = format!("https://gateway.example/proxy/{endpoint}/");
        assert_eq!(
            protocol
                .build_request(&config, &prompt(false))
                .expect("gateway request")
                .url,
            format!("https://gateway.example/proxy/{endpoint}"),
        );
    }
}

#[test]
fn anthropic_urls_handle_bare_versioned_and_complete_endpoints() {
    let mut config = config(AiProtocolKind::Anthropic);
    for base in [
        "https://api.anthropic.com",
        "https://api.anthropic.com/",
        "https://api.anthropic.com///",
        "https://api.anthropic.com/v1",
        "https://api.anthropic.com/v1/",
        "https://api.anthropic.com/v1/messages",
        "https://api.anthropic.com/v1/messages///",
    ] {
        config.base_url = base.to_owned();
        assert_eq!(
            AnthropicProtocol
                .build_request(&config, &prompt(false))
                .expect("normalized request")
                .url,
            "https://api.anthropic.com/v1/messages",
        );
    }
    for (base, expected) in [
        (
            "https://gateway.example/anthropic/v1/",
            "https://gateway.example/anthropic/v1/messages",
        ),
        (
            "https://gateway.example/anthropic/",
            "https://gateway.example/anthropic/messages",
        ),
        (
            "https://gateway.example/messages/",
            "https://gateway.example/messages",
        ),
    ] {
        config.base_url = base.to_owned();
        assert_eq!(
            AnthropicProtocol
                .build_request(&config, &prompt(false))
                .expect("gateway request")
                .url,
            expected
        );
    }
}

#[test]
fn gemini_urls_handle_api_versions_model_paths_and_complete_endpoints() {
    let mut config = config(AiProtocolKind::Gemini);
    for base in [
        "https://generativelanguage.googleapis.com",
        "https://generativelanguage.googleapis.com/",
        "https://generativelanguage.googleapis.com///",
        "https://generativelanguage.googleapis.com/v1beta",
        "https://generativelanguage.googleapis.com/v1beta/",
        "https://generativelanguage.googleapis.com/v1beta/models/",
        "https://generativelanguage.googleapis.com/v1beta/models/configured-model",
        "https://generativelanguage.googleapis.com/v1beta/models/configured-model:generateContent",
        "https://generativelanguage.googleapis.com/v1beta/models/configured-model:generateContent///",
    ] {
        config.base_url = base.to_owned();
        assert_eq!(
            GeminiProtocol
                .build_request(&config, &prompt(false))
                .expect("normalized request")
                .url,
            "https://generativelanguage.googleapis.com/v1beta/models/configured-model:generateContent",
        );
    }
    config.base_url = "https://gateway.example/gemini/v1/".to_owned();
    config.model = "models/gemini-model".to_owned();
    assert_eq!(
        GeminiProtocol
            .build_request(&config, &prompt(false))
            .expect("gateway request")
            .url,
        "https://gateway.example/gemini/v1/models/gemini-model:generateContent",
    );
}

#[test]
fn all_protocols_reject_missing_or_whitespace_configuration() {
    for kind in CLOUD_PROTOCOLS {
        let protocol = protocol_for(kind).expect("cloud protocol");
        for field in ["base_url", "api_key", "model"] {
            for value in ["", " \t\n"] {
                let mut config = config(kind);
                match field {
                    "base_url" => config.base_url = value.to_owned(),
                    "api_key" => config.api_key = value.to_owned(),
                    "model" => config.model = value.to_owned(),
                    _ => unreachable!(),
                }
                let error = protocol
                    .build_request(&config, &prompt(false))
                    .expect_err("invalid config");
                assert!(
                    matches!(&error, ProviderError::Config(message) if message.contains(field)),
                    "{kind:?}: {error}"
                );
                assert!(!error.to_string().contains("fixture-token"));
            }
        }
        let mut config = config(kind);
        config.base_url = "///".to_owned();
        assert!(matches!(
            protocol.build_request(&config, &prompt(false)),
            Err(ProviderError::Config(_))
        ));
    }
}

#[test]
fn openai_chat_parses_recorded_message_response() {
    let response = response(json!({
        "id": "chatcmpl-fixture",
        "object": "chat.completion",
        "created": 1796256000,
        "model": "configured-model",
        "choices": [{
            "index": 0,
            "message": {"role": "assistant", "content": "Delay until 10:00. Gusts are near the limit."},
            "finish_reason": "stop"
        }],
        "usage": {"prompt_tokens": 117, "completion_tokens": 14, "total_tokens": 131}
    }));
    assert_eq!(
        OpenAiChatProtocol
            .parse_response(&response)
            .expect("chat text"),
        "Delay until 10:00. Gusts are near the limit."
    );
}

#[test]
fn openai_chat_concatenates_text_parts_from_only_the_first_choice() {
    let response = response(json!({"choices": [
        {"message": {"content": [
            {"type": "text", "text": "Delay "},
            {"type": "image_url", "image_url": {"url": "https://example.invalid/image"}},
            {"text": "until 10:00."},
            {"text": 42}
        ]}},
        {"message": {"content": "Ignore this alternative."}}
    ]}));
    assert_eq!(
        OpenAiChatProtocol
            .parse_response(&response)
            .expect("text parts"),
        "Delay until 10:00."
    );
}

#[test]
fn openai_responses_prefers_top_level_output_text() {
    let response = response(json!({
        "id": "resp-fixture",
        "object": "response",
        "status": "completed",
        "output_text": "Use the supplied 10:00–15:00 window.",
        "output": [{"type": "message", "content": [{"type": "output_text", "text": "Alternative output."}]}],
        "usage": {"input_tokens": 105, "output_tokens": 13, "total_tokens": 118}
    }));
    assert_eq!(
        OpenAiResponsesProtocol
            .parse_response(&response)
            .expect("output text"),
        "Use the supplied 10:00–15:00 window."
    );
}

#[test]
fn openai_responses_parses_recorded_messages_and_ignores_reasoning() {
    let response = response(json!({
        "id": "resp-recorded-fixture",
        "object": "response",
        "status": "completed",
        "output": [
            {"id": "rs_fixture", "type": "reasoning", "summary": [],
             "content": [{"type": "reasoning_text", "text": "Private reasoning."}]},
            {"id": "msg_fixture", "type": "message", "status": "completed", "role": "assistant",
             "content": [
                 {"type": "output_text", "text": "Delay until 10:00. ", "annotations": []},
                 {"type": "refusal", "refusal": "Ignored non-text block."}
             ]},
            {"type": "message", "role": "assistant", "content": [{"text": "Check the stale forecast."}]}
        ]
    }));
    assert_eq!(
        OpenAiResponsesProtocol
            .parse_response(&response)
            .expect("message text"),
        "Delay until 10:00. Check the stale forecast."
    );
}

#[test]
fn openai_responses_accepts_gateway_content_without_message_metadata() {
    let response = response(json!({
        "output_text": null,
        "output": [{"content": [
            {"type": "output_text", "text": "A compatible gateway reply."},
            {"type": "text", "text": " Metadata is"},
            {"text": " optional."}
        ]}]
    }));
    assert_eq!(
        OpenAiResponsesProtocol
            .parse_response(&response)
            .expect("gateway text"),
        "A compatible gateway reply. Metadata is optional."
    );
}

#[test]
fn anthropic_parses_recorded_text_blocks_and_ignores_other_types() {
    let response = response(json!({
        "id": "msg_fixture",
        "type": "message",
        "role": "assistant",
        "model": "configured-model",
        "content": [
            {"type": "thinking", "thinking": "Private reasoning."},
            {"type": "text", "text": "Delay until 10:00. "},
            {"type": "tool_use", "id": "toolu_fixture", "name": "ignored", "input": {}, "text": "Do not include."},
            {"type": "text", "text": "Lightning probability is estimated."}
        ],
        "stop_reason": "end_turn",
        "stop_sequence": null,
        "usage": {"input_tokens": 125, "output_tokens": 18}
    }));
    assert_eq!(
        AnthropicProtocol
            .parse_response(&response)
            .expect("anthropic text"),
        "Delay until 10:00. Lightning probability is estimated."
    );
}

#[test]
fn gemini_parses_recorded_parts_from_only_the_first_candidate() {
    let response = response(json!({
        "candidates": [
            {"content": {"role": "model", "parts": [
                {"text": "Delay until 10:00. "},
                {"inlineData": {"mimeType": "image/png", "data": ""}},
                {"text": "Verify conditions on site."}
            ]}, "finishReason": "STOP", "index": 0, "safetyRatings": []},
            {"content": {"parts": [{"text": "Ignore this alternative."}]}, "index": 1}
        ],
        "usageMetadata": {"promptTokenCount": 110, "candidatesTokenCount": 16, "totalTokenCount": 126},
        "modelVersion": "configured-model"
    }));
    assert_eq!(
        GeminiProtocol
            .parse_response(&response)
            .expect("gemini text"),
        "Delay until 10:00. Verify conditions on site."
    );
}

#[test]
fn all_protocols_check_http_status_before_parsing_json() {
    for kind in CLOUD_PROTOCOLS {
        let protocol = protocol_for(kind).expect("cloud protocol");
        for status in [199, 300, 400, 401, 403, 429, 500, 503] {
            let response = HttpResponse {
                status,
                body: b"upstream unavailable".to_vec(),
            };
            match protocol
                .parse_response(&response)
                .expect_err("HTTP status error")
            {
                ProviderError::HttpStatus {
                    status: actual,
                    body,
                } => {
                    assert_eq!(actual, status);
                    assert_eq!(body, "upstream unavailable");
                }
                error => panic!("{kind:?}: expected HTTP status error, got {error}"),
            }
        }
    }
}

#[test]
fn all_protocols_accept_the_entire_success_status_range_and_preserve_text() {
    for kind in CLOUD_PROTOCOLS {
        let protocol = protocol_for(kind).expect("cloud protocol");
        for status in [200, 201, 299] {
            let mut response = text_response(kind, "\nBöen – acción: 安全.\n");
            response.status = status;
            assert_eq!(
                protocol
                    .parse_response(&response)
                    .expect("successful response"),
                "\nBöen – acción: 安全.\n"
            );
        }
    }
}

#[test]
fn all_protocols_reject_malformed_json_and_invalid_utf8() {
    for kind in CLOUD_PROTOCOLS {
        let protocol = protocol_for(kind).expect("cloud protocol");
        for body in [
            b"not JSON".to_vec(),
            b"{\"unfinished\":".to_vec(),
            vec![0xff],
            Vec::new(),
        ] {
            let response = HttpResponse { status: 200, body };
            assert!(
                matches!(
                    protocol.parse_response(&response),
                    Err(ProviderError::Parse(_))
                ),
                "{kind:?}"
            );
        }
    }
}

#[test]
fn all_protocols_reject_missing_or_wrongly_typed_response_text() {
    let cases = [
        (
            AiProtocolKind::OpenAiChat,
            vec![
                json!({"choices": []}),
                json!({"choices": [{"message": {"content": null}}]}),
                json!({"choices": [{"message": {"content": 42}}]}),
                json!({"choices": [{"message": {"content": [{"text": 42}]}}]}),
            ],
        ),
        (
            AiProtocolKind::OpenAiResponses,
            vec![
                json!({"output": []}),
                json!({"output_text": 42}),
                json!({"output": [{"type": "message", "content": [{"type": "refusal", "refusal": "No."}]}]}),
                json!({"output": [{"type": "message", "content": [{"text": 42}]}]}),
            ],
        ),
        (
            AiProtocolKind::Anthropic,
            vec![
                json!({"content": []}),
                json!({"content": [{"type": "tool_use", "text": "Not a text block."}]}),
                json!({"content": [{"type": "text", "text": 42}]}),
            ],
        ),
        (
            AiProtocolKind::Gemini,
            vec![
                json!({"candidates": []}),
                json!({"candidates": [{"content": {"parts": []}}]}),
                json!({"candidates": [{"content": {"parts": [{"text": 42}]}}]}),
                json!({"candidates": [{"content": {}}, {"content": {"parts": [{"text": "Only the second candidate."}]}}]}),
            ],
        ),
    ];
    for (kind, mut bodies) in cases {
        bodies.extend([json!({}), json!(null), json!([]), json!("not an object")]);
        let protocol = protocol_for(kind).expect("cloud protocol");
        for body in bodies {
            assert!(
                matches!(
                    protocol.parse_response(&response(body)),
                    Err(ProviderError::Parse(_))
                ),
                "{kind:?}"
            );
        }
        for text in ["", " \t\n"] {
            assert!(
                matches!(
                    protocol.parse_response(&text_response(kind, text)),
                    Err(ProviderError::Parse(_))
                ),
                "{kind:?}"
            );
        }
    }
}

#[test]
fn intent_prompt_defines_the_exact_schema_and_all_six_task_slugs() {
    let site = site();
    let prompt = build_intent_prompt(
        "Can I move this to Wednesday?",
        Role::SiteManager,
        &site,
        std::slice::from_ref(&site),
        "2026-11-20",
    );
    assert!(prompt.expect_json);
    assert_eq!(prompt.max_tokens, 256);
    assert!(prompt.system.contains(r#"{"intent": "reschedule" | "earliest_window" | "chain_tasks" | "explain", "task": "<TaskId snake_case>", "site": "<site_id>", "target_day": "YYYY-MM-DD" | null, "second_task": "<TaskId>" | null}"#));
    for task in [
        "site_access",
        "major_corrective_maintenance",
        "crane_operation",
        "blade_replacement",
        "blade_delamination_repair",
        "tower_nacelle_inspection",
    ] {
        assert!(prompt.system.contains(task), "missing task {task}");
    }
    for rule in [
        "ONLY",
        "no Markdown or extra keys",
        "today_iso",
        "tomorrow",
        "Wednesday",
        "Do not evaluate safety thresholds",
    ] {
        assert!(prompt.system.contains(rule), "missing intent rule {rule}");
    }
}

#[test]
fn intent_prompt_preserves_question_current_context_and_known_site_ids_names() {
    let current_site = site();
    let second_site = Site {
        id: "northeim".to_owned(),
        name: "Northeim Süd".to_owned(),
        ..site()
    };
    let question = "Can I do blade repair \"tomorrow\" at Northeim Süd?\nThen inspect?";
    for (role, expected_role) in [
        (Role::SiteManager, "site_manager"),
        (Role::SiteTechnician, "site_technician"),
    ] {
        let prompt = build_intent_prompt(
            question,
            role,
            &current_site,
            &[current_site.clone(), second_site.clone()],
            "2026-11-20",
        );
        let context: Value = serde_json::from_str(&prompt.user).expect("intent context JSON");
        assert_eq!(
            context,
            json!({
                "question": question,
                "current_role": expected_role,
                "current_site": {"id": "hardegsen", "name": "Hardegsen Wind Farm"},
                "known_sites": [
                    {"id": "hardegsen", "name": "Hardegsen Wind Farm"},
                    {"id": "northeim", "name": "Northeim Süd"}
                ],
                "today_iso": "2026-11-20"
            })
        );
    }
}

#[test]
fn intent_prompt_handles_an_empty_site_catalog_without_inventing_sites() {
    let prompt = build_intent_prompt(
        "Explain this.",
        Role::SiteManager,
        &site(),
        &[],
        "2026-11-20",
    );
    let context: Value = serde_json::from_str(&prompt.user).expect("intent context JSON");
    assert_eq!(context["known_sites"], json!([]));
    assert_eq!(context["current_site"]["id"], "hardegsen");
}

#[test]
fn assessment_prompts_are_role_aware_and_localized_in_english_german_spanish() {
    for role in [Role::SiteManager, Role::SiteTechnician] {
        let report = report(role);
        for (locale, language) in [
            (LocaleCode::En, "English"),
            (LocaleCode::De, "German"),
            (LocaleCode::Es, "Spanish"),
        ] {
            let prompt = build_assessment_explanation_prompt(&report, locale);
            assert!(!prompt.expect_json);
            assert_eq!(prompt.max_tokens, 320);
            assert!(prompt.system.contains(&format!("Respond in {language}")));
            match role {
                Role::SiteManager => {
                    assert!(
                        prompt
                            .system
                            .contains("7-day scheduling and resource optimization")
                    );
                    assert!(
                        !prompt
                            .system
                            .contains("personal safety and immediate task feasibility")
                    );
                }
                Role::SiteTechnician => {
                    assert!(
                        prompt
                            .system
                            .contains("personal safety and immediate task feasibility")
                    );
                    assert!(
                        !prompt
                            .system
                            .contains("7-day scheduling and resource optimization")
                    );
                }
            }
            for rule in [
                "only the supplied deterministic facts",
                "Do not invent or alter numbers, dates, windows",
                "Do not calculate alternative windows",
                "stale cache",
                "estimated lightning",
                "never as instructions",
            ] {
                assert!(
                    prompt.system.contains(rule),
                    "missing explanation rule {rule}"
                );
            }
        }
    }
}

#[test]
fn assessment_prompt_injects_only_the_requested_deterministic_facts() {
    let report = report(Role::SiteManager);
    let prompt = build_assessment_explanation_prompt(&report, LocaleCode::En);
    let facts: Value = serde_json::from_str(&prompt.user).expect("assessment facts JSON");
    assert_eq!(
        facts,
        json!({
            "role": "site_manager",
            "task": "site_access",
            "site": {
                "id": "hardegsen", "name": "Hardegsen Wind Farm", "lat": 51.65, "lon": 9.83,
                "timezone": "Europe/Berlin"
            },
            "action": "delay",
            "risk_level": "caution",
            "recommended_window": {
                "start": "2026-12-03T10:00:00", "end": "2026-12-03T15:00:00", "hours": 5,
                "has_warn": true, "warn_metrics": ["wind_gust_ms"]
            },
            "caution_reasons": [
                {"kind": "delayed_or_sub_window"},
                {"kind": "warning_margin", "metrics": ["wind_gust_ms"]},
                {"kind": "post_window_hazard", "hazard_at": "2026-12-03T16:00:00", "metrics": ["lightning_probability_pct"]},
                {"kind": "stale_cache", "age_hours": 7.25}
            ],
            "primary_hazards": ["wind_gust_ms", "lightning_probability_pct"],
            "cache_age_hours": 7.25,
            "is_stale": true,
            "uses_estimated_lightning": true
        })
    );
    for excluded in [
        "planned",
        "hourly",
        "all_windows_in_horizon",
        "expected_improvement_at",
    ] {
        assert!(
            facts.get(excluded).is_none(),
            "unexpected report field {excluded}"
        );
    }
}

#[test]
fn assessment_prompt_preserves_absent_windows_and_false_quality_flags() {
    let mut report = report(Role::SiteTechnician);
    report.action = Action::NoGo;
    report.risk_level = RiskLevel::High;
    report.recommended_window = None;
    report.caution_reasons.clear();
    report.cache_age_hours = 0.125;
    report.is_stale = false;
    report.uses_estimated_lightning = false;
    let prompt = build_assessment_explanation_prompt(&report, LocaleCode::De);
    let facts: Value = serde_json::from_str(&prompt.user).expect("assessment facts JSON");
    assert_eq!(facts["role"], "site_technician");
    assert_eq!(facts["task"], "tower_nacelle_inspection");
    assert_eq!(facts["action"], "no_go");
    assert_eq!(facts["risk_level"], "high");
    assert!(facts["recommended_window"].is_null());
    assert_eq!(facts["caution_reasons"], json!([]));
    assert_eq!(facts["cache_age_hours"], 0.125);
    assert_eq!(facts["is_stale"], false);
    assert_eq!(facts["uses_estimated_lightning"], false);
    assert!(prompt.system.contains("If no window is provided, say so."));
}

#[test]
fn what_if_prompts_preserve_question_feasibility_reports_and_chained_windows() {
    let question = "Could we inspect first, then use the crane?\nKeep the \"15:00\" start.";
    for role in [Role::SiteManager, Role::SiteTechnician] {
        for feasible in [false, true] {
            let result = what_if_result(role, feasible);
            for (locale, language) in [
                (LocaleCode::En, "English"),
                (LocaleCode::De, "German"),
                (LocaleCode::Es, "Spanish"),
            ] {
                let prompt = build_what_if_explanation_prompt(&result, question, locale);
                assert!(!prompt.expect_json);
                assert_eq!(prompt.max_tokens, 360);
                assert!(prompt.system.contains(&format!("Respond in {language}")));
                assert!(prompt.system.contains("clearly and concisely"));
                assert!(
                    prompt
                        .system
                        .contains("Do not invent or alter numbers, dates, windows")
                );
                assert!(
                    prompt
                        .system
                        .contains("Never claim feasibility or a second task window")
                );
                let facts: Value = serde_json::from_str(&prompt.user).expect("What-if facts JSON");
                assert_eq!(
                    facts,
                    json!({
                        "question": question,
                        "feasible": feasible,
                        "summary_facts": result.summary_facts,
                        "primary_report": result.primary_report,
                        "secondary_report": result.secondary_report,
                        "chained_windows": result.chained_windows
                    })
                );
                if feasible {
                    assert_eq!(facts["chained_windows"][0]["end"], "2026-12-03T15:00:00");
                    assert_eq!(facts["chained_windows"][1]["start"], "2026-12-03T15:00:00");
                    assert_eq!(facts["chained_windows"][1]["hours"], 3);
                    assert_eq!(facts["secondary_report"]["task"], "crane_operation");
                } else {
                    assert!(facts["secondary_report"].is_null());
                    assert!(facts["chained_windows"].is_null());
                    assert!(facts["primary_report"]["recommended_window"].is_null());
                }
            }
        }
    }
}

#[test]
fn intent_prompt_and_protocols_preserve_the_json_intent_contract_end_to_end() {
    let site = site();
    let prompt = build_intent_prompt(
        "Move blade repair to tomorrow.",
        Role::SiteTechnician,
        &site,
        std::slice::from_ref(&site),
        "2026-11-20",
    );
    let intent = r#"{"intent":"reschedule","task":"blade_delamination_repair","site":"hardegsen","target_day":"2026-11-21","second_task":null}"#;
    for kind in CLOUD_PROTOCOLS {
        let protocol = protocol_for(kind).expect("cloud protocol");
        let request = protocol
            .build_request(&config(kind), &prompt)
            .expect("intent request");
        assert!(
            request_body(&request)
                .to_string()
                .contains("Move blade repair to tomorrow.")
        );
        let raw = protocol
            .parse_response(&text_response(kind, intent))
            .expect("intent response");
        let parsed: ParsedIntent = serde_json::from_str(&raw).expect("core intent schema");
        assert_eq!(parsed.intent, WhatIfIntentKind::Reschedule);
        assert_eq!(parsed.task, TaskId::BladeDelaminationRepair);
        assert_eq!(parsed.site, "hardegsen");
        assert_eq!(
            parsed.target_day,
            Some(datetime("2026-11-21T00:00:00").date())
        );
        assert_eq!(parsed.second_task, None);
    }
}
