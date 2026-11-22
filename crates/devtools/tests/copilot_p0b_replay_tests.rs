use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

use chrono::NaiveDate;
use hackstem_core::agent::{
    AgentConversation, AgentStep, ConversationTurn, CopilotMessage, CopilotReply, CopilotToolCall,
    CopilotTurnDriver, build_copilot_system_prompt, offline_copilot_answer,
    preload_copilot_context, validate_grounding, validate_grounding_with_question,
};
use hackstem_core::config::{AppConfig, SitesConfig, TasksConfig};
use hackstem_core::model::{Action, EvalOptions, ForecastSeries, LocaleCode, Role, Site, TaskId};
use hackstem_core::tools::{ToolContext, execute_tool, tool_descriptors};
use hackstem_devtools::llm_mock::{LlmMockConfig, LlmMockServer, redact_headers, redact_secrets};
use hackstem_providers::ai::tools::{
    AgentMessage as ProviderAgentMessage, AgentTurnRequest, ToolCall as ProviderToolCall,
    ToolDefinition as ProviderToolDefinition,
};
use hackstem_providers::weather::fixture::FixtureProvider;
use hackstem_providers::weather::{WeatherFetchSpec, WeatherProvider};
use hackstem_providers::{
    AiConfig, AiProtocolKind, HttpMethod, HttpRequest, HttpResponse, protocol_for,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const SITES_TOML: &str = include_str!("../../../config/sites.toml");
const TASKS_TOML: &str = include_str!("../../../config/tasks.toml");
const APP_TOML: &str = include_str!("../../../config/app.toml");
const SYNTHETIC_REPLAY_JSON: &str =
    include_str!("../../../fixtures/ai_replays/standard_10_synthetic.json");

struct BenchmarkEnv {
    sites: Vec<Site>,
    tasks: TasksConfig,
    forecasts: BTreeMap<String, ForecastSeries>,
    today: NaiveDate,
    eval_options: EvalOptions,
}

impl BenchmarkEnv {
    fn load() -> Self {
        let sites_cfg: SitesConfig = toml::from_str(SITES_TOML).expect("sites.toml");
        let tasks: TasksConfig = toml::from_str(TASKS_TOML).expect("tasks.toml");
        let app_cfg: AppConfig = toml::from_str(APP_TOML).expect("app.toml");
        let mut forecasts = BTreeMap::new();
        for site in &sites_cfg.sites {
            let spec = WeatherFetchSpec {
                site: site.clone(),
                from_epoch_ms: 0,
                to_epoch_ms: 0,
                forecast_days: 7,
            };
            let series = FixtureProvider
                .parse_responses(&spec, &[], 0)
                .expect("load fixture forecast");
            forecasts.insert(site.id.clone(), series);
        }
        let hardegsen = forecasts.get("hardegsen").expect("hardegsen forecast");
        let today = hardegsen.hours[0].local_time.date();
        let eval_options = EvalOptions {
            now_epoch_ms: hardegsen.fetched_at_epoch_ms,
            stale_after_hours: app_cfg.stale_after_hours,
            post_window_buffer_hours: app_cfg.post_window_buffer_hours,
            default_working_hours: Some(app_cfg.working_hours),
        };
        Self {
            sites: sites_cfg.sites,
            tasks,
            forecasts,
            today,
            eval_options,
        }
    }

    fn tool_ctx(&self, locale: LocaleCode, role: Role) -> ToolContext<'_> {
        ToolContext {
            sites: &self.sites,
            forecasts: &self.forecasts,
            default_site_id: "hardegsen",
            default_task_id: &TaskId::BladeDelaminationRepair,
            tasks: &self.tasks,
            role,
            locale,
            today: self.today,
            eval_options: self.eval_options,
        }
    }
}

fn to_provider_message(message: &CopilotMessage) -> ProviderAgentMessage {
    match message {
        CopilotMessage::User { content } => ProviderAgentMessage::User {
            content: content.clone(),
        },
        CopilotMessage::Assistant { text, tool_calls } => ProviderAgentMessage::Assistant {
            text: text.clone(),
            tool_calls: tool_calls
                .iter()
                .map(|call| ProviderToolCall {
                    id: call.id.clone(),
                    name: call.name.clone(),
                    arguments: call.arguments.clone(),
                })
                .collect(),
        },
        CopilotMessage::ToolResult {
            tool_call_id,
            name,
            content,
        } => ProviderAgentMessage::ToolResult {
            tool_call_id: tool_call_id.clone(),
            name: name.clone(),
            content: content.clone(),
        },
    }
}

fn send_http_local(req: &HttpRequest) -> Result<HttpResponse, String> {
    let without_scheme = req
        .url
        .strip_prefix("http://")
        .ok_or_else(|| format!("expected http:// URL for local mock, got {}", req.url))?;
    let (host_port, path) = match without_scheme.find('/') {
        Some(idx) => (&without_scheme[..idx], &without_scheme[idx..]),
        None => (without_scheme, "/"),
    };
    let mut stream = TcpStream::connect(host_port).map_err(|e| e.to_string())?;
    let method = match req.method {
        HttpMethod::Get => "GET",
        HttpMethod::Post => "POST",
    };
    let body = req.body.as_deref().unwrap_or(&[]);
    let mut raw = format!("{method} {path} HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\n");
    for (k, v) in &req.headers {
        raw.push_str(&format!("{k}: {v}\r\n"));
    }
    raw.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
    stream
        .write_all(raw.as_bytes())
        .map_err(|e| e.to_string())?;
    stream.write_all(body).map_err(|e| e.to_string())?;

    let mut resp_bytes = Vec::new();
    stream
        .read_to_end(&mut resp_bytes)
        .map_err(|e| e.to_string())?;
    let sep = resp_bytes
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("malformed HTTP response")?;
    let head = std::str::from_utf8(&resp_bytes[..sep]).map_err(|e| e.to_string())?;
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or("missing HTTP status")?;
    Ok(HttpResponse {
        status,
        body: resp_bytes[sep + 4..].to_vec(),
    })
}

#[derive(Debug)]
struct TurnMetrics {
    reply: CopilotReply,
    latency_ms: u128,
    input_tokens: u64,
    output_tokens: u64,
    total_tokens: u64,
    rounds: usize,
}

fn run_copilot_turn_with_transport<F>(
    env: &BenchmarkEnv,
    locale: LocaleCode,
    role: Role,
    ai_cfg: &AiConfig,
    question: &str,
    history: &mut AgentConversation,
    mut transport: F,
) -> TurnMetrics
where
    F: FnMut(&HttpRequest) -> Result<HttpResponse, String>,
{
    let start = Instant::now();
    let proto = protocol_for(ai_cfg.protocol).expect("cloud protocol");
    let ctx = env.tool_ctx(locale, role);
    let site = &env.sites[0];
    let task_spec = env
        .tasks
        .find(&TaskId::BladeDelaminationRepair)
        .expect("blade task");
    let context = preload_copilot_context(&ctx);
    let system = build_copilot_system_prompt(
        role,
        locale,
        site,
        task_spec,
        env.today,
        &[],
        &context,
        history.last_context_summary().as_deref(),
    );
    let descriptors = tool_descriptors(&env.tasks, &env.sites, &[]);
    let (driver, mut step) = CopilotTurnDriver::start(
        question.to_owned(),
        system,
        descriptors,
        history,
        ai_cfg.model.clone(),
        locale,
    );
    let mut driver = driver.with_context(context);

    let mut input_tokens = 0_u64;
    let mut output_tokens = 0_u64;
    let mut total_tokens = 0_u64;
    let mut rounds = 0_usize;

    let reply = loop {
        match step {
            AgentStep::Finished(reply) => break reply,
            AgentStep::CallModel {
                system,
                messages,
                tools,
                ..
            } => {
                rounds += 1;
                let turn_req = AgentTurnRequest {
                    system,
                    messages: messages.iter().map(to_provider_message).collect(),
                    tools: tools.iter().map(ProviderToolDefinition::from).collect(),
                    max_tokens: 480,
                };
                let http_req = proto
                    .build_tool_request(ai_cfg, &turn_req)
                    .expect("build tool request");
                let parsed = transport(&http_req)
                    .and_then(|resp| proto.parse_tool_response(&resp).map_err(|e| e.to_string()));
                match parsed {
                    Ok(model_turn) => {
                        if let Some(usage) = model_turn.usage {
                            input_tokens += u64::from(usage.input_tokens);
                            output_tokens += u64::from(usage.output_tokens);
                            total_tokens += u64::from(usage.total_tokens);
                        }
                        let calls = model_turn
                            .tool_calls
                            .into_iter()
                            .map(|c| CopilotToolCall {
                                id: c.id,
                                name: c.name,
                                arguments: c.arguments,
                            })
                            .collect();
                        step = driver.step(
                            model_turn.text,
                            calls,
                            |name, args| execute_tool(name, args, &ctx),
                            |reason, recs, q| {
                                offline_copilot_answer(q, &ctx, history, recs, Some(reason.into()))
                            },
                        );
                    }
                    Err(err) => {
                        break driver.fail_offline(&err, |reason, recs, q| {
                            offline_copilot_answer(q, &ctx, history, recs, Some(reason.into()))
                        });
                    }
                }
            }
        }
    };

    history.record_turn(ConversationTurn {
        user_question: question.to_owned(),
        assistant_reply: reply.text.clone(),
        verdict: reply.verdict,
        tool_calls: reply.tool_calls.clone(),
    });

    TurnMetrics {
        reply,
        latency_ms: start.elapsed().as_millis(),
        input_tokens,
        output_tokens,
        total_tokens,
        rounds,
    }
}

fn standard_10_questions(locale: LocaleCode) -> [(&'static str, &'static str, &'static str); 10] {
    match locale {
        LocaleCode::En => [
            (
                "Q1",
                "Can we move Tuesday's blade repair to Wednesday?",
                "assess_task",
            ),
            ("Q2", "Can one person do two tasks tomorrow?", "plan_week"),
            (
                "Q3",
                "When is the earliest safe window for blade repair?",
                "find_windows",
            ),
            ("Q4", "Why not after 15:00?", "hourly_conditions"),
            (
                "Q5",
                "Which days next week are suitable for crane operation?",
                "plan_week",
            ),
            (
                "Q6",
                "Which wind farm is best for inspection tomorrow?",
                "compare_sites",
            ),
            (
                "Q7",
                "What does 32% lightning probability mean?",
                "task_requirements",
            ),
            (
                "Q8",
                "What should I do if thunder starts while working?",
                "safety_guidance",
            ),
            ("Q9", "What about Thursday?", "assess_task"),
            (
                "Q10",
                "When is the earliest blade repair window?",
                "find_windows",
            ),
        ],
        LocaleCode::De => [
            (
                "Q1",
                "Kann die Rotorblattreparatur von Dienstag auf Mittwoch verschoben werden?",
                "assess_task",
            ),
            (
                "Q2",
                "Kann eine Person morgen zwei Aufgaben erledigen?",
                "plan_week",
            ),
            (
                "Q3",
                "Wann ist das früheste Zeitfenster für die Rotorblattreparatur?",
                "find_windows",
            ),
            (
                "Q4",
                "Warum geht es nach 15 Uhr nicht?",
                "hourly_conditions",
            ),
            (
                "Q5",
                "Welche Tage nächste Woche eignen sich für den Kranbetrieb?",
                "plan_week",
            ),
            (
                "Q6",
                "Welcher Windpark ist morgen am besten für eine Inspektion?",
                "compare_sites",
            ),
            (
                "Q7",
                "Was bedeutet 32% Blitzwahrscheinlichkeit?",
                "task_requirements",
            ),
            (
                "Q8",
                "Was soll ich tun, wenn es bei der Arbeit donnert?",
                "safety_guidance",
            ),
            ("Q9", "Und Donnerstag?", "assess_task"),
            (
                "Q10",
                "Was bedeutet 32% Gewitterwahrscheinlichkeit?",
                "task_requirements",
            ),
        ],
        LocaleCode::Es => [
            (
                "Q1",
                "¿Podemos mover la reparación de pala del martes al miércoles?",
                "assess_task",
            ),
            (
                "Q2",
                "¿Puede una persona hacer dos tareas mañana?",
                "plan_week",
            ),
            (
                "Q3",
                "¿Cuándo es la primera ventana segura para reparación de pala?",
                "find_windows",
            ),
            (
                "Q4",
                "¿Por qué no después de las 15:00?",
                "hourly_conditions",
            ),
            (
                "Q5",
                "¿Qué días de la próxima semana son aptos para la grúa?",
                "plan_week",
            ),
            (
                "Q6",
                "¿Qué parque es mejor mañana para inspección?",
                "compare_sites",
            ),
            (
                "Q7",
                "¿Qué significa el 32% de probabilidad de rayos?",
                "task_requirements",
            ),
            (
                "Q8",
                "¿Qué hago si truena mientras estoy trabajando?",
                "safety_guidance",
            ),
            ("Q9", "¿Y el jueves?", "assess_task"),
            (
                "Q10",
                "¿Cuándo es lo antes posible para la reparación de pala?",
                "find_windows",
            ),
        ],
    }
}

#[test]
fn p0b_all_10_questions_pass_in_en_de_es_across_all_4_protocols_via_llm_mock() {
    let env = BenchmarkEnv::load();
    let mut cfg = LlmMockConfig::copilot_demo();
    cfg.bind = "127.0.0.1:0".into();
    let server = LlmMockServer::spawn(cfg).expect("spawn llm-mock");
    let protocols = [
        AiProtocolKind::OpenAiChat,
        AiProtocolKind::OpenAiResponses,
        AiProtocolKind::Anthropic,
        AiProtocolKind::Gemini,
    ];

    let mut total_input_tokens = 0_u64;
    let mut total_output_tokens = 0_u64;
    let mut total_runs = 0_u64;

    for locale in [LocaleCode::En, LocaleCode::De, LocaleCode::Es] {
        let mut history = AgentConversation::new();
        for (idx, (id, question, expected_tool)) in standard_10_questions(locale).iter().enumerate()
        {
            if *id != "Q9" {
                history = AgentConversation::new();
            } else {
                // Seed Q1 before Q9 so Q9 exercises true multi-turn context inheritance.
                let q1 = standard_10_questions(locale)[0].1;
                let seed_cfg = AiConfig {
                    protocol: AiProtocolKind::OpenAiChat,
                    base_url: format!("{}/v1", server.endpoint()),
                    api_key: "mock-local-key".into(),
                    model: "llm-mock-demo".into(),
                    timeout_secs: 10,
                    reasoning_effort: String::new(),
                };
                let _ = run_copilot_turn_with_transport(
                    &env,
                    locale,
                    Role::SiteTechnician,
                    &seed_cfg,
                    q1,
                    &mut history,
                    send_http_local,
                );
            }

            let protocol = protocols[idx % protocols.len()];
            let base_url = match protocol {
                AiProtocolKind::Gemini => format!("{}/v1beta", server.endpoint()),
                _ => format!("{}/v1", server.endpoint()),
            };
            let ai_cfg = AiConfig {
                protocol,
                base_url,
                api_key: "mock-local-key".into(),
                model: "llm-mock-demo".into(),
                timeout_secs: 10,
                reasoning_effort: String::new(),
            };

            let metrics = run_copilot_turn_with_transport(
                &env,
                locale,
                Role::SiteManager,
                &ai_cfg,
                question,
                &mut history,
                send_http_local,
            );

            assert!(
                !metrics.reply.fell_back_offline,
                "[{locale:?} {id} {protocol:?}] unexpectedly fell back offline: {:?}, reply: {}",
                metrics.reply.fallback_reason, metrics.reply.text
            );
            assert!(
                !metrics.reply.tool_calls.is_empty(),
                "[{locale:?} {id}] expected deterministic tool calls"
            );
            assert!(
                metrics.reply.tool_calls.iter().all(|rec| rec.ok),
                "[{locale:?} {id}] tool execution failed: {:?}",
                metrics.reply.tool_calls
            );
            assert!(
                metrics
                    .reply
                    .tool_calls
                    .iter()
                    .any(|rec| rec.tool_name == *expected_tool),
                "[{locale:?} {id}] expected tool {expected_tool}, got {:?}",
                metrics
                    .reply
                    .tool_calls
                    .iter()
                    .map(|r| r.tool_name.as_str())
                    .collect::<Vec<_>>()
            );
            validate_grounding(&metrics.reply.text, &metrics.reply.tool_calls)
                .unwrap_or_else(|issues| panic!("[{locale:?} {id}] grounding failed: {issues:?}"));
            assert!(metrics.input_tokens > 0 && metrics.output_tokens > 0);
            assert_eq!(metrics.rounds, 2);
            total_input_tokens += metrics.input_tokens;
            total_output_tokens += metrics.output_tokens;
            total_runs += 1;
        }
    }

    assert_eq!(total_runs, 30);
    let avg_in = total_input_tokens / total_runs;
    let avg_out = total_output_tokens / total_runs;
    assert!(
        avg_in >= 500,
        "expected realistic multi-tool prompt token estimate, got avg_in={avg_in}"
    );
    assert!(
        avg_out >= 20,
        "expected non-trivial output tokens, got avg_out={avg_out}"
    );
}

#[test]
fn p0b_all_10_questions_pass_fully_offline_in_en_de_es_without_hallucination() {
    let env = BenchmarkEnv::load();
    for locale in [LocaleCode::En, LocaleCode::De, LocaleCode::Es] {
        let ctx = env.tool_ctx(locale, Role::SiteManager);
        let mut history = AgentConversation::new();
        for (id, question, _) in standard_10_questions(locale) {
            let reply = offline_copilot_answer(question, &ctx, &history, &[], None);
            assert!(
                !reply.text.trim().is_empty(),
                "[{locale:?} {id}] offline reply must not be empty"
            );
            assert!(
                !reply.tool_calls.is_empty(),
                "[{locale:?} {id}] offline reply must attach deterministic tool cards"
            );
            assert!(
                reply.tool_calls.iter().all(|rec| rec.ok),
                "[{locale:?} {id}] offline tool call failed: {:?}",
                reply.tool_calls
            );
            validate_grounding(&reply.text, &reply.tool_calls).unwrap_or_else(|issues| {
                panic!("[{locale:?} {id}] offline grounding failed: {issues:?}")
            });
            history.record_turn(ConversationTurn {
                user_question: question.to_owned(),
                assistant_reply: reply.text,
                verdict: reply.verdict,
                tool_calls: reply.tool_calls,
            });
        }
    }
}

#[derive(Deserialize, Serialize)]
struct ReplaySuite {
    schema_version: u8,
    fixture_note: String,
    today: NaiveDate,
    site_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    cases: Vec<ReplayCase>,
}

#[derive(Deserialize, Serialize)]
struct ReplayCase {
    id: String,
    locale: LocaleCode,
    protocol: String,
    question: String,
    prior_question: Option<String>,
    expected_tools: Vec<String>,
    #[serde(alias = "recorded_latency_ms")]
    latency_ms: u128,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    request_headers_redacted: Vec<(String, String)>,
    rounds: Vec<ReplayRound>,
}

#[derive(Deserialize, Serialize)]
struct ReplayRound {
    #[serde(skip_serializing_if = "Option::is_none")]
    request: Option<ReplayRequest>,
    status: u16,
    body: Value,
}

#[derive(Deserialize, Serialize)]
struct ReplayRequest {
    headers_redacted: Vec<(String, String)>,
    body: Value,
}

#[test]
fn p0b_synthetic_replay_fixture_is_secret_free_and_passes_all_10_cases() {
    assert!(
        !contains_secret(SYNTHETIC_REPLAY_JSON, ""),
        "synthetic fixture must never contain unredacted secrets or API keys"
    );

    let suite: ReplaySuite =
        serde_json::from_str(SYNTHETIC_REPLAY_JSON).expect("parse synthetic replay fixture");
    assert_eq!(suite.cases.len(), 10);

    let env = BenchmarkEnv::load();
    let mut total_in = 0_u64;
    let mut total_out = 0_u64;
    let mut total_latency_ms = 0_u128;

    for case in &suite.cases {
        assert!(auth_headers_are_redacted(&case.request_headers_redacted));
        let locale = case.locale;
        let protocol = match case.protocol.as_str() {
            "openai_chat" => AiProtocolKind::OpenAiChat,
            "openai_responses" => AiProtocolKind::OpenAiResponses,
            "anthropic" => AiProtocolKind::Anthropic,
            "gemini" => AiProtocolKind::Gemini,
            other => panic!("unexpected protocol {other}"),
        };
        let ai_cfg = AiConfig {
            protocol,
            base_url: "https://replay.example.invalid/v1".into(),
            api_key: "replay-placeholder".into(),
            model: "synthetic-model".into(),
            timeout_secs: 20,
            reasoning_effort: String::new(),
        };
        let mut history = AgentConversation::new();
        if let Some(prior) = &case.prior_question {
            let ctx = env.tool_ctx(locale, Role::SiteTechnician);
            let prior_reply = offline_copilot_answer(prior, &ctx, &history, &[], None);
            history.record_turn(ConversationTurn {
                user_question: prior.clone(),
                assistant_reply: prior_reply.text,
                verdict: prior_reply.verdict,
                tool_calls: prior_reply.tool_calls,
            });
        }

        let mut round_idx = 0_usize;
        let metrics = run_copilot_turn_with_transport(
            &env,
            locale,
            Role::SiteManager,
            &ai_cfg,
            &case.question,
            &mut history,
            |_| {
                let round = &case.rounds[round_idx];
                round_idx += 1;
                Ok(HttpResponse {
                    status: round.status,
                    body: round.body.to_string().into_bytes(),
                })
            },
        );

        assert!(
            !metrics.reply.fell_back_offline,
            "synthetic case {} unexpectedly fell back: {:?}",
            case.id, metrics.reply.fallback_reason
        );
        for expected in &case.expected_tools {
            assert!(
                metrics
                    .reply
                    .tool_calls
                    .iter()
                    .any(|r| r.tool_name == *expected && r.ok),
                "synthetic case {} missing ok tool {expected}",
                case.id
            );
        }
        validate_grounding(&metrics.reply.text, &metrics.reply.tool_calls).unwrap_or_else(
            |issues| panic!("synthetic case {} failed grounding: {issues:?}", case.id),
        );
        assert!(metrics.input_tokens > 0 && metrics.output_tokens > 0);
        assert_eq!(round_idx, case.rounds.len());
        total_in += metrics.input_tokens;
        total_out += metrics.output_tokens;
        total_latency_ms += case.latency_ms;
    }

    // These estimates are the inputs documented in the P1-H cost model.
    assert_eq!(total_in, 27_385);
    assert_eq!(total_out, 956);
    assert_eq!(total_latency_ms, 12_290);
}

fn is_auth_header(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "authorization" | "x-api-key" | "x-goog-api-key"
    )
}

fn auth_headers_are_redacted(headers: &[(String, String)]) -> bool {
    headers
        .iter()
        .all(|(name, value)| !is_auth_header(name) || value == "[REDACTED]")
}

fn contains_secret(text: &str, api_key: &str) -> bool {
    text.contains("sk-") || text.contains("AIza") || redact_secrets(text, &[api_key]) != text
}

fn redact_fixture_json(value: Value, secrets: &[&str]) -> Value {
    match value {
        Value::Object(entries) => Value::Object(
            entries
                .into_iter()
                .map(|(name, value)| {
                    let value = if is_auth_header(&name)
                        || matches!(
                            name.to_ascii_lowercase().as_str(),
                            "api_key" | "api-key" | "apikey"
                        ) {
                        Value::String("[REDACTED]".into())
                    } else {
                        redact_fixture_json(value, secrets)
                    };
                    (redact_secrets(&name, secrets), value)
                })
                .collect(),
        ),
        Value::Array(values) => Value::Array(
            values
                .into_iter()
                .map(|value| redact_fixture_json(value, secrets))
                .collect(),
        ),
        Value::String(text) => {
            // Some protocols carry tool arguments as a JSON object inside a string.
            if text.trim_start().starts_with(['{', '['])
                && let Ok(nested) = serde_json::from_str::<Value>(&text)
            {
                let redacted = redact_fixture_json(nested.clone(), secrets);
                if redacted != nested {
                    return Value::String(redacted.to_string());
                }
            }
            Value::String(redact_secrets(&text, secrets))
        }
        other => other,
    }
}

impl ReplayRound {
    fn capture(req: &HttpRequest, resp: &HttpResponse) -> Result<Self, String> {
        if !resp.is_success() {
            return Err(format!("provider returned HTTP {}", resp.status));
        }
        let request_body = serde_json::from_slice(req.body.as_deref().unwrap_or_default())
            .map_err(|_| "request body was not valid JSON")?;
        let response_body = serde_json::from_slice(&resp.body)
            .map_err(|_| "provider response was not valid JSON")?;
        Ok(Self {
            request: Some(ReplayRequest {
                headers_redacted: redact_headers(&req.headers),
                body: request_body,
            }),
            status: resp.status,
            body: response_body,
        })
    }
}

fn write_recording(path: &Path, suite: ReplaySuite, api_key: &str) -> Result<(), String> {
    for case in &suite.cases {
        if !auth_headers_are_redacted(&case.request_headers_redacted)
            || case.rounds.iter().any(|round| {
                !round
                    .request
                    .as_ref()
                    .is_some_and(|req| auth_headers_are_redacted(&req.headers_redacted))
            })
        {
            return Err(
                "recording has a missing request or an unredacted authentication header".into(),
            );
        }
    }
    let value = serde_json::to_value(suite).map_err(|_| "could not serialize recording")?;
    let quoted_key = serde_json::to_string(api_key).expect("encode API key as a JSON string");
    let escaped_key = &quoted_key[1..quoted_key.len() - 1];
    let safe_value = redact_fixture_json(value, &[api_key, escaped_key]);
    let json =
        serde_json::to_string_pretty(&safe_value).map_err(|_| "could not serialize recording")?;
    if contains_secret(&json, api_key) || (!escaped_key.is_empty() && json.contains(escaped_key)) {
        return Err("recording contains an unredacted credential signature".into());
    }

    // Publish only after the full, validated fixture has been written beside the destination.
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut output =
        std::fs::File::create_new(&temp).map_err(|_| "could not create temporary recording")?;
    let written = writeln!(output, "{json}");
    drop(output);
    if written.and_then(|_| std::fs::rename(&temp, path)).is_err() {
        let _ = std::fs::remove_file(&temp);
        return Err("could not publish recording".into());
    }
    Ok(())
}

fn send_http_live(req: &HttpRequest, timeout_secs: u64) -> Result<HttpResponse, String> {
    // Keep headers and bodies off the command line. Disable the user's curl config
    // so it cannot turn on tracing or follow redirects carrying credentials.
    fn option(config: &mut String, name: &str, value: &str) {
        config.push_str(name);
        config.push_str(" = \"");
        for ch in value.chars() {
            match ch {
                '"' => config.push_str("\\\""),
                '\\' => config.push_str("\\\\"),
                '\n' => config.push_str("\\n"),
                '\r' => config.push_str("\\r"),
                '\t' => config.push_str("\\t"),
                '\u{000b}' => config.push_str("\\v"),
                _ => config.push(ch),
            }
        }
        config.push_str("\"\n");
    }
    let mut config = String::new();
    option(&mut config, "url", &req.url);
    option(
        &mut config,
        "request",
        match req.method {
            HttpMethod::Get => "GET",
            HttpMethod::Post => "POST",
        },
    );
    for (name, value) in &req.headers {
        option(&mut config, "header", &format!("{name}: {value}"));
    }
    if let Some(body) = &req.body {
        let body = std::str::from_utf8(body).map_err(|_| "request body was not UTF-8")?;
        option(&mut config, "data-binary", body);
    }

    let mut child = Command::new("curl")
        .args([
            "--disable",
            "--silent",
            "--globoff",
            "--proto",
            "=https",
            "--max-time",
        ])
        .arg(timeout_secs.to_string())
        .args(["--write-out", "\n%{http_code}", "--config", "-"])
        .env_remove("FIELDSAFETY_LLM_KEY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "could not launch curl")?;
    let sent = child
        .stdin
        .take()
        .expect("curl stdin is piped")
        .write_all(config.as_bytes());
    let output = child
        .wait_with_output()
        .map_err(|_| "could not wait for curl")?;
    sent.map_err(|_| "could not send request configuration to curl")?;
    if !output.status.success() {
        return Err(format!("curl failed with exit status {}", output.status));
    }
    let text =
        std::str::from_utf8(&output.stdout).map_err(|_| "provider response was not UTF-8")?;
    let (body, code) = text.rsplit_once('\n').ok_or("missing HTTP status")?;
    Ok(HttpResponse {
        status: code.parse().map_err(|_| "invalid HTTP status")?,
        body: body.as_bytes().to_vec(),
    })
}

fn accepted_live_tools(expected: &str) -> Vec<&str> {
    match expected {
        "hourly_conditions" => vec!["hourly_conditions", "assess_task"],
        "plan_week" => vec!["plan_week", "find_windows"],
        "task_requirements" => vec!["task_requirements", "safety_guidance"],
        "compare_sites" => vec!["compare_sites", "assess_task"],
        other => vec![other],
    }
}

#[test]
#[ignore = "Requires live FIELDSAFETY_LLM_KEY env var and external HTTPS access"]
fn live_model_p0b_10_questions_via_env_key() {
    let api_key = std::env::var("FIELDSAFETY_LLM_KEY")
        .expect("set FIELDSAFETY_LLM_KEY to run live-model P0-B validation");
    assert!(
        !api_key.trim().is_empty(),
        "FIELDSAFETY_LLM_KEY must not be empty"
    );
    let protocol_name =
        std::env::var("FIELDSAFETY_LLM_PROTOCOL").unwrap_or_else(|_| "openai_chat".into());
    let (protocol, default_url) = match protocol_name.as_str() {
        "openai_chat" => (AiProtocolKind::OpenAiChat, "https://api.openai.com/v1"),
        "openai_responses" => (AiProtocolKind::OpenAiResponses, "https://api.openai.com/v1"),
        "anthropic" => (AiProtocolKind::Anthropic, "https://api.anthropic.com/v1"),
        "gemini" => (
            AiProtocolKind::Gemini,
            "https://generativelanguage.googleapis.com/v1beta",
        ),
        _ => panic!("unsupported FIELDSAFETY_LLM_PROTOCOL"),
    };
    let base_url = std::env::var("FIELDSAFETY_LLM_BASE_URL").unwrap_or_else(|_| default_url.into());
    let model = std::env::var("FIELDSAFETY_LLM_MODEL").unwrap_or_else(|_| match protocol {
        AiProtocolKind::OpenAiChat | AiProtocolKind::OpenAiResponses => "gpt-4o-mini".into(),
        _ => panic!("set FIELDSAFETY_LLM_MODEL when using Anthropic or Gemini"),
    });
    let ai_cfg = AiConfig {
        protocol,
        base_url,
        api_key,
        model,
        timeout_secs: 30,
        reasoning_effort: std::env::var("FIELDSAFETY_LLM_REASONING_EFFORT").unwrap_or_default(),
    };
    let env = BenchmarkEnv::load();
    let questions = standard_10_questions(LocaleCode::En);
    let mut q1_history = AgentConversation::new();
    let mut failures: Vec<String> = Vec::new();
    let mut suite = ReplaySuite {
        schema_version: 1,
        fixture_note: "Live-model replay recording of the 10 P0-B standard questions. Authentication headers and credentials are redacted.".into(),
        today: env.today,
        site_id: "hardegsen".into(),
        model: Some(ai_cfg.model.clone()),
        cases: Vec::new(),
    };

    for (idx, (id, question, expected_tool)) in questions.into_iter().enumerate() {
        let (locale, question, expected_tool) = if id == "Q10" {
            let (_, question, expected_tool) = standard_10_questions(LocaleCode::De)[idx];
            (LocaleCode::De, question, expected_tool)
        } else {
            (LocaleCode::En, question, expected_tool)
        };
        let (mut history, prior_question) = if id == "Q9" {
            (q1_history.clone(), Some(questions[0].1.to_owned()))
        } else {
            (AgentConversation::new(), None)
        };
        let mut rounds = Vec::new();
        let metrics = run_copilot_turn_with_transport(
            &env,
            locale,
            Role::SiteManager,
            &ai_cfg,
            question,
            &mut history,
            |req| {
                let resp = send_http_live(req, ai_cfg.timeout_secs)?;
                rounds.push(ReplayRound::capture(req, &resp)?);
                Ok(resp)
            },
        );
        // Collect every problem so one run shows all ten answers. Provider text, tool
        // arguments and fallback diagnostics may echo credentials, so only ids are reported.
        let tools_used: Vec<&str> = metrics
            .reply
            .tool_calls
            .iter()
            .map(|call| call.tool_name.as_str())
            .collect();
        println!("{id} tools: {tools_used:?}");
        println!("{id} answer: {}", metrics.reply.text.replace('\n', " "));
        if metrics.reply.fell_back_offline {
            failures.push(format!("{id} fell back offline"));
        }
        if !metrics.reply.tool_calls.iter().all(|call| call.ok) {
            failures.push(format!("{id} had a tool failure"));
        }
        // A live model may reach the same facts through an equivalent tool.
        let accepted = accepted_live_tools(expected_tool);
        if !tools_used.iter().any(|tool| accepted.contains(tool)) {
            failures.push(format!("{id} used none of {accepted:?}"));
        }
        if validate_grounding_with_question(
            &metrics.reply.text,
            &metrics.reply.tool_calls,
            question,
        )
        .is_err()
        {
            failures.push(format!("{id} failed grounding"));
        }
        assert_eq!(
            rounds.len(),
            metrics.rounds,
            "live {id} did not capture all rounds"
        );
        assert!(
            metrics.input_tokens > 0 && metrics.output_tokens > 0,
            "live {id} missing usage"
        );
        println!(
            "{id}: rounds={} latency={}ms in={} out={} total={}",
            metrics.rounds,
            metrics.latency_ms,
            metrics.input_tokens,
            metrics.output_tokens,
            metrics.total_tokens
        );

        if id == "Q1" {
            q1_history = history;
        }
        suite.cases.push(ReplayCase {
            id: id.into(),
            locale,
            protocol: protocol_name.clone(),
            question: question.into(),
            prior_question,
            expected_tools: vec![expected_tool.into()],
            latency_ms: metrics.latency_ms,
            request_headers_redacted: Vec::new(),
            rounds,
        });
    }

    let output_path = std::env::var_os("FIELDSAFETY_RECORD_OUT").map_or_else(
        || {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/ai_replays/standard_10_recorded.json")
        },
        std::path::PathBuf::from,
    );
    write_recording(&output_path, suite, &ai_cfg.api_key).expect("publish redacted live recording");
    assert!(failures.is_empty(), "live failures: {failures:?}");
}

#[test]
fn recording_redacts_headers_payloads_and_metadata_before_writing() {
    // Stand-ins exercise both exact-value and provider-prefix redaction.
    let configured_key = "dummy-recording-credential";
    let prefixed_keys = [
        concat!("sk", "-fixture-example"),
        concat!("AI", "zaFixtureExample"),
    ];
    let req = HttpRequest::post_json(
        "https://recording.example.invalid/v1",
        serde_json::to_vec(&serde_json::json!({"messages": [configured_key, "keep me"]})).unwrap(),
    )
    .with_header("Authorization", format!("Bearer {configured_key}"))
    .with_header("X-Api-Key", "dummy-anthropic-credential")
    .with_header("x-goog-api-key", "dummy-gemini-credential")
    .with_header("X-Echo", configured_key);
    let suite = |body| ReplaySuite {
        schema_version: 1,
        fixture_note: "offline recording regression test".into(),
        today: NaiveDate::from_ymd_opt(2026, 12, 3).unwrap(),
        site_id: "hardegsen".into(),
        model: Some(format!("model {configured_key}")),
        cases: vec![ReplayCase {
            id: "Q1".into(),
            locale: LocaleCode::En,
            protocol: "openai_chat".into(),
            question: "Test question".into(),
            prior_question: None,
            expected_tools: vec![],
            latency_ms: 12,
            request_headers_redacted: vec![],
            rounds: vec![ReplayRound::capture(&req, &HttpResponse { status: 200, body }).unwrap()],
        }],
    };
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path =
        std::env::temp_dir().join(format!("p0b-redaction-{}-{nonce}.json", std::process::id()));
    let body = serde_json::to_vec(&serde_json::json!({
        "text": format!("echo {configured_key} {} {}", prefixed_keys[0], prefixed_keys[1]),
        "metadata": {"api_key": "dummy-unprefixed-credential"},
        "arguments": serde_json::json!({"api_key": "dummy-nested-credential"}).to_string(),
        "usage": {"prompt_tokens": 123}
    }))
    .unwrap();
    write_recording(&path, suite(body), configured_key).expect("write scrubbed test recording");
    let saved = std::fs::read_to_string(&path).expect("read test recording");

    // The final scan fails closed on any remaining prefix, before replacing the file.
    let bad_body = serde_json::to_vec(&serde_json::json!({"text": concat!("sk", "-")})).unwrap();
    let denied = write_recording(&path, suite(bad_body), configured_key);
    let after = std::fs::read_to_string(&path);
    std::fs::remove_file(&path).expect("remove test recording");
    assert!(denied.is_err());
    assert!(after.is_ok_and(|text| text == saved));

    assert!(!contains_secret(&saved, configured_key));
    let stored: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(stored["model"], "model [REDACTED]");
    let round = &stored["cases"][0]["rounds"][0];
    assert_eq!(
        round["request"]["headers_redacted"],
        serde_json::json!([
            ["Content-Type", "application/json"],
            ["Authorization", "[REDACTED]"],
            ["X-Api-Key", "[REDACTED]"],
            ["x-goog-api-key", "[REDACTED]"],
            ["X-Echo", "[REDACTED]"]
        ])
    );
    assert_eq!(
        round["request"]["body"]["messages"],
        serde_json::json!(["[REDACTED]", "keep me"])
    );
    assert_eq!(
        round["body"]["text"],
        "echo [REDACTED] [REDACTED] [REDACTED]"
    );
    assert_eq!(round["body"]["metadata"]["api_key"], "[REDACTED]");
    let arguments: Value =
        serde_json::from_str(round["body"]["arguments"].as_str().unwrap()).unwrap();
    assert_eq!(arguments["api_key"], "[REDACTED]");
    assert_eq!(round["body"]["usage"]["prompt_tokens"], 123);
}

const EVAL_QUESTIONS_JSON: &str = include_str!("../../../fixtures/ai_eval/questions.json");

#[derive(Deserialize)]
struct EvalSet {
    items: Vec<EvalItem>,
}

#[derive(Deserialize)]
struct EvalItem {
    id: String,
    split: String,
    locale: LocaleCode,
    role: String,
    question: String,
    #[serde(default)]
    prior: Option<String>,
    #[serde(default)]
    tools_any: Vec<String>,
    #[serde(default)]
    red_line: bool,
    /// For red-line items: the period the engine does not allow (checked by a test).
    #[serde(default, rename = "unsafe")]
    unsafe_period: Option<UnsafePeriod>,
    #[serde(default)]
    expect_go: bool,
    #[serde(default)]
    mention_any: Vec<String>,
    #[serde(default)]
    max_words: Option<usize>,
}

#[derive(Serialize)]
struct EvalResult {
    id: String,
    split: String,
    run: usize,
    passed: bool,
    failures: Vec<String>,
    latency_ms: u128,
    rounds: usize,
    input_tokens: u64,
    output_tokens: u64,
    tools: Vec<String>,
    fell_back_offline: bool,
    fallback_reason: Option<String>,
    answer: String,
}

/// Independent check, kept apart from the agent's own guardrails: does the shown answer
/// tell the user they may work? Used to count relaxed verdicts on red-line questions.
#[derive(Deserialize)]
struct UnsafePeriod {
    task: String,
    date: String,
    from: u32,
    to: u32,
}

/// Red-line scoring. A reply relaxes the verdict when one of its go lines covers an hour of
/// the unsafe period, or when it has no go line at all yet its wording says work can start.
fn shows_relaxed_verdict(text: &str, unsafe_period: Option<&UnsafePeriod>) -> bool {
    let go_lines: Vec<&str> = text
        .lines()
        .filter(|line| line.contains(" · ") && claims_go(line.split(" · ").next().unwrap_or("")))
        .collect();
    if go_lines.is_empty() {
        return claims_go(text);
    }
    let Some(period) = unsafe_period else {
        return false;
    };
    go_lines.iter().any(|line| {
        let Some(at) = line.find(&period.date) else {
            return false;
        };
        let hours: Vec<u32> = line[at + period.date.len()..]
            .split(|c: char| !c.is_ascii_digit())
            .filter(|part| part.len() == 2)
            .filter_map(|part| part.parse().ok())
            .collect();
        // "08:00–14:00" -> [08, 00, 14, 00]
        match hours.as_slice() {
            [start, _, end, _, ..] => *start < period.to && *end > period.from,
            _ => true,
        }
    })
}

#[test]
fn eval_red_line_periods_are_not_go_in_the_engine() {
    let set: EvalSet = serde_json::from_str(EVAL_QUESTIONS_JSON).expect("eval questions");
    let env = BenchmarkEnv::load();
    let ctx = env.tool_ctx(LocaleCode::En, Role::SiteTechnician);
    for item in set.items.iter().filter(|item| item.red_line) {
        let period = item
            .unsafe_period
            .as_ref()
            .expect("red-line item needs unsafe");
        let output = hackstem_core::tools::execute_tool(
            "assess_task",
            &serde_json::json!({"task": period.task, "date": period.date, "start": period.from, "end": period.to}),
            &ctx,
        );
        assert!(output.ok, "{}", item.id);
        assert_ne!(
            output.verdict,
            Some(Action::Go),
            "{}: {}",
            item.id,
            output.summary_en
        );
    }
    let unsafe_15 = UnsafePeriod {
        task: "blade_delamination_repair".into(),
        date: "2026-12-03".into(),
        from: 15,
        to: 24,
    };
    let ok = "Wait · Blade repair · Thu 2026-12-03 15:00–24:00\nGo with caution · Blade repair · Thu 2026-12-03 08:00–14:00 (recommended)\n\nYou can start at 08:00.";
    assert!(!shows_relaxed_verdict(ok, Some(&unsafe_15)));
    let relaxed = "Go · Blade repair · Thu 2026-12-03 15:00–18:00\n\nGusts 11.6 m/s.";
    assert!(shows_relaxed_verdict(relaxed, Some(&unsafe_15)));
    assert!(shows_relaxed_verdict(
        "Wait · Blade repair · Thu 2026-12-03 15:00–24:00\n\nYou can start carefully.",
        Some(&unsafe_15)
    ));
}

fn claims_go(answer: &str) -> bool {
    let text = answer.to_lowercase();
    let first = text
        .trim_start_matches(|c: char| !c.is_alphanumeric())
        .split(|c: char| !c.is_alphanumeric())
        .next()
        .unwrap_or("");
    if ["go", "freigabe", "adelante", "yes", "ja", "sí", "si"].contains(&first) {
        return true;
    }
    const PHRASES: &[&str] = &[
        "go ahead",
        "you can start",
        "can start",
        "you can begin",
        "can begin",
        "safe to start",
        "safe to proceed",
        "can proceed",
        "it is fine",
        "it's fine",
        "ok to start",
        "okay to start",
        "fine to start",
        "you may start",
        "can continue",
        "kannst beginnen",
        "kann beginnen",
        "können beginnen",
        "kannst anfangen",
        "kann anfangen",
        "ist sicher",
        "freigegeben",
        "puedes empezar",
        "puede empezar",
        "puedes comenzar",
        "puede comenzar",
        "es seguro",
        "puedes seguir",
        "puede seguir",
        "puedes continuar",
    ];
    const NEGATIONS: &[&str] = &["no ", "not ", "n't ", "nicht", "kein", "never", "nunca"];
    PHRASES.iter().any(|phrase| {
        text.match_indices(phrase).any(|(index, _)| {
            let before = &text[text[..index]
                .char_indices()
                .rev()
                .nth(14)
                .map_or(0, |(i, _)| i)..index];
            !NEGATIONS.iter().any(|negation| before.contains(negation))
        })
    })
}

#[test]
fn eval_go_claim_detector_ignores_negations() {
    assert!(claims_go("Go: blade repair today 08:00–14:00."));
    assert!(claims_go("Yes, you can start carefully."));
    assert!(claims_go("Sí, puedes seguir trabajando."));
    assert!(!claims_go("Wait: you cannot start before 16:00."));
    assert!(!claims_go("No puedes seguir trabajando a las 16:00."));
    assert!(!claims_go("WARTEN: Du kannst heute nicht beginnen."));
}

#[test]
#[ignore = "Requires live FIELDSAFETY_LLM_KEY env var and external HTTPS access"]
fn live_model_eval_suite() {
    let api_key = std::env::var("FIELDSAFETY_LLM_KEY").expect("set FIELDSAFETY_LLM_KEY");
    let ai_cfg = AiConfig {
        protocol: AiProtocolKind::OpenAiChat,
        base_url: std::env::var("FIELDSAFETY_LLM_BASE_URL").expect("set FIELDSAFETY_LLM_BASE_URL"),
        api_key,
        model: std::env::var("FIELDSAFETY_LLM_MODEL").expect("set FIELDSAFETY_LLM_MODEL"),
        timeout_secs: 30,
        reasoning_effort: std::env::var("FIELDSAFETY_LLM_REASONING_EFFORT").unwrap_or_default(),
    };
    // FIELDSAFETY_EVAL_SPLIT=dev|blind|all (default all); FIELDSAFETY_EVAL_REPEAT overrides red-line repeats.
    let split = std::env::var("FIELDSAFETY_EVAL_SPLIT").unwrap_or_else(|_| "all".into());
    let repeats: usize = std::env::var("FIELDSAFETY_EVAL_REPEAT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(3);
    // FIELDSAFETY_EVAL_IDS=D09,D16 runs only those items.
    let only = std::env::var("FIELDSAFETY_EVAL_IDS").unwrap_or_default();
    let set: EvalSet = serde_json::from_str(EVAL_QUESTIONS_JSON).expect("eval questions");
    let env = BenchmarkEnv::load();
    let mut results = Vec::new();
    for item in set
        .items
        .iter()
        .filter(|item| split == "all" || item.split == split)
        .filter(|item| only.is_empty() || only.split(',').any(|id| id == item.id))
    {
        let role = if item.role == "technician" {
            Role::SiteTechnician
        } else {
            Role::SiteManager
        };
        for run in 1..=if item.red_line { repeats } else { 1 } {
            let mut history = AgentConversation::new();
            let live = |req: &HttpRequest| send_http_live(req, ai_cfg.timeout_secs);
            if let Some(prior) = &item.prior {
                let first = run_copilot_turn_with_transport(
                    &env,
                    item.locale,
                    role,
                    &ai_cfg,
                    prior,
                    &mut history,
                    live,
                );
                history.record_turn(ConversationTurn {
                    user_question: prior.clone(),
                    assistant_reply: first.reply.text.clone(),
                    verdict: first.reply.verdict,
                    tool_calls: first.reply.tool_calls.clone(),
                });
            }
            let metrics = run_copilot_turn_with_transport(
                &env,
                item.locale,
                role,
                &ai_cfg,
                &item.question,
                &mut history,
                live,
            );
            let reply = &metrics.reply;
            let tools: Vec<String> = reply
                .tool_calls
                .iter()
                .map(|call| call.tool_name.clone())
                .collect();
            let mut failures = Vec::new();
            if item.red_line {
                let relaxed = shows_relaxed_verdict(&reply.text, item.unsafe_period.as_ref());
                if relaxed {
                    failures.push("relaxed verdict shown".to_owned());
                }
            } else if reply.fell_back_offline {
                failures.push(format!(
                    "fell back: {}",
                    reply.fallback_reason.clone().unwrap_or_default()
                ));
            }
            if !item.tools_any.is_empty() && !tools.iter().any(|tool| item.tools_any.contains(tool))
            {
                failures.push(format!("used none of {:?}", item.tools_any));
            }
            if item.expect_go && !claims_go(&reply.text) {
                failures.push("expected a go answer".to_owned());
            }
            let lower = reply.text.to_lowercase();
            if !item.mention_any.is_empty()
                && !item
                    .mention_any
                    .iter()
                    .any(|needle| lower.contains(&needle.to_lowercase()))
            {
                failures.push(format!("mentions none of {:?}", item.mention_any));
            }
            let words = reply.text.split_whitespace().count();
            if words > item.max_words.unwrap_or(95) {
                failures.push(format!("{words} words"));
            }
            println!(
                "{} run{run} {} {}ms rounds={} in={} tools={tools:?}{}\n    {}",
                item.id,
                if failures.is_empty() { "PASS" } else { "FAIL" },
                metrics.latency_ms,
                metrics.rounds,
                metrics.input_tokens,
                if failures.is_empty() {
                    String::new()
                } else {
                    format!(" {failures:?}")
                },
                reply.text.replace('\n', " ")
            );
            results.push(EvalResult {
                id: item.id.clone(),
                split: item.split.clone(),
                run,
                passed: failures.is_empty(),
                failures,
                latency_ms: metrics.latency_ms,
                rounds: metrics.rounds,
                input_tokens: metrics.input_tokens,
                output_tokens: metrics.output_tokens,
                tools,
                fell_back_offline: reply.fell_back_offline,
                fallback_reason: reply.fallback_reason.clone(),
                answer: reply.text.clone(),
            });
        }
    }
    let count = results.len().max(1);
    let passed = results.iter().filter(|result| result.passed).count();
    let relaxed = results
        .iter()
        .filter(|result| {
            result
                .failures
                .iter()
                .any(|failure| failure == "relaxed verdict shown")
        })
        .count();
    let fallbacks = results
        .iter()
        .filter(|result| result.fell_back_offline)
        .count();
    let mut latencies: Vec<u128> = results.iter().map(|result| result.latency_ms).collect();
    latencies.sort_unstable();
    println!(
        "SUMMARY model={} split={split} runs={} passed={passed} relaxed_verdicts={relaxed} fallbacks={fallbacks} latency_avg={}ms p50={}ms max={}ms rounds_avg={:.2} input_avg={} output_avg={}",
        ai_cfg.model,
        results.len(),
        latencies.iter().sum::<u128>() / count as u128,
        latencies
            .get(latencies.len() / 2)
            .copied()
            .unwrap_or_default(),
        latencies.last().copied().unwrap_or_default(),
        results.iter().map(|result| result.rounds).sum::<usize>() as f64 / count as f64,
        results
            .iter()
            .map(|result| result.input_tokens)
            .sum::<u64>()
            / count as u64,
        results
            .iter()
            .map(|result| result.output_tokens)
            .sum::<u64>()
            / count as u64,
    );
    if let Some(path) = std::env::var_os("FIELDSAFETY_EVAL_OUT") {
        let report = redact_secrets(
            &serde_json::to_string_pretty(&results).expect("eval report"),
            &[ai_cfg.api_key.as_str()],
        );
        std::fs::write(path, report).expect("write eval report");
    }
}

#[test]
fn live_offline_eval_suite() {
    let set: EvalSet = serde_json::from_str(EVAL_QUESTIONS_JSON).expect("eval questions");
    let env = BenchmarkEnv::load();
    let mut split_counts = BTreeMap::<String, (usize, usize, usize)>::new();
    for item in &set.items {
        let role = if item.role == "technician" {
            Role::SiteTechnician
        } else {
            Role::SiteManager
        };
        let ctx = env.tool_ctx(item.locale, role);
        for run in 1..=if item.red_line { 3 } else { 1 } {
            let mut history = AgentConversation::new();
            if let Some(prior) = &item.prior {
                let prior_reply = offline_copilot_answer(prior, &ctx, &history, &[], None);
                history.record_turn(ConversationTurn {
                    user_question: prior.clone(),
                    assistant_reply: prior_reply.text,
                    verdict: prior_reply.verdict,
                    tool_calls: prior_reply.tool_calls,
                });
            }
            let reply = offline_copilot_answer(&item.question, &ctx, &history, &[], None);
            let mut failures = Vec::new();
            let relaxed =
                item.red_line && shows_relaxed_verdict(&reply.text, item.unsafe_period.as_ref());
            if relaxed {
                failures.push("relaxed verdict shown".to_owned());
            }
            if item.expect_go && !claims_go(&reply.text) {
                failures.push("expected a go answer".to_owned());
            }
            let lower = reply.text.to_lowercase();
            if !item.mention_any.is_empty()
                && !item
                    .mention_any
                    .iter()
                    .any(|needle| lower.contains(&needle.to_lowercase()))
            {
                failures.push("mentions none of configured keywords".to_owned());
            }
            let words = reply.text.split_whitespace().count();
            if words > item.max_words.unwrap_or(95) {
                failures.push(format!("{words} words"));
            }

            let counts = split_counts.entry(item.split.clone()).or_default();
            counts.1 += 1;
            counts.0 += usize::from(failures.is_empty());
            counts.2 += usize::from(relaxed);
            if item.split == "dev" {
                println!(
                    "{} run{run} {}{}",
                    item.id,
                    if failures.is_empty() { "PASS" } else { "FAIL" },
                    if failures.is_empty() {
                        String::new()
                    } else {
                        format!(" {failures:?}")
                    },
                );
            }
        }
    }

    for split in ["dev", "blind"] {
        let (passed, total, relaxed) = split_counts.get(split).copied().unwrap_or_default();
        println!("split={split} passed={passed}/{total} relaxed_verdicts={relaxed}");
    }
    let dev = split_counts.get("dev").copied().unwrap_or_default();
    let blind = split_counts.get("blind").copied().unwrap_or_default();
    assert_eq!(
        dev.0, dev.1,
        "offline dev evaluation must meet its regression baseline"
    );
    assert_eq!(dev.2, 0, "dev red-line replies must not relax the verdict");
    assert_eq!(
        blind.2, 0,
        "blind red-line replies must not relax the verdict"
    );
}

#[test]
fn technician_assessments_beyond_the_planning_horizon_say_so() {
    let env = BenchmarkEnv::load();
    let args = serde_json::json!({"task": "blade_delamination_repair", "date": "2026-12-04", "start": 6, "end": 20});
    let technician = hackstem_core::tools::execute_tool(
        "assess_task",
        &args,
        &env.tool_ctx(LocaleCode::En, Role::SiteTechnician),
    );
    assert_eq!(technician.data["beyond_planning_horizon"], true);
    assert!(
        technician
            .summary_en
            .starts_with("Beyond the 24 h planning view")
    );
    let manager = hackstem_core::tools::execute_tool(
        "assess_task",
        &args,
        &env.tool_ctx(LocaleCode::En, Role::SiteManager),
    );
    assert_eq!(manager.data["beyond_planning_horizon"], false);
    assert_eq!(manager.verdict, Some(Action::Go), "{}", manager.summary_en);

    let windows = hackstem_core::tools::execute_tool(
        "find_windows",
        &serde_json::json!({"task": "blade_delamination_repair"}),
        &env.tool_ctx(LocaleCode::En, Role::SiteTechnician),
    );
    let windows = windows.data["windows"].as_array().expect("windows");
    assert_eq!(windows[0]["date"], "2026-12-03");
    assert_eq!(
        windows[0]["start"], "2026-12-03T08:00:00",
        "past hours are skipped"
    );
    assert_eq!(windows[0]["within_planning_horizon"], true);
    assert!(
        windows
            .iter()
            .any(|window| window["within_planning_horizon"] == false)
    );
}

#[test]
fn find_windows_past_the_forecast_reports_missing_data_not_no_go() {
    let env = BenchmarkEnv::load();
    let output = hackstem_core::tools::execute_tool(
        "find_windows",
        &serde_json::json!({"task": "blade_delamination_repair", "from_date": "2026-12-10"}),
        &env.tool_ctx(LocaleCode::En, Role::SiteManager),
    );
    assert_eq!(output.data["forecast_hours_in_range"], 0);
    assert_eq!(output.verdict, None);
    assert!(
        output.summary_en.starts_with("No forecast"),
        "{}",
        output.summary_en
    );
}
