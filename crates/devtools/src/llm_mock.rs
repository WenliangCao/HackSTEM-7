//! Local HTTP mock for exercising supported LLM request and response protocols.

use chrono::{
    Datelike, Duration as ChronoDuration, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Weekday,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MockToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MockModelTurn {
    ToolCalls {
        calls: Vec<MockToolCall>,
        text: Option<String>,
    },
    Text(String),
    Error {
        status: u16,
        message: String,
    },
    Delay {
        milliseconds: u64,
    },
}

impl MockModelTurn {
    pub fn tool_call(name: impl Into<String>, arguments: Value) -> Self {
        Self::ToolCalls {
            calls: vec![MockToolCall {
                id: "call_1".into(),
                name: name.into(),
                arguments,
            }],
            text: None,
        }
    }
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }
    pub fn tool_calls(calls: Vec<MockToolCall>) -> Self {
        Self::ToolCalls { calls, text: None }
    }
}

#[derive(Debug, Clone)]
enum MockMode {
    Scripted(Arc<Mutex<VecDeque<MockModelTurn>>>),
    Demo,
}

#[derive(Debug, Clone)]
pub struct LlmMockConfig {
    pub bind: String,
    mode: MockMode,
}

impl LlmMockConfig {
    pub fn scripted(steps: Vec<MockModelTurn>) -> Self {
        Self {
            bind: "127.0.0.1:8788".into(),
            mode: MockMode::Scripted(Arc::new(Mutex::new(steps.into()))),
        }
    }
    pub fn copilot_demo() -> Self {
        Self {
            bind: "127.0.0.1:8788".into(),
            mode: MockMode::Demo,
        }
    }
}

impl Default for LlmMockConfig {
    fn default() -> Self {
        Self::copilot_demo()
    }
}

pub struct LlmMockServer {
    addr: SocketAddr,
    shutdown: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl LlmMockServer {
    pub fn spawn(config: LlmMockConfig) -> Result<Self, String> {
        let listener = TcpListener::bind(&config.bind).map_err(|error| error.to_string())?;
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let addr = listener.local_addr().map_err(|error| error.to_string())?;
        let shutdown = Arc::new(AtomicBool::new(false));
        let thread_shutdown = Arc::clone(&shutdown);
        let thread = thread::spawn(move || {
            let mut workers = Vec::new();
            while !thread_shutdown.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let config = config.clone();
                        workers.push(thread::spawn(move || handle_connection(stream, config)));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5))
                    }
                    Err(_) => break,
                }
            }
            for worker in workers {
                let _ = worker.join();
            }
        });
        Ok(Self {
            addr,
            shutdown,
            thread: Some(thread),
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
    pub fn endpoint(&self) -> String {
        format!("http://{}", self.addr)
    }
    pub fn stop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(self.addr);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for LlmMockServer {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn redact_secrets(text: &str, extra_secrets: &[&str]) -> String {
    let mut output = text.to_owned();
    if let Ok(key) = std::env::var("FIELDSAFETY_LLM_KEY")
        && !key.is_empty()
    {
        output = output.replace(&key, "[REDACTED]");
    }
    for secret in extra_secrets {
        if !secret.is_empty() {
            output = output.replace(secret, "[REDACTED]");
        }
    }
    output = redact_header_values(&output);
    redact_key_tokens(&output)
}

pub fn redact_headers(headers: &[(String, String)]) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|(name, value)| {
            let normalized = name.to_ascii_lowercase();
            let value = if matches!(
                normalized.as_str(),
                "authorization" | "x-api-key" | "x-goog-api-key"
            ) {
                "[REDACTED]".to_owned()
            } else {
                redact_secrets(value, &[])
            };
            (name.clone(), value)
        })
        .collect()
}

fn redact_header_values(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let (prefix, rest) = if let Some((name, value)) = line.split_once(':') {
            if matches!(
                name.trim().to_ascii_lowercase().as_str(),
                "authorization" | "x-api-key" | "x-goog-api-key"
            ) {
                let newline = if value.ends_with('\n') { "\n" } else { "" };
                output.push_str(name);
                output.push_str(": [REDACTED]");
                output.push_str(newline);
                continue;
            }
            ("", line)
        } else {
            ("", line)
        };
        output.push_str(prefix);
        output.push_str(rest);
    }
    output
}

fn redact_key_tokens(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut result = String::with_capacity(text.len());
    let mut index = 0;
    while index < bytes.len() {
        let start = index;
        let sk = bytes.get(index..index + 3) == Some(b"sk-");
        let google = bytes.get(index..index + 4) == Some(b"AIza");
        if sk || google {
            let prefix_len = if sk { 3 } else { 4 };
            let mut end = index + prefix_len;
            while bytes
                .get(end)
                .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(*byte, b'_' | b'-'))
            {
                end += 1;
            }
            if end > index + prefix_len {
                result.push_str("[REDACTED]");
                index = end;
                continue;
            }
        }
        let character = text[index..].chars().next().unwrap_or_default();
        result.push(character);
        index += character.len_utf8();
        if index == start {
            break;
        }
    }
    result
}

type Request = (String, String, Vec<(String, String)>, Vec<u8>);

fn handle_connection(mut stream: TcpStream, config: LlmMockConfig) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let Ok((method, path, _headers, body)) = read_request(&mut stream) else {
        return;
    };
    if method == "GET" && path == "/health" {
        return write_response(&mut stream, 200, "application/json", br#"{"status":"ok"}"#);
    }
    if method != "POST" {
        return write_response(
            &mut stream,
            405,
            "application/json",
            br#"{"error":"method not allowed"}"#,
        );
    }
    let endpoint = protocol(&path);
    let Ok(request) = serde_json::from_slice::<Value>(&body) else {
        return write_response(
            &mut stream,
            400,
            "application/json",
            br#"{"error":"invalid json"}"#,
        );
    };
    let (turn, is_demo) = match &config.mode {
        MockMode::Scripted(queue) => (
            queue
                .lock()
                .ok()
                .and_then(|mut queue| queue.pop_front())
                .unwrap_or_else(|| MockModelTurn::Error {
                    status: 500,
                    message: "script exhausted".into(),
                }),
            false,
        ),
        MockMode::Demo => (demo_turn(&request), true),
    };
    match turn {
        MockModelTurn::Error { status, message } => write_response(
            &mut stream,
            status,
            "application/json",
            &json!({"error":{"message":message}})
                .to_string()
                .into_bytes(),
        ),
        MockModelTurn::Delay { milliseconds } => {
            thread::sleep(Duration::from_millis(milliseconds));
            write_response(&mut stream, 200, "application/json", b"{}");
        }
        _ => {
            let body = response_body(endpoint, turn, is_demo.then_some(body.len()));
            write_response(
                &mut stream,
                200,
                "application/json",
                body.to_string().as_bytes(),
            );
        }
    }
}

#[derive(Clone, Copy)]
enum Protocol {
    OpenAiChat,
    OpenAiResponses,
    Anthropic,
    Gemini,
}

fn protocol(path: &str) -> Protocol {
    if path.contains("/chat/completions") {
        Protocol::OpenAiChat
    } else if path.contains("/responses") {
        Protocol::OpenAiResponses
    } else if path.contains("/messages") {
        Protocol::Anthropic
    } else {
        Protocol::Gemini
    }
}

fn response_body(
    protocol: Protocol,
    turn: MockModelTurn,
    demo_request_bytes: Option<usize>,
) -> Value {
    let (input_tokens, output_tokens) = match demo_request_bytes {
        Some(req_bytes) => {
            let est_out_bytes = match &turn {
                MockModelTurn::Text(text) => text.len(),
                MockModelTurn::ToolCalls { calls, text } => {
                    text.as_deref().map_or(0, str::len)
                        + calls
                            .iter()
                            .map(|c| c.name.len() + c.arguments.to_string().len() + 24)
                            .sum::<usize>()
                }
                _ => 12,
            };
            let input = (req_bytes / 4).max(8) as u64;
            let output = (est_out_bytes / 4).max(16) as u64;
            (input, output)
        }
        None => (8, 3),
    };
    let total_tokens = input_tokens + output_tokens;
    match protocol {
        Protocol::OpenAiChat => match turn {
            MockModelTurn::ToolCalls { calls, text } => {
                json!({"id":"chatcmpl-mock","object":"chat.completion","choices":[{"index":0,"message":{"role":"assistant","content":text,"tool_calls":calls.iter().map(|call| json!({"id":call.id,"type":"function","function":{"name":call.name,"arguments":call.arguments.to_string()}})).collect::<Vec<_>>()},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":input_tokens,"completion_tokens":output_tokens,"total_tokens":total_tokens}})
            }
            MockModelTurn::Text(text) => {
                json!({"id":"chatcmpl-mock","choices":[{"index":0,"message":{"role":"assistant","content":text},"finish_reason":"stop"}],"usage":{"prompt_tokens":input_tokens,"completion_tokens":output_tokens,"total_tokens":total_tokens}})
            }
            _ => json!({}),
        },
        Protocol::OpenAiResponses => match turn {
            MockModelTurn::ToolCalls { calls, text } => {
                let mut output = Vec::new();
                for call in calls {
                    output.push(json!({"type":"function_call","call_id":call.id,"name":call.name,"arguments":call.arguments.to_string()}));
                }
                if let Some(text) = text {
                    output.push(json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":text}]}));
                }
                json!({"id":"resp_mock","object":"response","status":"completed","output":output,"usage":{"input_tokens":input_tokens,"output_tokens":output_tokens,"total_tokens":total_tokens}})
            }
            MockModelTurn::Text(text) => {
                json!({"id":"resp_mock","object":"response","status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":text}]}],"usage":{"input_tokens":input_tokens,"output_tokens":output_tokens,"total_tokens":total_tokens}})
            }
            _ => json!({}),
        },
        Protocol::Anthropic => match turn {
            MockModelTurn::ToolCalls { calls, text } => {
                let mut content = Vec::new();
                if let Some(text) = text {
                    content.push(json!({"type":"text","text":text}));
                }
                for call in calls {
                    content.push(json!({"type":"tool_use","id":call.id,"name":call.name,"input":call.arguments}));
                }
                json!({"id":"msg_mock","type":"message","role":"assistant","model":"mock","content":content,"stop_reason":"tool_use","usage":{"input_tokens":input_tokens,"output_tokens":output_tokens}})
            }
            MockModelTurn::Text(text) => {
                json!({"id":"msg_mock","type":"message","role":"assistant","model":"mock","content":[{"type":"text","text":text}],"stop_reason":"end_turn","usage":{"input_tokens":input_tokens,"output_tokens":output_tokens}})
            }
            _ => json!({}),
        },
        Protocol::Gemini => match turn {
            MockModelTurn::ToolCalls { calls, text } => {
                let mut parts = Vec::new();
                if let Some(text) = text {
                    parts.push(json!({"text":text}));
                }
                for call in calls {
                    parts.push(json!({"functionCall":{"name":call.name,"args":call.arguments}}));
                }
                json!({"candidates":[{"content":{"role":"model","parts":parts},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":input_tokens,"candidatesTokenCount":output_tokens,"totalTokenCount":total_tokens}})
            }
            MockModelTurn::Text(text) => {
                json!({"candidates":[{"content":{"role":"model","parts":[{"text":text}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":input_tokens,"candidatesTokenCount":output_tokens,"totalTokenCount":total_tokens}})
            }
            _ => json!({}),
        },
    }
}

fn demo_turn(request: &Value) -> MockModelTurn {
    let (system_text, latest_user, latest_tool_results) = extract_turn_context(request);
    let locale = detect_locale(&system_text, &latest_user);
    let today = extract_today(&system_text)
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(2026, 12, 3).expect("valid date"));
    let site =
        extract_paren_id(&system_text, "Current site:").unwrap_or_else(|| "hardegsen".into());
    let default_task = extract_paren_id(&system_text, "Current task:")
        .unwrap_or_else(|| "blade_delamination_repair".into());
    if is_blade_repair_1500_question(&latest_user)
        && let Some(turn) =
            recommendation_followup(&latest_tool_results, locale, &site, &default_task, today)
    {
        return turn;
    }
    if !latest_tool_results.is_empty() {
        return MockModelTurn::Text(summarize_tool_results(
            &latest_tool_results,
            &latest_user,
            locale,
        ));
    }
    let tomorrow = today + ChronoDuration::days(1);
    let question = if latest_user.is_empty() {
        request.to_string().to_ascii_lowercase()
    } else {
        latest_user.to_ascii_lowercase()
    };
    let calls = if has_any(
        &question,
        &[
            "32%",
            "32 percent",
            "32 prozent",
            "32 por ciento",
            "gewitter",
            "lightning",
            "blitz",
            "rayos",
            "rayo",
            "relámpago",
            "relampago",
            "雷电",
            "雷",
        ],
    ) && has_any(
        &question,
        &[
            "mean",
            "bedeutet",
            "significa",
            "meaning",
            "was bedeutet",
            "什么意思",
        ],
    ) {
        vec![
            tool_call("task_requirements", json!({"task": default_task})),
            tool_call(
                "hourly_conditions",
                json!({"site": site, "date": today.to_string(), "metrics":["lightning_probability_pct"]}),
            ),
        ]
    } else if is_blade_repair_1500_question(&question) {
        vec![tool_call(
            "assess_task",
            json!({"task": default_task, "site": site, "date": today.to_string(), "start": 15, "end": 22}),
        )]
    } else if has_any(
        &question,
        &[
            "while working",
            "during work",
            "bei der arbeit",
            "während der arbeit",
            "waehrend der arbeit",
            "trabajando",
            "durante el trabajo",
            "donnert",
            "truena",
            "正在作业",
            "打雷了",
            "thunderstorm",
            "thunder",
            "blitz",
            "tormenta eléctrica",
            "tormenta electrica",
        ],
    ) {
        vec![tool_call(
            "safety_guidance",
            json!({"hazard":"thunderstorm", "locale": locale}),
        )]
    } else if has_any(
        &question,
        &[
            "which site",
            "which wind farm",
            "welcher windpark",
            "welcher standort",
            "welche site",
            "qué parque",
            "que parque",
            "qué sitio",
            "que sitio",
            "哪个风场",
        ],
    ) {
        vec![tool_call(
            "compare_sites",
            json!({"task":"tower_nacelle_inspection", "date": tomorrow.to_string()}),
        )]
    } else if has_any(
        &question,
        &[
            "this week's plan",
            "this weeks plan",
            "wochenplan",
            "plan semanal",
            "next week",
            "nächste woche",
            "naechste woche",
            "la próxima semana",
            "la proxima semana",
            "próxima semana",
            "proxima semana",
            "下周",
        ],
    ) {
        vec![tool_call(
            "plan_week",
            json!({"tasks":["crane_operation"], "site": site, "crew_size": 1, "from_date": today.to_string(), "days": 7}),
        )]
    } else if has_any(
        &question,
        &[
            "15:00", "15.00", "15 uhr", "15 点", "15点", "15 h", "las 15",
        ],
    ) {
        vec![tool_call(
            "hourly_conditions",
            json!({"site": site, "date": today.to_string(), "task": default_task, "start_hour": 15, "end_hour": 22}),
        )]
    } else if has_any(
        &question,
        &[
            "two tasks",
            "zwei aufgaben",
            "dos tareas",
            "两项任务",
            "一人明天",
            "one person",
            "eine person",
            "una persona",
        ],
    ) || has_any(
        &question,
        &["person tomorrow", "person morgen", "persona mañana"],
    ) {
        vec![tool_call(
            "plan_week",
            json!({"tasks":["blade_delamination_repair","tower_nacelle_inspection"], "site": site, "crew_size": 1, "from_date": tomorrow.to_string(), "days": 1}),
        )]
    } else if has_any(
        &question,
        &["thursday", "donnerstag", "jueves", "周四", "thu"],
    ) && has_any(
        &question,
        &["what about", "und", "y el", "那", "follow", "?"],
    ) {
        let thursday = next_weekday_or_same(today, Weekday::Thu);
        vec![tool_call(
            "assess_task",
            json!({"task": default_task, "site": site, "date": thursday.to_string(), "start": 8, "end": 16}),
        )]
    } else if has_any(&question, &["tuesday", "dienstag", "martes", "周二"])
        && has_any(
            &question,
            &["wednesday", "mittwoch", "miércoles", "miercoles", "周三"],
        )
    {
        let wednesday = next_weekday_within_horizon(today, Weekday::Wed);
        vec![tool_call(
            "assess_task",
            json!({"task": default_task, "site": site, "date": wednesday.to_string(), "start": 8, "end": 16}),
        )]
    } else if has_any(
        &question,
        &[
            "earliest",
            "früh",
            "frueh",
            "lo antes",
            "primera",
            "antes posible",
            "早",
        ],
    ) || has_any(
        &question,
        &[
            "blade repair",
            "blattreparatur",
            "rotorblattreparatur",
            "reparación de pala",
            "reparacion de pala",
            "修复",
        ],
    ) {
        vec![tool_call(
            "find_windows",
            json!({"task":"blade_delamination_repair", "site": site, "from_date": today.to_string(), "days": 7}),
        )]
    } else {
        vec![tool_call(
            "assess_task",
            json!({"task": default_task, "site": site, "date": tomorrow.to_string(), "start": 8, "end": 16}),
        )]
    };
    MockModelTurn::tool_calls(calls)
}

fn is_blade_repair_1500_question(question: &str) -> bool {
    let question = question.to_lowercase();
    has_any(
        &question,
        &["15:00", "15.00", "15 uhr", "15 h", "las 15", "a las 15"],
    ) && has_any(
        &question,
        &[
            "blade repair",
            "blade-repair",
            "blattreparatur",
            "rotorblattreparatur",
            "reparación de pala",
            "reparacion de pala",
        ],
    )
}

fn recommendation_followup(
    tool_results: &[String],
    locale: &str,
    default_site: &str,
    default_task: &str,
    today: NaiveDate,
) -> Option<MockModelTurn> {
    let parsed: Vec<Value> = tool_results
        .iter()
        .filter_map(|raw| serde_json::from_str(raw).ok())
        .collect();

    if let Some(windows_result) = parsed
        .iter()
        .rev()
        .find(|result| result["windows"].is_array())
    {
        let recommendation = windows_result["windows"]
            .as_array()?
            .iter()
            .find(|window| window["within_planning_horizon"] == true)
            .and_then(|window| {
                recommendation_from_window(
                    window,
                    windows_result["task"].as_str()?,
                    windows_result["site"].as_str()?,
                )
            });
        let body = match locale {
            "de" => {
                "Der Zeitraum ab 15:00 Uhr ist nicht freigegeben. Das geprüfte Alternativfenster steht oben."
            }
            "es" => {
                "El periodo de las 15:00 no está autorizado. La alternativa verificada aparece arriba."
            }
            _ => "The 15:00 period is not cleared. The verified alternative is shown above.",
        };
        return Some(MockModelTurn::text(match recommendation {
            Some(spec) => format!("{body}\nRECOMMEND: {spec}"),
            None => match locale {
                "de" => "Der Zeitraum ab 15:00 Uhr ist nicht freigegeben. Im geprüften Prognosezeitraum wurde kein verifiziertes Alternativfenster gefunden.".into(),
                "es" => "El periodo de las 15:00 no está autorizado. No se encontró una alternativa verificada en el pronóstico consultado.".into(),
                _ => "The 15:00 period is not cleared. No verified alternative was found in the checked forecast.".into(),
            },
        }));
    }

    let assessment = parsed
        .iter()
        .rev()
        .find(|result| result.get("action").is_some())?;
    let task = assessment["task"].as_str().unwrap_or(default_task);
    let site = assessment["site"].as_str().unwrap_or(default_site);
    let from_date = assessment["date"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| today.to_string());
    Some(MockModelTurn::tool_call(
        "find_windows",
        json!({"task": task, "site": site, "from_date": from_date, "days": 2}),
    ))
}

fn recommendation_from_window(window: &Value, task: &str, site: &str) -> Option<String> {
    let date = window["date"].as_str()?;
    let start = window["start"].as_str()?;
    let end = window["end"].as_str()?;
    let (start_date, start_time) = date_and_time(start)?;
    let (end_date, end_time) = date_and_time(end)?;
    if start_date != date {
        return None;
    }
    let start_hour = NaiveTime::parse_from_str(&start_time, "%H:%M").ok()?.hour();
    let end_hour = if end_date == date {
        NaiveTime::parse_from_str(&end_time, "%H:%M").ok()?.hour()
    } else if end_date
        == (NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()? + ChronoDuration::days(1)).to_string()
        && end_time == "00:00"
    {
        24
    } else {
        return None;
    };
    if start_hour >= end_hour {
        return None;
    }
    Some(format!(
        "{task}|{site}|{date}|{start_hour:02}-{end_hour:02}"
    ))
}

fn extract_turn_context(request: &Value) -> (String, String, Vec<String>) {
    let mut system = String::new();
    let mut latest_user = String::new();
    let mut tool_results_since_user = Vec::new();

    if let Some(sys) = request.get("system").and_then(Value::as_str) {
        system.push_str(sys);
    }
    if let Some(inst) = request.get("instructions").and_then(Value::as_str) {
        system.push_str(inst);
    }
    if let Some(sys_parts) = request
        .get("systemInstruction")
        .and_then(|v| v.get("parts"))
        .and_then(Value::as_array)
    {
        for part in sys_parts {
            if let Some(text) = part.get("text").and_then(Value::as_str) {
                system.push_str(text);
            }
        }
    }

    if let Some(messages) = request.get("messages").and_then(Value::as_array) {
        for msg in messages {
            let role = msg.get("role").and_then(Value::as_str).unwrap_or("");
            if role == "system" {
                if let Some(text) = msg.get("content").and_then(Value::as_str) {
                    system.push_str(text);
                }
            } else if role == "tool" {
                if let Some(content) = msg.get("content").and_then(Value::as_str) {
                    tool_results_since_user.push(content.to_owned());
                }
            } else if let Some(blocks) = msg.get("content").and_then(Value::as_array) {
                let mut found_tool_result = false;
                let mut user_text = String::new();
                for block in blocks {
                    if block.get("type").and_then(Value::as_str) == Some("tool_result") {
                        found_tool_result = true;
                        if let Some(content) = block.get("content") {
                            tool_results_since_user.push(match content {
                                Value::String(s) => s.clone(),
                                other => other.to_string(),
                            });
                        }
                    } else if let Some(text) = block.get("text").and_then(Value::as_str) {
                        user_text.push_str(text);
                    }
                }
                if role == "user" && !found_tool_result && !user_text.is_empty() {
                    latest_user = user_text;
                    tool_results_since_user.clear();
                }
            } else if role == "user"
                && let Some(text) = msg.get("content").and_then(Value::as_str)
            {
                latest_user = text.to_owned();
                tool_results_since_user.clear();
            }
        }
    } else if let Some(items) = request.get("input").and_then(Value::as_array) {
        for item in items {
            if item.get("type").and_then(Value::as_str) == Some("function_call_output") {
                if let Some(output) = item.get("output") {
                    tool_results_since_user.push(match output {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    });
                }
            } else if item.get("role").and_then(Value::as_str) == Some("user")
                && let Some(text) = item.get("content").and_then(Value::as_str)
            {
                latest_user = text.to_owned();
                tool_results_since_user.clear();
            }
        }
    } else if let Some(contents) = request.get("contents").and_then(Value::as_array) {
        for content in contents {
            let role = content.get("role").and_then(Value::as_str).unwrap_or("");
            let Some(parts) = content.get("parts").and_then(Value::as_array) else {
                continue;
            };
            let mut found_fn_resp = false;
            let mut user_text = String::new();
            for part in parts {
                if let Some(resp) = part.get("functionResponse") {
                    found_fn_resp = true;
                    let inner = resp.get("response").unwrap_or(resp);
                    tool_results_since_user.push(inner.to_string());
                } else if let Some(text) = part.get("text").and_then(Value::as_str) {
                    user_text.push_str(text);
                }
            }
            if role == "user" && !found_fn_resp && !user_text.is_empty() {
                latest_user = user_text;
                tool_results_since_user.clear();
            }
        }
    }

    (system, latest_user, tool_results_since_user)
}

fn extract_today(system: &str) -> Option<NaiveDate> {
    let idx = system.find("Today:")?;
    let rest = system[idx + "Today:".len()..].trim_start();
    let date_str = rest.get(..10)?;
    NaiveDate::parse_from_str(date_str, "%Y-%m-%d").ok()
}

fn extract_paren_id(system: &str, prefix: &str) -> Option<String> {
    let idx = system.find(prefix)?;
    let rest = &system[idx + prefix.len()..];
    let line = rest.lines().next()?;
    let open = line.find('(')?;
    let after_open = &line[open + 1..];
    let close = after_open.find(')')?;
    if close > 0 {
        Some(after_open[..close].trim().to_owned())
    } else {
        None
    }
}

fn detect_locale(system: &str, question: &str) -> &'static str {
    let question = question.to_lowercase();
    if system.contains("Answer in German") || system.contains("Respond in German") {
        "de"
    } else if system.contains("Answer in Spanish") || system.contains("Respond in Spanish") {
        "es"
    } else if system.contains("Answer in English") || system.contains("Respond in English") {
        "en"
    } else if has_any(
        &question,
        &[
            "dienstag",
            "mittwoch",
            "donnerstag",
            "kann ich",
            "beginnen",
            "reparatur",
            "blatt",
            "welcher",
            "bedeutet",
            "woche",
        ],
    ) {
        "de"
    } else if has_any(
        &question,
        &[
            "miércoles",
            "miercoles",
            "jueves",
            "qué",
            "significa",
            "semana",
            "mañana",
        ],
    ) {
        "es"
    } else {
        "en"
    }
}

fn next_weekday_or_same(today: NaiveDate, target: Weekday) -> NaiveDate {
    let diff = (target.num_days_from_monday() as i64
        - today.weekday().num_days_from_monday() as i64)
        .rem_euclid(7);
    today + ChronoDuration::days(diff)
}

fn next_weekday_within_horizon(today: NaiveDate, target: Weekday) -> NaiveDate {
    let diff = (target.num_days_from_monday() as i64
        - today.weekday().num_days_from_monday() as i64)
        .rem_euclid(7);
    let days = if diff == 0 { 6 } else { diff.min(6) };
    today + ChronoDuration::days(days)
}

fn localized_action<'a>(action: &'a str, locale: &str) -> &'a str {
    let normalized = action.to_ascii_lowercase().replace(['_', '-'], "");
    match (locale, normalized.as_str()) {
        ("de", "go") => "Arbeit kann beginnen",
        ("de", "delay" | "wait") => "Verschieben",
        ("de", "nogo") => "Keine Freigabe",
        ("es", "go") => "Se puede trabajar",
        ("es", "delay" | "wait") => "Aplazar",
        ("es", "nogo") => "No autorizado",
        _ => action,
    }
}

fn localized_risk<'a>(risk: &'a str, locale: &str) -> &'a str {
    match (locale, risk.to_ascii_lowercase().as_str()) {
        ("de", "low") => "niedrig",
        ("de", "caution") => "Vorsicht",
        ("de", "high") => "hoch",
        ("es", "low") => "bajo",
        ("es", "caution") => "precaución",
        ("es", "high") => "alto",
        _ => risk,
    }
}

fn summarize_tool_results(results: &[String], _question: &str, locale: &str) -> String {
    let mut parts = Vec::new();
    for raw in results {
        let Ok(parsed) = serde_json::from_str::<Value>(raw) else {
            parts.push(match locale {
                "de" => format!("Deterministisches Werkzeugergebnis: {raw}"),
                "es" => format!("Resultado determinista de la herramienta: {raw}"),
                _ => format!("Deterministic tool result: {raw}"),
            });
            continue;
        };
        if let Some(rules) = parsed.get("rules").and_then(Value::as_array) {
            let joined: Vec<&str> = rules.iter().filter_map(Value::as_str).collect();
            let disclaimer = parsed
                .get("disclaimer")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !joined.is_empty() {
                parts.push(
                    format!("{} {}", joined.join(" "), disclaimer)
                        .trim()
                        .to_owned(),
                );
                continue;
            }
        }
        if let Some(action) = parsed.get("action").and_then(Value::as_str) {
            let action = localized_action(action, locale);
            let risk = parsed
                .get("risk_level")
                .and_then(Value::as_str)
                .unwrap_or("Unknown");
            let risk = localized_risk(risk, locale);
            let date = parsed.get("date").and_then(Value::as_str).unwrap_or("");
            let window = parsed
                .get("recommended_window")
                .and_then(|w| {
                    let s = w.get("start").and_then(Value::as_str)?;
                    let e = w.get("end").and_then(Value::as_str)?;
                    let range = format_time_range(s, e);
                    Some(match locale {
                        "de" => format!(" Zeitfenster: {range}."),
                        "es" => format!(" Intervalo: {range}."),
                        _ => format!(" Window: {range}."),
                    })
                })
                .unwrap_or_default();
            let assessment = match locale {
                "de" => format!("Bewertung für {date}: {action} (Risiko: {risk})."),
                "es" => format!("Evaluación para {date}: {action} (riesgo: {risk})."),
                _ => format!("Assessment for {date}: {action} (risk: {risk})."),
            };
            parts.push(format!("{assessment}{window}"));
            continue;
        }
        if let Some(windows) = parsed.get("windows").and_then(Value::as_array) {
            if let Some(earliest) = parsed.get("earliest_window").filter(|v| v.is_object()) {
                let start = earliest.get("start").and_then(Value::as_str).unwrap_or("");
                let end = earliest.get("end").and_then(Value::as_str).unwrap_or("");
                let range = format_time_range(start, end);
                parts.push(match locale {
                    "de" => format!("Frühestes sicheres Zeitfenster: {range}."),
                    "es" => format!("Primera ventana segura: {range}."),
                    _ => format!("Earliest safe window: {range}."),
                });
            } else if windows.is_empty() {
                parts.push(match locale {
                    "de" => "Kein regelkonformes Arbeitsfenster im Prognosezeitraum gefunden.",
                    "es" => "No se encontró una ventana de trabajo conforme en el periodo del pronóstico.",
                    _ => "No compliant work window found in the forecast range.",
                }.into());
            } else {
                parts.push(match locale {
                    "de" => format!("Deterministisches Werkzeugergebnis: {raw}"),
                    "es" => format!("Resultado determinista de la herramienta: {raw}"),
                    _ => format!("Deterministic tool result: {raw}"),
                });
            }
            continue;
        }
        if let Some(scheduled) = parsed.get("scheduled").and_then(Value::as_array) {
            if scheduled.is_empty() {
                parts.push(match locale {
                    "de" => "Innerhalb sicherer Zeitfenster konnten keine Aufgaben eingeplant werden.",
                    "es" => "No se pudieron programar tareas dentro de ventanas seguras.",
                    _ => "No tasks could be scheduled within safe windows.",
                }.into());
            } else {
                let entries: Vec<String> = scheduled
                    .iter()
                    .take(3)
                    .filter_map(|item| {
                        let task = item
                            .get("task_name")
                            .or_else(|| item.get("task"))
                            .and_then(Value::as_str)?;
                        let window = item.get("window").unwrap_or(item);
                        let start = window.get("start").and_then(Value::as_str)?;
                        let end = window.get("end").and_then(Value::as_str)?;
                        let range = format_time_range(start, end);
                        Some(format!("{task}: {range}"))
                    })
                    .collect();
                parts.push(match locale {
                    "de" => format!("Wochenplan: {}.", entries.join("; ")),
                    "es" => format!("Plan programado: {}.", entries.join("; ")),
                    _ => format!("Scheduled plan: {}.", entries.join("; ")),
                });
            }
            continue;
        }
        if let Some(sites) = parsed.get("sites").and_then(Value::as_array)
            && let Some(best) = sites.first()
        {
            let name = best
                .get("site_name")
                .and_then(Value::as_str)
                .unwrap_or("site");
            let action = localized_action(
                best.get("action").and_then(Value::as_str).unwrap_or("Wait"),
                locale,
            );
            parts.push(match locale {
                "de" => format!("Bester Standort: {name} ({action})."),
                "es" => format!("Mejor sitio: {name} ({action})."),
                _ => format!("Best site: {name} ({action})."),
            });
            continue;
        }
        if let Some(hours) = parsed.get("hours").and_then(Value::as_array) {
            if let Some(first_fail) = hours.iter().find(|hour| {
                hour.get("verdict")
                    .and_then(Value::as_str)
                    .is_some_and(|verdict| !verdict.eq_ignore_ascii_case("go"))
            }) {
                let time = first_fail
                    .get("timestamp")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let verdict = first_fail
                    .get("verdict")
                    .and_then(Value::as_str)
                    .unwrap_or("NoGo");
                let verdict = localized_action(verdict, locale);
                let time = format_datetime(time);
                parts.push(match locale {
                    "de" => format!("Um {time}: stündlicher Status {verdict}."),
                    "es" => format!("A las {time}, el estado horario es {verdict}."),
                    _ => format!("At {time}, hourly status is {verdict}."),
                });
                continue;
            }
            if let Some(first) = hours.first() {
                let time = first.get("timestamp").and_then(Value::as_str).unwrap_or("");
                let time = format_datetime(time);
                parts.push(match locale {
                    "de" => format!("Stündliche Bedingungen ab {time} geprüft."),
                    "es" => format!("Condiciones horarias comprobadas desde {time}."),
                    _ => format!("Hourly conditions checked from {time}."),
                });
                continue;
            }
        }
        if let Some(task_name) = parsed.get("name").and_then(Value::as_str)
            && let Some(h) = parsed.get("min_window_hours").and_then(Value::as_u64)
        {
            parts.push(match locale {
                "de" => format!("Anforderungen für {task_name}: Mindestfenster {h} Std."),
                "es" => format!("Requisitos para {task_name}: ventana mínima de {h} h."),
                _ => format!("Requirements for {task_name}: minimum window {h} h."),
            });
            continue;
        }
        parts.push(match locale {
            "de" => format!("Deterministisches Werkzeugergebnis: {raw}"),
            "es" => format!("Resultado determinista de la herramienta: {raw}"),
            _ => format!("Deterministic tool result: {raw}"),
        });
    }
    parts.join(" ")
}

fn date_and_time(value: &str) -> Option<(String, String)> {
    let (date, time) =
        if let Ok(datetime) = NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f") {
            (datetime.date().to_string(), datetime.time())
        } else if let Ok(datetime) = chrono::DateTime::parse_from_rfc3339(value) {
            (datetime.date_naive().to_string(), datetime.time())
        } else {
            return None;
        };
    Some((date, time.format("%H:%M").to_string()))
}

fn format_datetime(value: &str) -> String {
    if let Some((date, time)) = date_and_time(value) {
        return format!("{date} {time}");
    }
    if let Ok(time) = NaiveTime::parse_from_str(value, "%H:%M:%S%.f") {
        return time.format("%H:%M").to_string();
    }
    value.to_owned()
}

fn format_time_range(start: &str, end: &str) -> String {
    if let (Some((start_date, start_time)), Some((end_date, end_time))) =
        (date_and_time(start), date_and_time(end))
    {
        if start_date == end_date {
            return format!("{start_date} {start_time}–{end_time}");
        }
        return format!("{}–{}", format_datetime(start), format_datetime(end));
    }
    format!("{}–{}", format_datetime(start), format_datetime(end))
}

fn tool_call(name: &str, arguments: Value) -> MockToolCall {
    MockToolCall {
        id: format!("call_{name}"),
        name: name.into(),
        arguments,
    }
}

fn has_any(text: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|phrase| text.contains(phrase))
}

fn read_request(stream: &mut TcpStream) -> Result<Request, String> {
    let mut data = Vec::new();
    let mut buffer = [0; 4096];
    let header_end;
    loop {
        let count = stream
            .read(&mut buffer)
            .map_err(|error| error.to_string())?;
        if count == 0 {
            return Err("connection closed before request headers".into());
        }
        data.extend_from_slice(&buffer[..count]);
        if let Some(position) = data.windows(4).position(|window| window == b"\r\n\r\n") {
            header_end = position + 4;
            break;
        }
        if data.len() > 64 * 1024 {
            return Err("request headers too large".into());
        }
    }
    let header_text =
        std::str::from_utf8(&data[..header_end]).map_err(|error| error.to_string())?;
    let mut lines = header_text.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split_whitespace();
    let method = first.next().unwrap_or_default().to_owned();
    let path = first.next().unwrap_or_default().to_owned();
    let mut headers = Vec::new();
    for line in lines.filter(|line| !line.is_empty()) {
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.to_owned(), value.trim().to_owned()));
        }
    }
    let content_length = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.parse::<usize>().ok())
        .unwrap_or(0);
    while data.len() - header_end < content_length {
        let count = stream
            .read(&mut buffer)
            .map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        data.extend_from_slice(&buffer[..count]);
        if data.len() > header_end + 2 * 1024 * 1024 {
            return Err("request body too large".into());
        }
    }
    Ok((
        method,
        path,
        headers,
        data[header_end..]
            .iter()
            .take(content_length)
            .copied()
            .collect(),
    ))
}

fn write_response(stream: &mut TcpStream, status: u16, content_type: &str, body: &[u8]) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        405 => "Method Not Allowed",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        _ => "Error",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
}

pub fn serve(config: LlmMockConfig) -> Result<(), String> {
    let listener = TcpListener::bind(&config.bind).map_err(|error| error.to_string())?;
    println!(
        "llm-mock listening on http://{}",
        listener.local_addr().map_err(|error| error.to_string())?
    );
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let _ = stream.set_nonblocking(false);
                handle_connection(stream, config.clone());
            }
            Err(error) => eprintln!(
                "connection error: {}",
                redact_secrets(&error.to_string(), &[])
            ),
        }
    }
    Ok(())
}
