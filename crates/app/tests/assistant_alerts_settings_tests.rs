use std::sync::{Arc, Mutex};
use std::time::Duration;

use hackstem_app::App;
use hackstem_app::state::{AppStore, embedded_translations};
use hackstem_app::ui::controls::{ButtonVariant, app_button};
use hackstem_app::ui::theme::embedded_theme_tokens;
use hackstem_app::views::{
    alerts::alerts_view,
    assistant::assistant_view,
    settings::settings_sheet,
    top_bar::{site_picker_sheet, top_bar},
};
use hackstem_core::Role;
use hackstem_providers::{AiConfig, AiProtocolKind};
use nsh_core::Checked;
use nsh_core::platform::{HttpBody, Os};
use nsh_core::prelude::*;
use nsh_engine::{ColorScheme, EngineConfig, Environment, Root};
use nsh_testing::{Headless, MemoryStorage, StubNetwork, StubReply, StubResponse, StubRoute};
use serde_json::{Value, json};

const OFFLINE_KEY: &str = "hackstem.offline_mode.v1";
const AI_KEY: &str = "hackstem.ai_config.v1";
const PROVIDER_KEY: &str = "hackstem.weather_provider.v1";
const MWE_CONFIG_KEY: &str = "hackstem.mwe_config.v1";
const AI_URL: &str = "https://cloud.example.invalid/v1";
const CLOUD_EXPLANATION: &str = "The deterministic core found the earliest suitable window. Recheck conditions before starting.";

#[component]
fn SettingsHarness() -> impl IntoElement {
    let store = AppStore::new();
    provide_context(store);
    view()
        .flex_1()
        .child(top_bar())
        .child(
            app_button("Open settings", ButtonVariant::Secondary, move || {
                store.settings_open.set(true);
            })
            .test_id("open-settings"),
        )
        .child(assistant_view())
        .child(site_picker_sheet())
        .child(settings_sheet())
}

#[component]
fn InitiallyOpenSettingsHarness() -> impl IntoElement {
    let store = AppStore::new();
    store.settings_open.set(true);
    provide_context(store);
    view().flex_1().child(settings_sheet())
}

#[component]
fn AlertsHarness() -> impl IntoElement {
    let store = AppStore::new();
    provide_context(store);
    store.alerts_timeline.update(|timeline| {
        let mut other_role = timeline.first().expect("fixture alert").clone();
        other_role.id = "manager-only".to_owned();
        other_role.role = Role::SiteManager;
        other_role.headline = "Manager-only alert".to_owned();
        timeline.push(other_role);
    });
    view()
        .flex_1()
        .child(app_button(
            "Age cache",
            ButtonVariant::Secondary,
            move || {
                store.cache_status.update(|status| {
                    status.age_hours = 9.5;
                    status.is_stale = true;
                    status.remaining_horizon_hours = 12;
                });
                store.cache_bytes.set(512);
            },
        ))
        .child(app_button(
            "Clear timeline",
            ButtonVariant::Secondary,
            move || {
                store.alerts_timeline.set(Vec::new());
            },
        ))
        .child(alerts_view())
}

#[component]
fn RoleAwareAlertsHarness() -> impl IntoElement {
    let store = AppStore::new();
    provide_context(store);
    view()
        .flex_1()
        .child(
            app_button("Technician", ButtonVariant::Secondary, move || {
                store.select_role(Role::SiteTechnician)
            })
            .test_id("select-technician-role"),
        )
        .child(
            app_button("Manager with 1 crew", ButtonVariant::Secondary, move || {
                store.set_weekly_plan_crew_size(1);
                store.select_role(Role::SiteManager);
            })
            .test_id("select-manager-single-role"),
        )
        .child(
            app_button(
                "Manager with 3 crews",
                ButtonVariant::Secondary,
                move || {
                    store.set_weekly_plan_crew_size(3);
                    store.select_role(Role::SiteManager);
                },
            )
            .test_id("select-manager-role"),
        )
        .child(alerts_view())
}

fn storage(offline: bool) -> Arc<MemoryStorage> {
    MemoryStorage::new([(
        OFFLINE_KEY.to_owned(),
        if offline { "1" } else { "0" }.to_owned(),
    )])
}

fn start<ComponentType: Component<Props = ()>>(
    storage: Arc<MemoryStorage>,
    network: Arc<StubNetwork>,
) -> Result<Headless, String> {
    let root = Root::of::<ComponentType>()
        .tokens(embedded_theme_tokens())
        .translations(embedded_translations());
    let mut app = Headless::start(EngineConfig {
        environment: Environment {
            os: Os::MacOs,
            reduce_motion: true,
            ..Environment::default()
        },
        storage: Some(storage),
        network: Some(network),
        ..EngineConfig::new(root)
    })
    .map_err(|error| error.to_string())?;
    app.first_render()?;
    Ok(app)
}

fn no_network() -> Arc<StubNetwork> {
    Arc::new(StubNetwork::default())
}

fn response(body: Value) -> StubResponse {
    let mut response = StubResponse::default();
    response.status = 200;
    response.body = body.to_string().into_bytes();
    response
}

fn ai_config() -> AiConfig {
    AiConfig {
        protocol: AiProtocolKind::OpenAiChat,
        base_url: AI_URL.to_owned(),
        api_key: "test-key".to_owned(),
        model: "test-model".to_owned(),
        timeout_secs: 20,
        // Central setting from config/app.toml; the device keeps it on save.
        reasoning_effort: "low".to_owned(),
    }
}

fn cloud_storage() -> Arc<MemoryStorage> {
    MemoryStorage::new([
        (OFFLINE_KEY.to_owned(), "0".to_owned()),
        (
            AI_KEY.to_owned(),
            serde_json::to_string(&ai_config()).expect("AI config JSON"),
        ),
    ])
}

fn request_json(body: &HttpBody) -> Value {
    match body {
        HttpBody::Bytes(bytes) => serde_json::from_slice(bytes).expect("JSON request"),
        _ => panic!("expected a buffered JSON request"),
    }
}

fn cloud_network() -> Arc<StubNetwork> {
    Arc::new(StubNetwork::new([(
        format!("POST {AI_URL}/chat/completions"),
        StubRoute::Handler(Arc::new(|request, reply| {
            let body = request_json(&request.body);
            let system = body["messages"][0]["content"]
                .as_str()
                .expect("system prompt");
            if system == "Respond with OK only." {
                reply.send(response(
                    json!({"choices": [{"message": {"content": "OK"}}]}),
                ));
                return;
            }
            let has_tool_result = body["messages"]
                .as_array()
                .is_some_and(|msgs| msgs.iter().any(|m| m["role"] == "tool"));
            if body.get("tools").is_some() && !has_tool_result {
                reply.send(response(json!({
                    "choices": [{
                        "message": {
                            "role": "assistant",
                            "content": null,
                            "tool_calls": [{
                                "id": "call_1",
                                "type": "function",
                                "function": {
                                    "name": "find_windows",
                                    "arguments": "{\"task\":\"blade_delamination_repair\",\"site\":\"hardegsen\",\"from_date\":\"2026-12-03\",\"days\":2}"
                                }
                            }]
                        }
                    }]
                })));
                return;
            }
            reply.send(response(json!({
                "choices": [{"message": {"content": CLOUD_EXPLANATION}}]
            })));
        })),
    )]))
}

fn weather_network() -> Arc<StubNetwork> {
    Arc::new(StubNetwork::new([(
        "GET https://api.open-meteo.com/*".to_owned(),
        StubRoute::Handler(Arc::new(|request, reply| {
            let hourly = if request.url.contains("lightning_potential") {
                json!({"time": ["2026-12-03T08:00", "2026-12-03T09:00", "2026-12-03T10:00"], "lightning_potential": [0.0, 0.0, 0.0]})
            } else {
                json!({
                    "time": ["2026-12-03T08:00", "2026-12-03T09:00", "2026-12-03T10:00"],
                    "wind_speed_10m": [3.0, 3.0, 3.0],
                    "wind_gusts_10m": [4.0, 4.0, 4.0],
                    "precipitation": [0.0, 0.0, 0.0],
                    "temperature_2m": [12.0, 12.0, 12.0],
                    "relative_humidity_2m": [70.0, 70.0, 70.0]
                })
            };
            reply.send(response(
                json!({"utc_offset_seconds": 3600, "hourly": hourly}),
            ));
        })),
    )]))
}

fn mwe_network() -> Arc<StubNetwork> {
    Arc::new(StubNetwork::new([(
        "POST http://127.0.0.1:8787/forecast".to_owned(),
        StubRoute::Handler(Arc::new(|request, reply| {
            let body = request_json(&request.body);
            let mut row = serde_json::Map::new();
            row.insert("timestamp".into(), body["from"].clone());
            for variable in body["variables"].as_array().expect("requested variables") {
                let id = variable.as_str().expect("variable ID");
                let value = match id {
                    "t2m" => 12.0,
                    "rh2m" => 70.0,
                    "vis" => 10_000.0,
                    _ => 1.0,
                };
                row.insert(id.to_owned(), json!(value));
            }
            reply.send(response(json!({"data": [row]})));
        })),
    )]))
}

fn replace(app: &mut Headless, selector: &str, value: &str) -> Result<(), String> {
    app.clear(selector)?;
    app.type_text(selector, value)
}

fn open_settings(app: &mut Headless) -> Result<(), String> {
    app.press("id:open-settings")?;
    app.wait_for("id:settings-close-btn")
}

#[test]
fn assistant_chips_show_grounded_offline_answers() -> Result<(), String> {
    let cases = [
        (
            "en",
            [
                "Can I move this task from Tuesday to Wednesday?",
                "Can one technician safely perform two tasks at the same site tomorrow?",
                "What is the earliest time window for this maintenance activity?",
            ],
            [
                "offline_assess_task_1-0",
                "offline_plan_week_1-0",
                "offline_find_windows_1-0",
            ],
            "Checked Wed",
            "Offline advisor",
        ),
        (
            "de",
            [
                "Kann ich diese Aufgabe von Dienstag auf Mittwoch verlegen?",
                "Kann ein Techniker morgen zwei Aufgaben am selben Standort sicher erledigen?",
                "Was ist das früheste Zeitfenster für diese Wartungsaktivität?",
            ],
            [
                "offline_assess_task_1-0",
                "offline_plan_week_1-0",
                "offline_find_windows_1-0",
            ],
            "Geprüft Mi",
            "Offline-Berater",
        ),
        (
            "es",
            [
                "¿Puedo mover esta tarea del martes al miércoles?",
                "¿Puede un técnico realizar con seguridad dos tareas en el mismo sitio mañana?",
                "¿Cuál es la ventana de tiempo más temprana para esta actividad de mantenimiento?",
            ],
            [
                "offline_assess_task_1-0",
                "offline_plan_week_1-0",
                "offline_find_windows_1-0",
            ],
            "Consultado mié",
            "Asesor sin conexión",
        ),
    ];
    let chip_ids = ["chip-move-tomorrow", "chip-two-tasks", "chip-earliest"];

    for (locale, questions, tool_cards, wednesday_title, source) in cases {
        for (index, question) in questions.into_iter().enumerate() {
            let network = no_network();
            let storage = MemoryStorage::new([
                (OFFLINE_KEY.to_owned(), "1".to_owned()),
                ("hackstem.language_pref.v1".to_owned(), locale.to_owned()),
            ]);
            let mut app = start::<App>(storage, network.clone())?;
            app.press("id:nav-tab-assistant")?;
            app.wait_for(&format!("id:{}", chip_ids[index]))?;
            app.press(&format!("id:{}", chip_ids[index]))?;
            app.wait_for(&format!("id:tool-card-{}", tool_cards[index]))?;
            assert_eq!(
                app.screen()
                    .texts()
                    .into_iter()
                    .filter(|visible| *visible == question)
                    .count(),
                1,
                "Expected only the submitted question to show {question:?} (suggestions leave once the chat starts); visible text: {:?}",
                app.screen().texts()
            );
            assert!(app.shows(source));
            match index {
                0 => assert!(
                    app.screen()
                        .texts()
                        .iter()
                        .any(|visible| visible.contains(wednesday_title))
                ),
                1 => assert!(app.shows(match locale {
                    "en" => "Weekly crew plan",
                    "de" => "Wöchentlicher Einsatzplan",
                    _ => "Plan semanal de equipo",
                })),
                _ => {
                    let title_fragment = match locale {
                        "en" => "Found",
                        "de" => "Zeitfenster für",
                        _ => "ventanas para",
                    };
                    assert!(
                        app.screen()
                            .texts()
                            .iter()
                            .any(|visible| visible.contains(title_fragment))
                    );
                }
            }
            assert!(network.requests().is_empty());
        }
    }
    Ok(())
}

#[test]
fn assistant_quick_questions_fit_narrow_mobile_touch_targets() -> Result<(), String> {
    for (os, width, height, min_target) in [
        (Os::Ios, 390.0, 844.0, 44.0),
        (Os::Android, 412.0, 915.0, 48.0),
    ] {
        for locale in ["en", "de", "es"] {
            let root = Root::of::<App>()
                .url_schemes(["fieldsafety"])
                .tokens(embedded_theme_tokens())
                .translations(embedded_translations());
            let mut config = EngineConfig::new(root);
            config.viewport = Size::new(px(width), px(height));
            config.environment.os = os;
            config.environment.reduce_motion = true;
            config.storage = Some(MemoryStorage::new([
                (OFFLINE_KEY.to_owned(), "1".to_owned()),
                ("hackstem.language_pref.v1".to_owned(), locale.to_owned()),
            ]));
            let mut app = Headless::start(config).map_err(|error| error.to_string())?;
            app.first_render()?;
            app.open_with_url("fieldsafety://open?tab=assistant")?;
            app.wait_for("id:assistant-input")?;

            for (font_scale, scheme) in [(1.0, ColorScheme::Light), (1.3, ColorScheme::Dark)] {
                app.set_environment("appearance and text size", |environment| {
                    environment.color_scheme = scheme;
                    environment.font_scale = font_scale;
                })?;
                let nodes = app.screen().layout_nodes();
                let node = |id| {
                    nodes
                        .iter()
                        .find(|node| node.test_id.as_deref() == Some(id))
                        .unwrap_or_else(|| panic!("missing layout node {id}"))
                };
                let conversation = node("assistant-conversation").bounds;
                let input = node("assistant-input").bounds;
                for id in ["chip-move-tomorrow", "chip-two-tasks", "chip-earliest"] {
                    let context = format!("{os:?}, {locale}, font scale {font_scale}, {id}");
                    let chip = node(id);
                    let bounds = chip.bounds;
                    // A compact pill; its 4 pt hit slop on each side makes up the target.
                    assert!(
                        bounds.size.height + px(8.0) >= px(min_target)
                            && bounds.size.width >= px(min_target),
                        "{context}: touch target below {min_target}pt: {bounds:?}"
                    );
                    let right = bounds.origin.x + bounds.size.width;
                    let bottom = bounds.origin.y + bounds.size.height;
                    // The row scrolls sideways: a pill starts inside the screen
                    // and is never wider than it.
                    assert!(
                        bounds.origin.x >= px(0.0) && bounds.size.width <= px(width),
                        "{context}: button does not fit the viewport: {bounds:?}"
                    );
                    let label = nodes
                        .iter()
                        .find(|node| node.parent == chip.id && node.text.is_some())
                        .expect("quick question label")
                        .bounds;
                    assert!(
                        label.origin.x >= bounds.origin.x
                            && label.origin.x + label.size.width <= right
                            && label.origin.y >= bounds.origin.y
                            && label.origin.y + label.size.height <= bottom,
                        "{context}: label extends outside its button: {label:?}, {bounds:?}"
                    );
                    assert!(
                        conversation.size.height > bounds.size.height
                            && conversation.origin.y + conversation.size.height <= bounds.origin.y
                            && bottom <= input.origin.y,
                        "{context}: question must fit between the conversation and composer"
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn assistant_quick_questions_compact_after_chat_and_remain_scrollable_and_usable()
-> Result<(), String> {
    let root = Root::of::<App>()
        .url_schemes(["fieldsafety"])
        .tokens(embedded_theme_tokens())
        .translations(embedded_translations());
    let mut config = EngineConfig::new(root);
    config.viewport = Size::new(px(390.0), px(844.0));
    config.environment.os = Os::Ios;
    config.environment.reduce_motion = true;
    config.storage = Some(MemoryStorage::new([
        (OFFLINE_KEY.to_owned(), "1".to_owned()),
        ("hackstem.language_pref.v1".to_owned(), "en".to_owned()),
    ]));
    config.network = Some(no_network());
    let mut app = Headless::start(config).map_err(|error| error.to_string())?;
    app.first_render()?;
    app.open_with_url("fieldsafety://open?tab=assistant")?;
    app.wait_for("id:assistant-input")?;

    let empty_nodes = app.screen().layout_nodes();
    let node = |nodes: &[nsh_testing::LayoutNode], id: &str| {
        nodes
            .iter()
            .find(|node| node.test_id.as_deref() == Some(id))
            .map(|node| node.bounds)
    };
    let actions = node(&empty_nodes, "assistant-quick-actions").expect("suggestion row");
    let conversation_before =
        node(&empty_nodes, "assistant-conversation").expect("conversation bounds");
    let input = node(&empty_nodes, "assistant-input").expect("composer bounds");
    // One compact row of pills between the conversation and the composer.
    assert!(actions.size.height <= px(48.0), "{actions:?}");
    assert!(actions.origin.y >= conversation_before.origin.y + conversation_before.size.height);
    assert!(actions.origin.y + actions.size.height <= input.origin.y);
    let chip_bounds = ["chip-move-tomorrow", "chip-two-tasks", "chip-earliest"]
        .map(|id| node(&empty_nodes, id).unwrap_or_else(|| panic!("missing suggestion {id}")));
    assert!(
        chip_bounds
            .iter()
            .all(|bounds| bounds.origin.y == chip_bounds[0].origin.y)
    );
    // The row scrolls sideways rather than wrapping.
    assert!(
        chip_bounds[2].origin.x + chip_bounds[2].size.width > actions.origin.x + actions.size.width
    );
    app.scroll("id:assistant-quick-actions", px(1_000.0))?;

    // Typing a question of one's own puts the suggestions away.
    app.type_text("id:assistant-input", "Can I")?;
    app.wait_for_gone("id:assistant-quick-actions", Duration::from_secs(2))?;
    app.clear("id:assistant-input")?;
    app.wait_for("id:chip-move-tomorrow")?;

    // Once the conversation starts they leave for good, and the room goes to it.
    app.press("id:chip-move-tomorrow")?;
    app.wait_for("id:tool-card-offline_assess_task_1-0")?;
    assert!(!app.screen().matches("id:assistant-quick-actions")?);
    let chat_nodes = app.screen().layout_nodes();
    let conversation_after =
        node(&chat_nodes, "assistant-conversation").expect("conversation bounds");
    assert!(
        conversation_after.size.height >= conversation_before.size.height + actions.size.height
    );
    Ok(())
}

#[test]
fn assistant_freeform_sends_by_button_and_enter_and_clears_the_draft() -> Result<(), String> {
    let mut app = start::<App>(storage(true), no_network())?;
    app.press("id:nav-tab-assistant")?;
    assert!(!app.screen().enabled("id:assistant-send-btn")?);
    app.type_text("id:assistant-input", "Can I move this to tomorrow?")?;
    app.press("id:assistant-send-btn")?;
    app.wait_for("text:Can I move this to tomorrow?")?;
    app.wait_for("text:/^Rescheduling:/")?;
    assert_eq!(app.screen().input_text("id:assistant-input")?, Some(""));
    app.type_text("id:assistant-input", "Find the earliest safe window")?;
    app.submit("id:assistant-input")?;
    app.wait_for("text:/^Earliest suitable window found/")?;
    assert_eq!(app.screen().input_text("id:assistant-input")?, Some(""));
    assert_eq!(app.screen().count("text:Offline advisor")?, 2);
    app.type_text("id:assistant-input", "   ")?;
    app.submit("id:assistant-input")?;
    assert_eq!(app.screen().count("text:Offline advisor")?, 2);
    Ok(())
}

#[test]
fn assistant_cloud_freeform_parses_intent_then_explains_core_facts() -> Result<(), String> {
    let network = cloud_network();
    let mut app = start::<App>(cloud_storage(), network.clone())?;
    app.press("id:nav-tab-assistant")?;
    app.type_text("id:assistant-input", "When can the crew safely start?")?;
    app.submit("id:assistant-input")?;
    app.wait_for(CLOUD_EXPLANATION)?;
    app.wait_for("text:test-model")?;
    assert!(!app.shows("OpenAiChat"));
    app.wait_for("id:tool-card-call_1-0")?;
    app.press("id:tool-card-call_1-0")?;
    app.wait_for("id:tool-card-summary-call_1-0")?;
    let requests = network.requests();
    assert_eq!(requests.len(), 2);
    let first = request_json(&requests[0].body);
    assert_eq!(first["tools"].as_array().expect("tools").len(), 7);
    let second = request_json(&requests[1].body);
    let tool_msg = second["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .find(|m| m["role"] == "tool")
        .expect("tool result message");
    let facts: Value =
        serde_json::from_str(tool_msg["content"].as_str().expect("tool JSON")).expect("JSON");
    assert_eq!(facts["site"], "hardegsen");
    assert_eq!(facts["task"], "blade_delamination_repair");
    assert!(facts["earliest_window"].is_object());
    assert!(!app.screen().matches("id:assistant-loading")?);
    Ok(())
}

#[test]
fn assistant_rejects_hallucinated_numbers_and_falls_back_to_deterministic_offline()
-> Result<(), String> {
    let network = Arc::new(StubNetwork::new([(
        format!("POST {AI_URL}/chat/completions"),
        StubRoute::Handler(Arc::new(|request, reply| {
            let body = request_json(&request.body);
            let has_tool_result = body["messages"]
                .as_array()
                .is_some_and(|msgs| msgs.iter().any(|m| m["role"] == "tool"));
            if !has_tool_result {
                reply.send(response(json!({
                    "choices": [{
                        "message": {
                            "role": "assistant",
                            "content": null,
                            "tool_calls": [{
                                "id": "call_guard",
                                "type": "function",
                                "function": {
                                    "name": "assess_task",
                                    "arguments": "{\"task\":\"blade_delamination_repair\",\"site\":\"hardegsen\",\"date\":\"2026-12-03\"}"
                                }
                            }]
                        }
                    }]
                })));
            } else {
                reply.send(response(json!({
                    "choices": [{
                        "message": {
                            "content": "Safe all day until 19:45 with invented gusts of 4.2 m/s."
                        }
                    }]
                })));
            }
        })),
    )]));
    let mut app = start::<App>(cloud_storage(), network)?;
    app.press("id:nav-tab-assistant")?;
    app.type_text("id:assistant-input", "Can we repair blades today?")?;
    app.submit("id:assistant-input")?;
    app.wait_for("text:Offline advisor")?;
    assert!(!app.shows("19:45"));
    assert!(!app.shows("4.2 m/s"));
    app.wait_for("id:tool-card-call_guard-0")?;
    Ok(())
}

#[test]
fn assistant_cloud_failure_falls_back_without_losing_the_question() -> Result<(), String> {
    let mut app = start::<App>(cloud_storage(), no_network())?;
    app.press("id:nav-tab-assistant")?;
    app.type_text("id:assistant-input", "Earliest safe window please")?;
    app.press("id:assistant-send-btn")?;
    app.wait_for("text:/^Earliest suitable window found/")?;
    app.wait_for("text:Earliest safe window please")?;
    assert!(!app.screen().matches("id:assistant-loading")?);
    Ok(())
}

#[test]
fn assistant_shows_loading_and_blocks_duplicate_submissions_during_both_cloud_steps()
-> Result<(), String> {
    let pending: Arc<Mutex<Vec<StubReply>>> = Arc::new(Mutex::new(Vec::new()));
    let handoff = pending.clone();
    let network = Arc::new(StubNetwork::new([(
        format!("POST {AI_URL}/chat/completions"),
        StubRoute::Handler(Arc::new(move |_, reply| {
            handoff.lock().expect("pending replies").push(reply);
        })),
    )]));
    let mut app = start::<App>(cloud_storage(), network.clone())?;
    app.press("id:nav-tab-assistant")?;
    app.wait_for("text:/^Hardegsen.*test-model/")?;
    app.type_text("id:assistant-input", "Earliest safe window please")?;
    app.press("id:assistant-send-btn")?;
    app.wait_for("id:assistant-loading")?;
    assert!(!app.screen().enabled("id:assistant-send-btn")?);
    assert!(!app.screen().matches("id:assistant-quick-actions")?);
    app.submit("id:assistant-input")?;
    assert_eq!(network.requests().len(), 1);
    pending
        .lock()
        .expect("pending replies")
        .pop()
        .expect("tool call reply")
        .send(response(
            json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": null,
                        "tool_calls": [{
                            "id": "call_lock",
                            "type": "function",
                            "function": {
                                "name": "find_windows",
                                "arguments": "{\"task\":\"blade_delamination_repair\",\"site\":\"hardegsen\",\"from_date\":\"2026-12-03\",\"days\":2}"
                            }
                        }]
                    }
                }]
            }),
        ));
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while network.requests().len() < 2 {
        assert!(
            std::time::Instant::now() < deadline,
            "explanation request never happened in 2000 ms"
        );
        app.next_change(Duration::from_millis(20))?;
    }
    app.wait_for("id:assistant-loading")?;
    assert!(!app.screen().enabled("id:assistant-send-btn")?);
    pending
        .lock()
        .expect("pending replies")
        .pop()
        .expect("explanation reply")
        .send(response(
            json!({"choices": [{"message": {"content": CLOUD_EXPLANATION}}]}),
        ));
    app.wait_for(CLOUD_EXPLANATION)?;
    assert!(!app.screen().matches("id:assistant-loading")?);
    Ok(())
}

#[test]
fn assistant_timeout_falls_back_to_offline_advisor_with_notice() -> Result<(), String> {
    let held: Arc<Mutex<Vec<StubReply>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = held.clone();
    let network = Arc::new(StubNetwork::new([(
        format!("POST {AI_URL}/chat/completions"),
        StubRoute::Handler(Arc::new(move |_, reply| {
            sink.lock().expect("held replies").push(reply);
        })),
    )]));
    let mut fast_timeout_cfg = ai_config();
    fast_timeout_cfg.timeout_secs = 1;
    let storage = MemoryStorage::new([
        (OFFLINE_KEY.to_owned(), "0".to_owned()),
        (
            AI_KEY.to_owned(),
            serde_json::to_string(&fast_timeout_cfg).expect("AI config JSON"),
        ),
    ]);
    let mut app = start::<App>(storage, network)?;
    app.press("id:nav-tab-assistant")?;
    app.type_text("id:assistant-input", "Earliest safe window please")?;
    app.submit("id:assistant-input")?;
    app.wait_for_within("text:Offline advisor", Duration::from_secs(4))?;
    assert!(!app.screen().matches("id:assistant-loading")?);
    assert!(app.shows("Connection unavailable — answered with offline safety checks."));
    Ok(())
}

#[test]
fn assistant_multi_turn_follow_up_preserves_task_and_site_context() -> Result<(), String> {
    let network = Arc::new(StubNetwork::new([(
        format!("POST {AI_URL}/chat/completions"),
        StubRoute::Handler(Arc::new(|request, reply| {
            let body = request_json(&request.body);
            let msgs = body["messages"].as_array().expect("messages");
            let last_user_idx = msgs.iter().rposition(|m| m["role"] == "user").unwrap_or(0);
            let has_tool = msgs[last_user_idx..].iter().any(|m| m["role"] == "tool");
            let user_text = msgs
                .iter()
                .rev()
                .find(|m| m["role"] == "user")
                .and_then(|m| m["content"].as_str())
                .unwrap_or_default();
            if !has_tool {
                let target_date = if user_text.contains("Thursday") {
                    "2026-12-03"
                } else {
                    "2026-12-04"
                };
                reply.send(response(json!({
                    "choices": [{
                        "message": {
                            "role": "assistant",
                            "content": null,
                            "tool_calls": [{
                                "id": format!("call_{target_date}"),
                                "type": "function",
                                "function": {
                                    "name": "assess_task",
                                    "arguments": json!({
                                        "task": "blade_delamination_repair",
                                        "site": "hardegsen",
                                        "date": target_date
                                    }).to_string()
                                }
                            }]
                        }
                    }]
                })));
            } else {
                reply.send(response(json!({
                    "choices": [{"message": {"content": CLOUD_EXPLANATION}}]
                })));
            }
        })),
    )]));
    let mut app = start::<App>(cloud_storage(), network.clone())?;
    app.press("id:nav-tab-assistant")?;
    app.type_text("id:assistant-input", "Can we repair blades tomorrow?")?;
    app.submit("id:assistant-input")?;
    app.wait_for("id:tool-card-call_2026-12-04-0")?;
    app.type_text("id:assistant-input", "What about Thursday?")?;
    app.submit("id:assistant-input")?;
    app.wait_for("id:tool-card-call_2026-12-03-0")?;
    let requests = network.requests();
    assert_eq!(requests.len(), 4);
    let followup_req = request_json(&requests[2].body);
    let messages = followup_req["messages"].as_array().expect("messages");
    assert!(
        messages.iter().any(|m| m["role"] == "user"
            && m["content"]
                .as_str()
                .is_some_and(|c| c.contains("repair blades tomorrow"))),
        "follow-up request should include prior conversation history"
    );
    Ok(())
}

#[test]
fn alerts_show_offline_ready_human_timeline_and_clean_sms_bubble() -> Result<(), String> {
    let mut app = start::<App>(storage(true), no_network())?;
    app.press("id:nav-tab-alerts")?;
    app.wait_for("text:Alerts work offline")?;
    app.wait_for("text:/^Forecast cached for the next [1-9][0-9]* h$/")?;
    app.wait_for("text:UPCOMING ALERTS · TODAY")?;
    app.wait_for("text:Prepare to descend")?;
    app.wait_for("text:IF THE PHONE LOSES DATA · SMS FALLBACK")?;
    assert!(app.screen().matches("id:alerts-sms-preview")?);
    for forbidden in [
        "InApp",
        "PreArmedOffline",
        "SiteAlertServiceSms",
        "[SAFE-ALERT]",
        "bytes",
    ] {
        assert!(
            !app.screen()
                .texts()
                .iter()
                .any(|text| text.contains(forbidden)),
            "Alerts screen must not expose internal token `{forbidden}`"
        );
    }
    Ok(())
}

#[test]
fn alerts_role_copy_changes_for_technician_and_manager_crews() -> Result<(), String> {
    let mut app = start::<RoleAwareAlertsHarness>(storage(true), no_network())?;
    app.wait_for("text:/^Descend immediately/")?;
    app.wait_for("text:Prepare to descend")?;
    app.press("id:select-manager-role")?;
    app.wait_for("text:/^Reschedule .*affecting 3 technicians/")?;
    Ok(())
}

#[test]
fn manager_alert_badge_uses_singular_and_plural_forms_in_all_locales() -> Result<(), String> {
    let cases = [
        (
            "en",
            "Manager dispatch · 1 crew",
            "Manager dispatch · 3 crews",
        ),
        ("de", "Leitung · 1 Team", "Leitung · 3 Teams"),
        ("es", "Supervisión · 1 equipo", "Supervisión · 3 equipos"),
    ];
    for (locale, singular, plural) in cases {
        let storage = MemoryStorage::new([
            (OFFLINE_KEY.to_owned(), "1".to_owned()),
            ("hackstem.language_pref.v1".to_owned(), locale.to_owned()),
        ]);
        let mut app = start::<RoleAwareAlertsHarness>(storage, no_network())?;
        app.press("id:select-manager-single-role")?;
        assert!(app.shows(singular));
        app.press("id:select-manager-role")?;
        assert!(app.shows(plural));
    }
    Ok(())
}

#[test]
fn alerts_daily_briefing_is_offline_ready_for_both_roles() -> Result<(), String> {
    let mut app = start::<RoleAwareAlertsHarness>(storage(true), no_network())?;
    app.wait_for("id:alerts-daily-briefing-card")?;
    app.wait_for("text:/06:00 Briefing · .+today/")?;
    app.wait_for("text:06:00 local · Offline ready")?;
    app.press("id:select-manager-role")?;
    app.wait_for("text:/06:00 Briefing · Weekly plan/")?;
    app.wait_for("text:06:00 local · Offline ready")?;
    Ok(())
}

#[test]
fn settings_notification_action_reports_dispatch_result() -> Result<(), String> {
    let mut app = start::<App>(storage(true), no_network())?;
    app.press("id:open-settings-btn")?;
    app.wait_for("id:settings-close-btn")?;
    assert!(!app.screen().matches("id:settings-notif-status")?);
    app.press("id:settings-test-notif-btn")?;
    app.wait_for("id:settings-notif-status")?;
    Ok(())
}

#[test]
fn alerts_filter_other_roles_and_show_empty_timeline() -> Result<(), String> {
    let mut app = start::<AlertsHarness>(storage(false), no_network())?;
    app.wait_for("text:Alerts work offline")?;
    assert!(!app.shows("Manager-only alert"));
    app.press("Age cache")?;
    app.wait_for("text:Forecast cached for the next 12 h")?;
    app.press("Clear timeline")?;
    app.wait_for("No active alerts for current plan.")?;
    Ok(())
}

#[test]
fn settings_sheet_opens_clicks_closes_and_persists_offline_mode() -> Result<(), String> {
    let storage = storage(false);
    let mut app = start::<SettingsHarness>(storage.clone(), no_network())?;
    assert!(!app.screen().matches("id:settings-close-btn")?);
    open_settings(&mut app)?;
    app.press("id:settings-offline-switch")?;
    assert_eq!(storage.entries()[OFFLINE_KEY], "1");
    assert_eq!(
        app.screen()
            .accessibility_state("id:settings-offline-switch")?
            .checked,
        Some(Checked::True)
    );
    app.press("id:settings-close-btn")?;
    app.wait_for_gone("id:settings-close-btn", Duration::from_secs(2))?;
    drop(app);
    let mut restored = start::<SettingsHarness>(storage.clone(), no_network())?;
    open_settings(&mut restored)?;
    assert_eq!(
        restored
            .screen()
            .accessibility_state("id:settings-offline-switch")?
            .checked,
        Some(Checked::True)
    );
    restored.press("id:settings-offline-switch")?;
    assert_eq!(storage.entries()[OFFLINE_KEY], "0");
    restored.press_key("escape")?;
    restored.wait_for_gone("id:settings-close-btn", Duration::from_secs(2))?;
    Ok(())
}

#[test]
fn settings_sheet_is_interactive_when_initially_open() -> Result<(), String> {
    let storage = storage(false);
    let mut app = start::<InitiallyOpenSettingsHarness>(storage.clone(), no_network())?;
    app.wait_for("id:settings-offline-switch")?;
    app.press("id:settings-offline-switch")?;
    assert_eq!(storage.entries()[OFFLINE_KEY], "1");
    app.press("id:settings-close-btn")?;
    app.wait_for_gone("id:settings-close-btn", Duration::from_secs(2))?;
    Ok(())
}

#[test]
fn settings_radio_groups_tab_to_the_selection_and_select_with_arrows() -> Result<(), String> {
    let language_key = "hackstem.language_pref.v1";
    let storage = MemoryStorage::new([(language_key.into(), "en".into())]);
    let mut app = start::<InitiallyOpenSettingsHarness>(storage.clone(), no_network())?;
    app.wait_for("id:settings-close-btn")?;
    assert_eq!(
        app.screen()
            .count("role:radiogroup[LANGUAGE] >> role:radio")?,
        4
    );
    assert!(app.screen().selected("id:lang-en")?);

    app.press_key("tab")?; // Done
    app.press_key("tab")?; // English, the current selection
    app.press_key("down")?;
    assert_eq!(storage.entries()[language_key], "de");
    let german = app.screen().accessibility_state("id:lang-de")?;
    assert!(german.selected);
    assert_eq!(german.checked, Some(Checked::True));
    let english = app.screen().accessibility_state("id:lang-en")?;
    assert!(!english.selected);
    assert_eq!(english.checked, Some(Checked::False));

    app.press_key("tab")?; // Leave the language group in one stop
    app.press_key("right")?;
    assert!(app.screen().selected("id:role-manager")?);
    assert!(!app.screen().selected("id:role-technician")?);
    Ok(())
}

#[test]
fn settings_disclosures_report_expanded_state_for_ai_and_weather() -> Result<(), String> {
    let mut app = start::<SettingsHarness>(storage(true), no_network())?;
    open_settings(&mut app)?;

    for id in ["settings-ai-provider-row", "settings-ai-key-row"] {
        assert_eq!(
            app.screen()
                .accessibility_state(&format!("id:{id}"))?
                .expanded,
            Some(false)
        );
    }
    app.press("id:settings-ai-key-row")?;
    assert!(app.screen().matches("id:ai-key-input")?);
    for id in ["settings-ai-provider-row", "settings-ai-key-row"] {
        assert_eq!(
            app.screen()
                .accessibility_state(&format!("id:{id}"))?
                .expanded,
            Some(true)
        );
    }
    app.press("id:settings-ai-provider-row")?;
    for id in ["settings-ai-provider-row", "settings-ai-key-row"] {
        assert_eq!(
            app.screen()
                .accessibility_state(&format!("id:{id}"))?
                .expanded,
            Some(false)
        );
    }
    app.wait_for_gone("id:ai-key-input", Duration::from_secs(2))?;

    assert_eq!(
        app.screen()
            .accessibility_state("id:settings-weather-source-btn")?
            .expanded,
        Some(false)
    );
    app.press("id:settings-weather-source-btn")?;
    assert_eq!(
        app.screen()
            .accessibility_state("id:settings-weather-source-btn")?
            .expanded,
        Some(true)
    );
    assert!(app.screen().matches("id:provider-fixture")?);
    app.press("id:settings-weather-source-btn")?;
    assert_eq!(
        app.screen()
            .accessibility_state("id:settings-weather-source-btn")?
            .expanded,
        Some(false)
    );
    app.wait_for_gone("id:provider-fixture", Duration::from_secs(2))?;
    Ok(())
}

#[test]
fn settings_switches_weather_providers_and_caches_stubbed_open_meteo() -> Result<(), String> {
    let storage = storage(false);
    let network = weather_network();
    let mut app = start::<SettingsHarness>(storage.clone(), network.clone())?;
    open_settings(&mut app)?;
    app.press("id:settings-weather-source-btn")?;
    assert_eq!(
        app.screen()
            .count("role:radiogroup[Weather Data Source] >> role:radio")?,
        3
    );
    app.press("id:provider-open-meteo")?;
    app.wait_until("weather requests complete", Duration::from_secs(3), |_| {
        storage
            .entries()
            .contains_key("hackstem.forecast.v1.hardegsen")
    })?;
    assert_eq!(storage.entries()[PROVIDER_KEY], "open_meteo");
    assert!(app.screen().selected("id:provider-open-meteo")?);
    let saved: Value = serde_json::from_str(&storage.entries()["hackstem.forecast.v1.hardegsen"])
        .expect("cached forecast");
    assert_eq!(saved["source"], "open_meteo");
    assert_eq!(saved["hours"][0]["wind_speed_ms"], 3.0);
    assert_eq!(network.requests().len(), 2);
    assert!(
        network
            .requests()
            .iter()
            .all(|request| request.url.contains("wind_speed_unit=ms"))
    );
    app.press("id:provider-fixture")?;
    assert_eq!(storage.entries()[PROVIDER_KEY], "fixture");
    assert!(app.screen().selected("id:provider-fixture")?);
    app.press("id:provider-mwe")?;
    assert_eq!(storage.entries()[PROVIDER_KEY], "my_weather_energy");
    assert!(app.screen().selected("id:provider-mwe")?);
    Ok(())
}

#[test]
fn settings_save_and_persist_runtime_mwe_configuration_then_fetch() -> Result<(), String> {
    let storage = storage(false);
    let network = mwe_network();
    let mut app = start::<SettingsHarness>(storage.clone(), network.clone())?;
    open_settings(&mut app)?;
    app.press("id:settings-weather-source-btn")?;
    assert!(app.screen().selected("id:provider-mwe")?);
    replace(
        &mut app,
        "id:mwe-endpoint-input",
        "http://127.0.0.1:8787/forecast",
    )?;
    replace(&mut app, "id:mwe-auth-input", "Bearer local-test")?;
    replace(
        &mut app,
        "id:mwe-variables-input",
        "wind_speed_ms = wind-new\nwind_gust_ms = gust\nlightning_probability_pct = lpi\nprecipitation_mm_h = precip\ntemperature_2m_c = t2m\nrelative_humidity_pct = rh2m\nvisibility_m = vis\nsnowfall_cm_h = snow",
    )?;
    app.press("id:mwe-save-btn")?;
    app.wait_until("MWE request finishes", Duration::from_secs(3), |_| {
        storage
            .entries()
            .contains_key("hackstem.forecast.v1.hardegsen")
    })?;
    let saved: Value =
        serde_json::from_str(&storage.entries()[MWE_CONFIG_KEY]).expect("saved MWE config");
    assert_eq!(saved["endpoint"], "http://127.0.0.1:8787/forecast");
    assert_eq!(saved["auth_value"], "Bearer local-test");
    assert_eq!(saved["variables"]["wind_speed_ms"], "wind-new");
    let requests = network.requests();
    let request = requests.first().expect("MWE request");
    assert!(request.url.ends_with("/forecast"));
    assert!(
        request
            .headers
            .iter()
            .any(|(name, value)| name == "Authorization" && value == "Bearer local-test")
    );
    let body = request_json(&request.body);
    assert!(
        body["variables"]
            .as_array()
            .unwrap()
            .contains(&json!("wind-new"))
    );
    drop(app);
    let mut restored = start::<SettingsHarness>(storage, no_network())?;
    open_settings(&mut restored)?;
    restored.press("id:settings-weather-source-btn")?;
    assert_eq!(
        restored.screen().input_text("id:mwe-endpoint-input")?,
        Some("http://127.0.0.1:8787/forecast")
    );
    assert!(
        restored
            .screen()
            .input_text("id:mwe-variables-input")?
            .unwrap_or_default()
            .contains("wind_speed_ms = wind-new")
    );
    Ok(())
}

#[test]
fn settings_saves_cloud_configuration_tests_connection_and_restores_form() -> Result<(), String> {
    let storage = storage(false);
    let network = cloud_network();
    let mut app = start::<SettingsHarness>(storage.clone(), network.clone())?;
    open_settings(&mut app)?;
    app.press("id:settings-ai-provider-row")?;
    app.press("id:ai-proto-openai-chat")?;
    replace(&mut app, "id:ai-url-input", AI_URL)?;
    replace(&mut app, "id:ai-key-input", "test-key")?;
    replace(&mut app, "id:ai-model-input", "test-model")?;
    app.press("id:ai-save-btn")?;
    app.wait_for("Saved")?;
    let config: AiConfig =
        serde_json::from_str(&storage.entries()[AI_KEY]).expect("saved AI configuration");
    assert_eq!(config, ai_config());
    app.press("id:ai-test-btn")?;
    app.wait_for("text:Connected: OK")?;
    assert_eq!(network.requests().len(), 2);
    app.press("id:settings-close-btn")?;
    app.wait_for_gone("id:settings-close-btn", Duration::from_secs(2))?;
    open_settings(&mut app)?;
    app.press("id:settings-ai-provider-row")?;
    assert!(app.screen().selected("id:ai-proto-openai-chat")?);
    assert_eq!(app.screen().input_text("id:ai-url-input")?, Some(AI_URL));
    assert_eq!(
        app.screen().input_text("id:ai-model-input")?,
        Some("test-model")
    );
    Ok(())
}

#[test]
fn settings_all_ai_protocol_choices_are_selectable_and_saved() -> Result<(), String> {
    let storage = storage(true);
    let mut app = start::<SettingsHarness>(storage.clone(), no_network())?;
    open_settings(&mut app)?;
    app.press("id:settings-ai-provider-row")?;
    assert_eq!(
        app.screen()
            .count("role:radiogroup[Protocol] >> role:radio")?,
        5
    );
    for (selector, protocol) in [
        (
            "id:ai-proto-openai-responses",
            AiProtocolKind::OpenAiResponses,
        ),
        ("id:ai-proto-anthropic", AiProtocolKind::Anthropic),
        ("id:ai-proto-gemini", AiProtocolKind::Gemini),
        ("id:ai-proto-offline", AiProtocolKind::Offline),
    ] {
        app.press(selector)?;
        assert!(app.screen().selected(selector)?);
        app.press("id:ai-save-btn")?;
        let saved: AiConfig =
            serde_json::from_str(&storage.entries()[AI_KEY]).expect("saved configuration");
        assert_eq!(saved.protocol, protocol);
    }
    app.press("id:ai-test-btn")?;
    app.wait_for("Offline mode active: disable offline mode to test cloud AI")?;
    app.press("id:settings-offline-switch")?;
    app.press("id:ai-test-btn")?;
    app.wait_for("Offline advisor active (no network needed)")?;
    Ok(())
}

#[test]
fn settings_custom_coordinates_validate_without_panics_then_apply() -> Result<(), String> {
    let mut app = start::<SettingsHarness>(storage(true), no_network())?;
    app.press("id:site-picker-btn")?;
    app.wait_for("id:site-sheet-close-btn")?;
    replace(&mut app, "id:custom-site-name-input", "Test wind farm")?;
    for invalid in ["not-a-number", "NaN", "inf", "91"] {
        replace(&mut app, "id:custom-site-lat-input", invalid)?;
        app.press("id:custom-site-apply-btn")?;
        app.wait_for("Enter a valid latitude (−90 to 90) and longitude (−180 to 180).")?;
    }
    replace(&mut app, "id:custom-site-lat-input", "52.5")?;
    replace(&mut app, "id:custom-site-lon-input", "181")?;
    app.press("id:custom-site-apply-btn")?;
    app.wait_for("Enter a valid latitude (−90 to 90) and longitude (−180 to 180).")?;
    replace(&mut app, "id:custom-site-lon-input", "13.4")?;
    replace(&mut app, "id:custom-site-timezone-input", "Europe/Berlin")?;
    app.press("id:custom-site-apply-btn")?;
    app.wait_for("text:Coordinates applied: Test wind farm (52.5000, 13.4000) · Europe/Berlin")?;
    app.press("id:site-sheet-close-btn")?;
    app.wait_for_gone("id:site-sheet-close-btn", Duration::from_secs(2))?;
    app.wait_for("text:Test wind farm")?;
    app.press("id:site-picker-btn")?;
    app.wait_for("id:site-sheet-close-btn")?;
    assert_eq!(
        app.screen().input_text("id:custom-site-lat-input")?,
        Some("52.5")
    );
    assert_eq!(
        app.screen().input_text("id:custom-site-lon-input")?,
        Some("13.4")
    );
    Ok(())
}

#[test]
fn settings_remain_interactive_in_dark_mode_with_larger_text() -> Result<(), String> {
    let mut app = start::<SettingsHarness>(storage(true), no_network())?;
    app.set_environment("dark appearance and larger text", |environment| {
        environment.color_scheme = ColorScheme::Dark;
        environment.font_scale = 1.3;
    })?;
    open_settings(&mut app)?;
    app.press("id:settings-ai-provider-row")?;
    app.press("id:ai-proto-gemini")?;
    assert!(app.screen().selected("id:ai-proto-gemini")?);
    app.press("id:settings-close-btn")?;
    app.wait_for_gone("id:settings-close-btn", Duration::from_secs(2))?;
    Ok(())
}

/// A follow-up's rows sit below the earlier answer, never over its tool
/// card: list rows are measured before percentage widths resolve, so the
/// bubbles use fixed margins (a percentage made long answers measure short).
#[test]
fn assistant_follow_up_rows_never_overlap_earlier_answers() -> Result<(), String> {
    let root = Root::of::<App>()
        .url_schemes(["fieldsafety"])
        .tokens(embedded_theme_tokens())
        .translations(embedded_translations());
    let mut config = EngineConfig::new(root);
    config.viewport = Size::new(px(402.0), px(874.0));
    config.environment.os = Os::Ios;
    config.environment.reduce_motion = true;
    config.storage = Some(MemoryStorage::new([
        (OFFLINE_KEY.to_owned(), "1".to_owned()),
        ("hackstem.language_pref.v1".to_owned(), "en".to_owned()),
    ]));
    config.network = Some(no_network());
    let mut app = Headless::start(config).map_err(|error| error.to_string())?;
    app.first_render()?;
    app.open_with_url("fieldsafety://open?tab=assistant")?;
    app.wait_for("id:assistant-input")?;
    app.press("id:chip-move-tomorrow")?;
    app.wait_for("id:tool-card-offline_assess_task_1-0")?;
    for question in [
        "Can I do tower inspection today?",
        "And tomorrow?",
        "What about blade repair at 15:00?",
    ] {
        app.type_text("id:assistant-input", question)?;
        app.press("id:assistant-send-btn")?;
        app.wait_for(&format!("text:{question}"))?;
        app.settle();
        let nodes = app.screen().layout_nodes();
        let cards: Vec<_> = nodes
            .iter()
            .filter(|node| {
                node.test_id
                    .as_deref()
                    .is_some_and(|id| id.starts_with("tool-card-"))
            })
            .map(|node| node.bounds)
            .collect();
        for (text, bubble) in nodes.iter().filter_map(|node| {
            let text = node.text.as_ref()?.text.text.clone();
            text.ends_with('?').then_some((text, node.bounds))
        }) {
            for card in &cards {
                let overlaps = bubble.origin.y < card.origin.y + card.size.height
                    && card.origin.y < bubble.origin.y + bubble.size.height
                    && bubble.origin.x < card.origin.x + card.size.width
                    && card.origin.x < bubble.origin.x + bubble.size.width;
                assert!(
                    !overlaps,
                    "{text:?} at {bubble:?} overlaps a tool card at {card:?}"
                );
            }
        }
    }
    Ok(())
}

/// The decision page's cloud explanation runs on every recompute; while it
/// is in flight the assistant is idle (no "evaluating", questions go out),
/// and leaving the page that started it does not leave anything loading.
#[test]
fn assistant_stays_usable_while_the_decision_explanation_is_in_flight() -> Result<(), String> {
    let pending: Arc<Mutex<Vec<StubReply>>> = Arc::new(Mutex::new(Vec::new()));
    let handoff = pending.clone();
    let network = Arc::new(StubNetwork::new([(
        format!("POST {AI_URL}/chat/completions"),
        StubRoute::Handler(Arc::new(move |_, reply| {
            handoff.lock().expect("pending replies").push(reply);
        })),
    )]));
    let storage = MemoryStorage::new([
        (OFFLINE_KEY.to_owned(), "0".to_owned()),
        (
            AI_KEY.to_owned(),
            serde_json::to_string(&ai_config()).expect("AI config JSON"),
        ),
        (
            "hackstem.weather_provider.v1".to_owned(),
            "fixture".to_owned(),
        ),
    ]);
    let mut app = start::<App>(storage, network.clone())?;
    // A pull to refresh on the decision page recomputes and asks the model
    // to explain the new decision.
    app.drag("id:task-context-row", point(px(0.0), px(300.0)))?;
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while pending.lock().expect("pending replies").is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "the decision explanation never asked the model: {:?}",
            network.requests()
        );
        app.settle();
        std::thread::sleep(Duration::from_millis(20));
    }
    app.press("id:nav-tab-assistant")?;
    assert!(!app.screen().matches("id:assistant-loading")?);
    app.type_text("id:assistant-input", "Earliest safe window please")?;
    assert!(app.screen().enabled("id:assistant-send-btn")?);
    Ok(())
}
