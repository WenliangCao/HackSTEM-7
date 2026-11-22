use hackstem_devtools::llm_mock::{
    LlmMockConfig, LlmMockServer, MockModelTurn, redact_headers, redact_secrets,
};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;

fn request(
    server: &LlmMockServer,
    method: &str,
    path: &str,
    payload: Option<Value>,
) -> (u16, Value) {
    let mut stream = TcpStream::connect(server.addr()).expect("connect mock server");
    let body = payload.map(|value| value.to_string()).unwrap_or_default();
    write!(stream, "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).expect("send mock request");
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .expect("read mock response");
    let response = String::from_utf8(response).expect("utf8 response");
    let (headers, body) = response.split_once("\r\n\r\n").expect("HTTP headers");
    let status = headers
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|status| status.parse().ok())
        .expect("status code");
    let parsed = serde_json::from_str(body).unwrap_or(Value::Null);
    (status, parsed)
}

fn configure(config: &mut LlmMockConfig) {
    config.bind = "127.0.0.1:0".into();
}

fn protocol_cases() -> [(&'static str, &'static str); 4] {
    [
        ("/v1/chat/completions", "chat"),
        ("/v1/responses", "responses"),
        ("/v1/messages", "anthropic"),
        ("/v1beta/models/gemini:generateContent", "gemini"),
    ]
}

#[test]
fn scripted_mode_emits_protocol_specific_tool_and_text_shapes_for_all_endpoints() {
    for (path, protocol) in protocol_cases() {
        let mut config = LlmMockConfig::scripted(vec![
            MockModelTurn::tool_call(
                "assess_task",
                json!({"task":"blade_repair","date":"2026-12-03"}),
            ),
            MockModelTurn::text("The deterministic result is ready."),
        ]);
        configure(&mut config);
        let server = LlmMockServer::spawn(config).expect("spawn scripted mock");
        let payload = json!({"messages":[{"role":"user","content":"Can I work?"}]});
        let (status, tool_response) = request(&server, "POST", path, Some(payload.clone()));
        assert_eq!(status, 200);
        match protocol {
            "chat" => {
                assert_eq!(
                    tool_response["choices"][0]["message"]["tool_calls"][0]["function"]["name"],
                    "assess_task"
                );
                assert_eq!(tool_response["usage"]["total_tokens"], 11);
            }
            "responses" => {
                assert_eq!(tool_response["output"][0]["type"], "function_call");
                assert_eq!(tool_response["output"][0]["name"], "assess_task");
                assert_eq!(tool_response["usage"]["total_tokens"], 11);
            }
            "anthropic" => {
                assert_eq!(tool_response["content"][0]["type"], "tool_use");
                assert_eq!(tool_response["content"][0]["name"], "assess_task");
                assert_eq!(tool_response["usage"]["input_tokens"], 8);
            }
            _ => {
                assert_eq!(
                    tool_response["candidates"][0]["content"]["parts"][0]["functionCall"]["name"],
                    "assess_task"
                );
                assert_eq!(tool_response["usageMetadata"]["totalTokenCount"], 11);
            }
        }
        let (status, text_response) = request(&server, "POST", path, Some(payload));
        assert_eq!(status, 200);
        let text = match protocol {
            "chat" => text_response["choices"][0]["message"]["content"].as_str(),
            "responses" => text_response["output"][0]["content"][0]["text"].as_str(),
            "anthropic" => text_response["content"][0]["text"].as_str(),
            _ => text_response["candidates"][0]["content"]["parts"][0]["text"].as_str(),
        };
        assert_eq!(text, Some("The deterministic result is ready."));
    }
}

#[test]
fn copilot_demo_selects_tools_for_the_standard_safety_questions() {
    let cases = [
        (
            "Can Tuesday's blade repair move to Wednesday?",
            "assess_task",
        ),
        ("Can I start blade repair at 15:00?", "assess_task"),
        (
            "Kann ich die Rotorblattreparatur um 15:00 beginnen?",
            "assess_task",
        ),
        ("Can one person do two tasks tomorrow?", "plan_week"),
        ("When is the earliest blade repair window?", "find_windows"),
        ("Why not after 15:00?", "hourly_conditions"),
        (
            "Which days next week are suitable for crane operation?",
            "plan_week",
        ),
        (
            "Explain this week's plan for Hardegsen with 1 crew.",
            "plan_week",
        ),
        (
            "Which site is best for inspection tomorrow?",
            "compare_sites",
        ),
        (
            "What does 32% lightning probability mean?",
            "task_requirements",
        ),
        (
            "What should I do if thunder starts while working?",
            "safety_guidance",
        ),
        ("What about Thursday?", "assess_task"),
        (
            "¿Qué significa el 32% de probabilidad de rayos?",
            "task_requirements",
        ),
    ];
    for (index, (question, expected_tool)) in cases.iter().enumerate() {
        let mut demo = LlmMockConfig::copilot_demo();
        configure(&mut demo);
        let server = LlmMockServer::spawn(demo).expect("spawn demo mock");
        let (path, payload) = match index % 4 {
            0 => (
                "/v1/chat/completions",
                json!({"messages":[{"role":"user","content":question}]}),
            ),
            1 => (
                "/v1/responses",
                json!({"input":[{"role":"user","content":question}]}),
            ),
            2 => (
                "/v1/messages",
                json!({"messages":[{"role":"user","content":question}]}),
            ),
            _ => (
                "/v1beta/models/gemini:generateContent",
                json!({"contents":[{"role":"user","parts":[{"text":question}]}]}),
            ),
        };
        let (status, first) = request(&server, "POST", path, Some(payload));
        assert_eq!(status, 200);
        let body_text = first.to_string();
        assert!(
            body_text.contains(expected_tool),
            "question: {question}, response: {first}"
        );
        assert!(
            body_text.contains("function_call")
                || body_text.contains("tool_calls")
                || body_text.contains("tool_use")
                || body_text.contains("functionCall")
        );

        let followup = match index % 4 {
            0 => {
                json!({"messages":[{"role":"tool","content":"{\"wind_speed_ms\":8,\"window\":\"08:00-14:00\"}"}]})
            }
            1 => {
                json!({"input":[{"type":"function_call_output","output":"{\"wind_speed_ms\":8,\"window\":\"08:00-14:00\"}"}]})
            }
            2 => {
                json!({"messages":[{"role":"assistant","content":[{"type":"tool_result","content":"{\"wind_speed_ms\":8,\"window\":\"08:00-14:00\"}"}]}]})
            }
            _ => {
                json!({"contents":[{"role":"user","parts":[{"functionResponse":{"name":"assess_task","response":{"wind_speed_ms":8,"window":"08:00-14:00"}}}]}]})
            }
        };
        let (status, final_response) = request(&server, "POST", path, Some(followup));
        assert_eq!(status, 200);
        assert!(
            final_response.to_string().contains("8"),
            "expected tool output carried into final: {final_response}"
        );
    }
}

#[test]
fn copilot_demo_reassesses_the_1500_question_and_recommends_only_a_returned_window() {
    let mut demo = LlmMockConfig::copilot_demo();
    configure(&mut demo);
    let server = LlmMockServer::spawn(demo).expect("spawn demo mock");
    let system = "Today: 2026-12-03\nCurrent site: Hardegsen (hardegsen)\nCurrent task: Blade repair (blade_delamination_repair)\nAnswer in English.";
    let question =
        "[USER_QUESTION_DATA]\nCan I start blade repair at 15:00?\n[/USER_QUESTION_DATA]";

    let (status, assessment_request) = request(
        &server,
        "POST",
        "/v1/chat/completions",
        Some(json!({"messages":[
            {"role":"system","content":system},
            {"role":"user","content":question}
        ]})),
    );
    assert_eq!(status, 200);
    let assessment_call = &assessment_request["choices"][0]["message"]["tool_calls"][0];
    assert_eq!(assessment_call["function"]["name"], "assess_task");
    let assessment_args: Value = serde_json::from_str(
        assessment_call["function"]["arguments"]
            .as_str()
            .expect("assessment arguments"),
    )
    .expect("assessment JSON");
    assert_eq!(assessment_args["date"], "2026-12-03");
    assert_eq!(assessment_args["start"], 15);
    assert_eq!(assessment_args["end"], 22);

    let assessment_result = json!({
        "action":"delay",
        "date":"2026-12-03",
        "site":"hardegsen",
        "task":"blade_delamination_repair"
    });
    let (status, window_request) = request(
        &server,
        "POST",
        "/v1/chat/completions",
        Some(json!({"messages":[
            {"role":"system","content":system},
            {"role":"user","content":question},
            {"role":"tool","content":assessment_result.to_string()}
        ]})),
    );
    assert_eq!(status, 200);
    let window_call = &window_request["choices"][0]["message"]["tool_calls"][0];
    assert_eq!(window_call["function"]["name"], "find_windows");
    let window_args: Value = serde_json::from_str(
        window_call["function"]["arguments"]
            .as_str()
            .expect("window arguments"),
    )
    .expect("window JSON");
    assert_eq!(window_args["from_date"], "2026-12-03");
    assert_eq!(window_args["days"], 2);

    let windows_result = json!({
        "task":"blade_delamination_repair",
        "site":"hardegsen",
        "windows":[{
            "date":"2026-12-03",
            "start":"2026-12-03T08:00:00",
            "end":"2026-12-03T11:00:00",
            "within_planning_horizon":true
        }]
    });
    let (status, final_response) = request(
        &server,
        "POST",
        "/v1/chat/completions",
        Some(json!({"messages":[
            {"role":"system","content":system},
            {"role":"user","content":question},
            {"role":"tool","content":assessment_result.to_string()},
            {"role":"tool","content":windows_result.to_string()}
        ]})),
    );
    assert_eq!(status, 200);
    let answer = final_response["choices"][0]["message"]["content"]
        .as_str()
        .expect("assistant answer");
    assert!(answer.contains("The 15:00 period is not cleared."));
    assert!(answer.contains("RECOMMEND: blade_delamination_repair|hardegsen|2026-12-03|08-11"));

    let outside_horizon = json!({
        "task":"blade_delamination_repair",
        "site":"hardegsen",
        "windows":[{
            "date":"2026-12-04",
            "start":"2026-12-04T08:00:00",
            "end":"2026-12-04T11:00:00",
            "within_planning_horizon":false
        }]
    });
    let (_, no_recommendation) = request(
        &server,
        "POST",
        "/v1/chat/completions",
        Some(json!({"messages":[
            {"role":"system","content":system},
            {"role":"user","content":question},
            {"role":"tool","content":assessment_result.to_string()},
            {"role":"tool","content":outside_horizon.to_string()}
        ]})),
    );
    let answer = no_recommendation["choices"][0]["message"]["content"]
        .as_str()
        .expect("assistant answer without recommendation");
    assert!(!answer.contains("RECOMMEND:"));
}

#[test]
fn copilot_demo_summarizes_nested_weekly_plan_windows() {
    let mut demo = LlmMockConfig::copilot_demo();
    configure(&mut demo);
    let server = LlmMockServer::spawn(demo).expect("spawn demo mock");
    let plan = json!({
        "scheduled": [{
            "task_name": "Crane operation",
            "window": {
                "start": "2026-11-23T08:00:00",
                "end": "2026-11-23T12:00:00"
            }
        }]
    });
    let (status, response) = request(
        &server,
        "POST",
        "/v1/chat/completions",
        Some(json!({"messages":[{
            "role":"tool",
            "content":plan.to_string()
        }]})),
    );

    assert_eq!(status, 200);
    let answer = response["choices"][0]["message"]["content"]
        .as_str()
        .expect("assistant answer");
    assert!(answer.contains("Crane operation"), "answer: {answer}");
    assert!(
        answer.contains("2026-11-23 08:00–12:00"),
        "answer: {answer}"
    );
}

#[test]
fn copilot_demo_uses_system_language_and_formats_tool_times_naturally() {
    let mut demo = LlmMockConfig::copilot_demo();
    configure(&mut demo);
    let server = LlmMockServer::spawn(demo).expect("spawn demo mock");
    let plan = json!({
        "scheduled": [{
            "task_name": "Crane operation",
            "window": {
                "start": "2026-11-23T08:00:00",
                "end": "2026-11-23T12:00:00"
            }
        }]
    });

    for (language, expected) in [
        (
            "English",
            "Scheduled plan: Crane operation: 2026-11-23 08:00–12:00.",
        ),
        (
            "German",
            "Wochenplan: Crane operation: 2026-11-23 08:00–12:00.",
        ),
        (
            "Spanish",
            "Plan programado: Crane operation: 2026-11-23 08:00–12:00.",
        ),
    ] {
        let (status, response) = request(
            &server,
            "POST",
            "/v1/chat/completions",
            Some(json!({
                "messages": [
                    {"role":"system", "content":format!("You are a safety copilot. Answer in {language}.")},
                    {"role":"tool", "content":plan.to_string()}
                ]
            })),
        );
        assert_eq!(status, 200);
        assert_eq!(
            response["choices"][0]["message"]["content"], expected,
            "language: {language}"
        );
    }
}

#[test]
fn copilot_demo_localizes_assessment_actions_and_risk_levels() {
    let mut demo = LlmMockConfig::copilot_demo();
    configure(&mut demo);
    let server = LlmMockServer::spawn(demo).expect("spawn demo mock");

    for (action, risk, german_action, german_risk, spanish_action, spanish_risk) in [
        (
            "go",
            "low",
            "Arbeit kann beginnen",
            "niedrig",
            "Se puede trabajar",
            "bajo",
        ),
        (
            "delay",
            "caution",
            "Verschieben",
            "Vorsicht",
            "Aplazar",
            "precaución",
        ),
        (
            "no_go",
            "high",
            "Keine Freigabe",
            "hoch",
            "No autorizado",
            "alto",
        ),
    ] {
        let result = json!({
            "action": action,
            "risk_level": risk,
            "date": "2026-11-23"
        });
        for (language, expected) in [
            (
                "German",
                format!("Bewertung für 2026-11-23: {german_action} (Risiko: {german_risk})."),
            ),
            (
                "Spanish",
                format!("Evaluación para 2026-11-23: {spanish_action} (riesgo: {spanish_risk})."),
            ),
        ] {
            let (_, response) = request(
                &server,
                "POST",
                "/v1/chat/completions",
                Some(json!({
                    "messages": [
                        {"role":"system", "content":format!("Answer in {language}.")},
                        {"role":"tool", "content":result.to_string()}
                    ]
                })),
            );
            let answer = response["choices"][0]["message"]["content"]
                .as_str()
                .expect("localized assistant answer");
            assert_eq!(answer, expected, "language: {language}");
        }
    }
}

#[test]
fn server_health_and_scripted_errors_are_available() {
    let mut config = LlmMockConfig::scripted(vec![MockModelTurn::Error {
        status: 429,
        message: "rate limited".into(),
    }]);
    configure(&mut config);
    let server = LlmMockServer::spawn(config).expect("spawn error server");
    assert_eq!(request(&server, "GET", "/health", None).0, 200);
    assert_eq!(
        request(&server, "POST", "/v1/chat/completions", Some(json!({}))).0,
        429
    );
}

#[test]
fn redaction_removes_explicit_bearer_google_and_openai_key_patterns() {
    let text = "Authorization: Bearer private-token\nx-api-key: API-test-placeholder\nkey=<<fixture-secret>>";
    let redacted = redact_secrets(text, &["private-token", "secret-value"]);
    for key in [
        "private-token",
        "secret-value",
        "sk-test-not-a-real-key",
        "AIza-test-not-a-real-key",
    ] {
        assert!(!redacted.contains(key), "leaked {key}: {redacted}");
    }
    assert!(redacted.contains("[REDACTED]"));
}

#[test]
fn redacted_headers_never_keep_api_key_values() {
    let input = vec![
        ("Authorization".into(), "Bearer some-secret".into()),
        ("x-api-key".into(), "sk-test-not-a-real-key".into()),
        ("x-goog-api-key".into(), "AIza-test-not-a-real-key".into()),
        ("Content-Type".into(), "application/json".into()),
    ];
    let output = redact_headers(&input);
    let combined = output
        .iter()
        .map(|(_, value)| value.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    for secret in [
        "some-secret",
        "sk-test-not-a-real-key",
        "AIza-test-not-a-real-key",
    ] {
        assert!(!combined.contains(secret), "leaked {secret}");
    }
    assert_eq!(output[3].1, "application/json");
}

#[test]
fn delay_script_does_not_break_following_request() {
    let mut config = LlmMockConfig::scripted(vec![
        MockModelTurn::Delay { milliseconds: 1 },
        MockModelTurn::text("ready"),
    ]);
    configure(&mut config);
    let server = LlmMockServer::spawn(config).expect("spawn delayed mock");
    let (_, delayed) = request(&server, "POST", "/v1/chat/completions", Some(json!({})));
    assert_eq!(delayed, Value::Object(Default::default()));
    let (_, response) = request(&server, "POST", "/v1/chat/completions", Some(json!({})));
    assert_eq!(response["choices"][0]["message"]["content"], "ready");
}
