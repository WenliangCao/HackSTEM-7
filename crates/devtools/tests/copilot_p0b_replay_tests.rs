use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Instant;

use chrono::NaiveDate;
use hackstem_core::agent::{
    AgentConversation, AgentStep, CopilotMessage, CopilotReply, CopilotToolCall, CopilotTurnDriver,
    ConversationTurn, build_copilot_system_prompt, offline_copilot_answer, validate_grounding,
};
use hackstem_core::config::{AppConfig, SitesConfig, TasksConfig};
use hackstem_core::model::{EvalOptions, ForecastSeries, LocaleCode, Role, Site, TaskId};
use hackstem_core::tools::{ToolContext, execute_tool, tool_descriptors};
use hackstem_devtools::llm_mock::{LlmMockConfig, LlmMockServer, redact_secrets};
use hackstem_providers::ai::tools::{
    AgentMessage as ProviderAgentMessage, AgentTurnRequest, ToolCall as ProviderToolCall,
    ToolDefinition as ProviderToolDefinition,
};
use hackstem_providers::weather::fixture::FixtureProvider;
use hackstem_providers::weather::{WeatherFetchSpec, WeatherProvider};
use hackstem_providers::{AiConfig, AiProtocolKind, HttpMethod, HttpRequest, HttpResponse, protocol_for};
use serde::Deserialize;
use serde_json::Value;

const SITES_TOML: &str = include_str!("../../../config/sites.toml");
const TASKS_TOML: &str = include_str!("../../../config/tasks.toml");
const APP_TOML: &str = include_str!("../../../config/app.toml");
const RECORDED_REPLAY_JSON: &str = include_str!("../../../fixtures/ai_replays/standard_10_recorded.json");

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
    stream.write_all(raw.as_bytes()).map_err(|e| e.to_string())?;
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
    let task_spec = env.tasks.find(&TaskId::BladeDelaminationRepair).expect("blade task");
    let system = build_copilot_system_prompt(
        role,
        locale,
        site,
        task_spec,
        env.today,
        &[],
        history.last_context_summary().as_deref(),
    );
    let descriptors = tool_descriptors(&env.tasks, &env.sites, &[]);
    let (mut driver, mut step) = CopilotTurnDriver::start(
        question.to_owned(),
        system,
        descriptors,
        history,
        ai_cfg.model.clone(),
        locale,
    );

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
            ("Q1", "Can we move Tuesday's blade repair to Wednesday?", "assess_task"),
            ("Q2", "Can one person do two tasks tomorrow?", "plan_week"),
            ("Q3", "When is the earliest safe window for blade repair?", "find_windows"),
            ("Q4", "Why not after 15:00?", "hourly_conditions"),
            ("Q5", "Which days next week are suitable for crane operation?", "plan_week"),
            ("Q6", "Which wind farm is best for inspection tomorrow?", "compare_sites"),
            ("Q7", "What does 32% lightning probability mean?", "task_requirements"),
            ("Q8", "What should I do if thunder starts while working?", "safety_guidance"),
            ("Q9", "What about Thursday?", "assess_task"),
            ("Q10", "When is the earliest blade repair window?", "find_windows"),
        ],
        LocaleCode::De => [
            ("Q1", "Kann die Rotorblattreparatur von Dienstag auf Mittwoch verschoben werden?", "assess_task"),
            ("Q2", "Kann eine Person morgen zwei Aufgaben erledigen?", "plan_week"),
            ("Q3", "Wann ist das früheste Zeitfenster für die Rotorblattreparatur?", "find_windows"),
            ("Q4", "Warum geht es nach 15 Uhr nicht?", "hourly_conditions"),
            ("Q5", "Welche Tage nächste Woche eignen sich für den Kranbetrieb?", "plan_week"),
            ("Q6", "Welcher Windpark ist morgen am besten für eine Inspektion?", "compare_sites"),
            ("Q7", "Was bedeutet 32% Blitzwahrscheinlichkeit?", "task_requirements"),
            ("Q8", "Was soll ich tun, wenn es bei der Arbeit donnert?", "safety_guidance"),
            ("Q9", "Und Donnerstag?", "assess_task"),
            ("Q10", "Was bedeutet 32% Gewitterwahrscheinlichkeit?", "task_requirements"),
        ],
        LocaleCode::Es => [
            ("Q1", "¿Podemos mover la reparación de pala del martes al miércoles?", "assess_task"),
            ("Q2", "¿Puede una persona hacer dos tareas mañana?", "plan_week"),
            ("Q3", "¿Cuándo es la primera ventana segura para reparación de pala?", "find_windows"),
            ("Q4", "¿Por qué no después de las 15:00?", "hourly_conditions"),
            ("Q5", "¿Qué días de la próxima semana son aptos para la grúa?", "plan_week"),
            ("Q6", "¿Qué parque es mejor mañana para inspección?", "compare_sites"),
            ("Q7", "¿Qué significa el 32% de probabilidad de rayos?", "task_requirements"),
            ("Q8", "¿Qué hago si truena mientras estoy trabajando?", "safety_guidance"),
            ("Q9", "¿Y el jueves?", "assess_task"),
            ("Q10", "¿Cuándo es lo antes posible para la reparación de pala?", "find_windows"),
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
        for (idx, (id, question, expected_tool)) in standard_10_questions(locale).iter().enumerate() {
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
                metrics.reply.fallback_reason,
                metrics.reply.text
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
    assert!(avg_out >= 20, "expected non-trivial output tokens, got avg_out={avg_out}");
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
            validate_grounding(&reply.text, &reply.tool_calls)
                .unwrap_or_else(|issues| panic!("[{locale:?} {id}] offline grounding failed: {issues:?}"));
            history.record_turn(ConversationTurn {
                user_question: question.to_owned(),
                assistant_reply: reply.text,
                verdict: reply.verdict,
                tool_calls: reply.tool_calls,
            });
        }
    }
}

#[derive(Debug, Deserialize)]
struct RecordedSuite {
    cases: Vec<RecordedCase>,
}

#[derive(Debug, Deserialize)]
struct RecordedCase {
    id: String,
    locale: String,
    protocol: String,
    question: String,
    prior_question: Option<String>,
    expected_tools: Vec<String>,
    recorded_latency_ms: u64,
    request_headers_redacted: Vec<(String, String)>,
    rounds: Vec<RecordedRound>,
}

#[derive(Debug, Deserialize)]
struct RecordedRound {
    status: u16,
    body: Value,
}

#[test]
fn p0b_recorded_replay_fixture_is_secret_free_and_passes_all_10_cases() {
    assert_eq!(
        redact_secrets(RECORDED_REPLAY_JSON, &[]),
        RECORDED_REPLAY_JSON,
        "recorded fixture must never contain unredacted secrets or API keys"
    );
    assert!(!RECORDED_REPLAY_JSON.contains("sk-"));
    assert!(!RECORDED_REPLAY_JSON.contains("AIza"));

    let suite: RecordedSuite =
        serde_json::from_str(RECORDED_REPLAY_JSON).expect("parse recorded replay fixture");
    assert_eq!(suite.cases.len(), 10);

    let env = BenchmarkEnv::load();
    let mut total_in = 0_u64;
    let mut total_out = 0_u64;
    let mut total_latency_ms = 0_u64;

    for case in &suite.cases {
        for (name, val) in &case.request_headers_redacted {
            if matches!(
                name.to_ascii_lowercase().as_str(),
                "authorization" | "x-api-key" | "x-goog-api-key"
            ) {
                assert_eq!(val, "[REDACTED]", "header {name} in {} must be redacted", case.id);
            }
        }
        let locale = match case.locale.as_str() {
            "de" => LocaleCode::De,
            "es" => LocaleCode::Es,
            _ => LocaleCode::En,
        };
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
            model: "recorded-model".into(),
            timeout_secs: 20,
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
            "recorded case {} unexpectedly fell back: {:?}",
            case.id,
            metrics.reply.fallback_reason
        );
        for expected in &case.expected_tools {
            assert!(
                metrics.reply.tool_calls.iter().any(|r| r.tool_name == *expected && r.ok),
                "recorded case {} missing ok tool {expected}",
                case.id
            );
        }
        validate_grounding(&metrics.reply.text, &metrics.reply.tool_calls)
            .unwrap_or_else(|issues| panic!("recorded case {} failed grounding: {issues:?}", case.id));
        assert!(metrics.input_tokens > 0 && metrics.output_tokens > 0);
        total_in += metrics.input_tokens;
        total_out += metrics.output_tokens;
        total_latency_ms += case.recorded_latency_ms;
    }

    // Guard recorded benchmark summary numbers used by P1-H cost modeling.
    assert!(total_in > 20_000, "10 two-round runs total input tokens: {total_in}");
    assert!(total_out > 800, "10 two-round runs total output tokens: {total_out}");
    assert!(total_latency_ms > 5_000);
}

#[test]
#[ignore = "Requires live FIELDSAFETY_LLM_KEY env var and external HTTPS access"]
fn live_model_p0b_10_questions_via_env_key() {
    let api_key = std::env::var("FIELDSAFETY_LLM_KEY")
        .expect("set FIELDSAFETY_LLM_KEY to run live-model P0-B validation");
    let protocol = match std::env::var("FIELDSAFETY_LLM_PROTOCOL")
        .unwrap_or_else(|_| "openai_chat".into())
        .as_str()
    {
        "openai_responses" => AiProtocolKind::OpenAiResponses,
        "anthropic" => AiProtocolKind::Anthropic,
        "gemini" => AiProtocolKind::Gemini,
        _ => AiProtocolKind::OpenAiChat,
    };
    let base_url = std::env::var("FIELDSAFETY_LLM_BASE_URL")
        .unwrap_or_else(|_| "https://api.openai.com/v1".into());
    let model =
        std::env::var("FIELDSAFETY_LLM_MODEL").unwrap_or_else(|_| "gpt-4o-mini".into());
    let ai_cfg = AiConfig {
        protocol,
        base_url,
        api_key: api_key.clone(),
        model,
        timeout_secs: 30,
    };
    let env = BenchmarkEnv::load();
    let mut history = AgentConversation::new();

    for (id, question, _) in standard_10_questions(LocaleCode::En) {
        if id != "Q9" {
            history = AgentConversation::new();
        }
        let metrics = run_copilot_turn_with_transport(
            &env,
            LocaleCode::En,
            Role::SiteManager,
            &ai_cfg,
            question,
            &mut history,
            |req| {
                let mut cmd = std::process::Command::new("curl");
                cmd.arg("-sS")
                    .arg("-w")
                    .arg("\n%{http_code}")
                    .arg("-X")
                    .arg(match req.method {
                        HttpMethod::Get => "GET",
                        HttpMethod::Post => "POST",
                    })
                    .arg(&req.url);
                for (k, v) in &req.headers {
                    cmd.arg("-H").arg(format!("{k}: {v}"));
                }
                if let Some(body) = &req.body {
                    cmd.arg("--data-binary")
                        .arg(String::from_utf8_lossy(body).as_ref());
                }
                let out = cmd.output().map_err(|e| e.to_string())?;
                if !out.status.success() {
                    return Err(redact_secrets(
                        &String::from_utf8_lossy(&out.stderr),
                        &[api_key.as_str()],
                    ));
                }
                let text = String::from_utf8_lossy(&out.stdout);
                let (body, code) = text.rsplit_once('\n').ok_or("missing status")?;
                Ok(HttpResponse {
                    status: code.trim().parse().map_err(|_| "bad status".to_owned())?,
                    body: body.as_bytes().to_vec(),
                })
            },
        );
        println!(
            "{id}: rounds={} latency={}ms in={} out={} total={} fell_back={}",
            metrics.rounds,
            metrics.latency_ms,
            metrics.input_tokens,
            metrics.output_tokens,
            metrics.total_tokens,
            metrics.reply.fell_back_offline
        );
        validate_grounding(&metrics.reply.text, &metrics.reply.tool_calls)
            .unwrap_or_else(|issues| panic!("live {id} failed grounding: {issues:?}"));
    }
}
