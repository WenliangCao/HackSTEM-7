//! Deep links used by `scripts/verify.sh` to reach every screen without taps:
//! `fieldsafety://open?tab=windows&settings=1`. Android sends them as VIEW intents;
//! iOS passes one at launch in `FIELDSAFETY_LINK` (`SIMCTL_CHILD_FIELDSAFETY_LINK`),
//! because `simctl openurl` shows a confirmation alert.

use hackstem_core::config::{decode_base64_flexible, parse_mwe_config, parse_tasks_config};
use hackstem_core::{LocaleCode, Role};
use nsh_core::prelude::*;

use crate::state::{AppStore, WeatherProviderKind};
use hackstem_providers::AiProtocolKind;

/// What a `fieldsafety://` link asks the app to show.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct LinkTarget {
    pub tab: Option<u32>,
    pub settings: Option<bool>,
    pub sheet: Option<SheetTarget>,
    pub range_7d: Option<bool>,
    pub role: Option<Role>,
    pub offline: Option<bool>,
    pub ai: Option<AiTarget>,
    pub locale: Option<LocaleCode>,
    pub mock_url: Option<String>,
    pub asks: Vec<String>,
    pub reset: bool,
    pub weekly_plan_why: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiTarget {
    Offline,
    Mock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetTarget {
    None,
    Site,
    Task,
}

/// Parses fieldsafety deeplinks. Query values are percent-decoded; repeated `ask` keys keep order.
pub fn parse(url: &str) -> LinkTarget {
    let mut target = LinkTarget::default();
    for (key, value) in query_pairs(url) {
        match key.as_str() {
            "tab" => {
                target.tab = match value.as_str() {
                    "decision" => Some(0),
                    "windows" => Some(1),
                    "assistant" => Some(2),
                    "alerts" => Some(3),
                    _ => None,
                }
            }
            "settings" => {
                target.settings = match value.as_str() {
                    "1" | "true" => Some(true),
                    "0" | "false" => Some(false),
                    _ => None,
                }
            }
            "sheet" => {
                target.sheet = match value.as_str() {
                    "none" | "0" => Some(SheetTarget::None),
                    "site" => Some(SheetTarget::Site),
                    "task" => Some(SheetTarget::Task),
                    _ => None,
                }
            }
            "range" => {
                target.range_7d = match value.as_str() {
                    "7d" | "7days" => Some(true),
                    "24h" => Some(false),
                    _ => None,
                }
            }
            "role" => {
                target.role = match value.as_str() {
                    "manager" | "site_manager" => Some(Role::SiteManager),
                    "technician" | "site_technician" => Some(Role::SiteTechnician),
                    _ => None,
                }
            }
            "offline" => {
                target.offline = match value.as_str() {
                    "1" | "true" => Some(true),
                    "0" | "false" => Some(false),
                    _ => None,
                }
            }
            "ai" => {
                target.ai = match value.as_str() {
                    "offline" => Some(AiTarget::Offline),
                    "mock" => Some(AiTarget::Mock),
                    _ => None,
                }
            }
            "lang" => {
                target.locale = match value.as_str() {
                    "en" => Some(LocaleCode::En),
                    "de" => Some(LocaleCode::De),
                    "es" => Some(LocaleCode::Es),
                    _ => None,
                }
            }
            "mock_url" => target.mock_url = Some(value),
            "ask" => target.asks.push(value),
            "reset" => target.reset = matches!(value.as_str(), "1" | "true"),
            "why" => target.weekly_plan_why = value == "weekly",
            _ => {}
        }
    }
    target
}

/// Applies the launch link (if any), then listens for links for the app's lifetime.
pub fn listen(store: AppStore) {
    if let Ok(url) = std::env::var("FIELDSAFETY_LINK") {
        apply(store, &url);
    }
    spawn(async move {
        loop {
            let url = next_url_scheme_open().await;
            apply(store, &url);
        }
    });
}

fn apply(store: AppStore, url: &str) {
    if url.starts_with("fieldsafety://config") {
        import_config(store, url);
        return;
    }
    let target = parse(url);
    if let Some(locale) = target.locale {
        store.set_locale_code(locale);
    }
    if let Some(tab) = target.tab {
        store.active_tab.set(tab);
    }
    if let Some(open) = target.settings {
        store.settings_open.set(open);
        if open {
            store.site_sheet_open.set(false);
            store.task_sheet_open.set(false);
        }
    }
    if let Some(sheet) = target.sheet {
        match sheet {
            SheetTarget::None => {
                store.site_sheet_open.set(false);
                store.task_sheet_open.set(false);
            }
            SheetTarget::Site => {
                store.settings_open.set(false);
                store.task_sheet_open.set(false);
                store.site_sheet_open.set(true);
            }
            SheetTarget::Task => {
                store.settings_open.set(false);
                store.site_sheet_open.set(false);
                store.task_sheet_open.set(true);
            }
        }
    }
    if let Some(role) = target.role {
        store.select_role(role);
    }
    if let Some(ai) = target.ai {
        let mut config = store.configured_ai();
        match ai {
            AiTarget::Offline => config.protocol = AiProtocolKind::Offline,
            AiTarget::Mock => {
                config.protocol = AiProtocolKind::OpenAiChat;
                let configured_url = target
                    .mock_url
                    .as_deref()
                    .filter(|url| crate::net::is_loopback_http_url(url))
                    .map(str::to_owned)
                    .or_else(|| {
                        std::env::var("FIELDSAFETY_LLM_MOCK_URL")
                            .ok()
                            .filter(|url| crate::net::is_loopback_http_url(url))
                    })
                    .unwrap_or_else(|| "http://127.0.0.1:8788/v1".to_owned());
                config.base_url = configured_url.trim_end_matches('/').to_owned();
                config.model = "llm-mock-demo".to_owned();
                config.api_key = "mock-local-key".to_owned();
            }
        }
        store.set_session_ai_config(config);
    }
    let offline = match target.ai {
        Some(AiTarget::Mock) => Some(false),
        Some(AiTarget::Offline) => target.offline,
        None => target.offline,
    };
    if let Some(offline) = offline
        && store.offline_mode.get_untracked() != offline
    {
        store.toggle_offline(offline);
    }
    if let Some(seven_days) = target.range_7d
        && store.windows_range_7d.get_untracked() != seven_days
    {
        store.set_windows_range_7d(seven_days);
    }
    if target.reset {
        store.reset_copilot_conversation();
    }
    if target.weekly_plan_why {
        store.ask_weekly_plan_why();
    }
    if !target.asks.is_empty() {
        store.active_tab.set(2);
        store.ask_deeplink_questions(target.asks);
    }
}

fn import_config(store: AppStore, url: &str) {
    let mut failures = Vec::new();
    let mut imported = 0;
    let values = query_values(url);

    if let Some(encoded) = values.get("mwe") {
        match decode_text(encoded)
            .and_then(|text| parse_mwe_config(&text).map_err(|error| error.to_string()))
        {
            Ok(config) => {
                store.update_mwe_config(config);
                store.set_weather_provider(WeatherProviderKind::MyWeatherEnergy);
                imported += 1;
            }
            Err(error) => failures.push(error),
        }
    }
    if let Some(encoded) = values.get("tasks") {
        match decode_text(encoded)
            .and_then(|text| parse_tasks_config(&text).map_err(|error| error.to_string()))
        {
            Ok(config) => {
                store.update_tasks_config(config);
                imported += 1;
            }
            Err(error) => failures.push(error),
        }
    }

    let locale = store.locale.get_untracked();
    let status = if failures.is_empty() && imported > 0 {
        localized_import_status(locale, true).to_owned()
    } else if failures.is_empty() {
        localized_import_status(locale, false).to_owned()
    } else {
        format!(
            "{}: {}",
            localized_import_status(locale, false),
            failures.join("; ")
        )
    };
    store.config_import_status.set(status.into());
}

fn decode_text(encoded: &str) -> Result<String, String> {
    let bytes = decode_base64_flexible(encoded).map_err(|error| error.to_string())?;
    String::from_utf8(bytes).map_err(|error| error.to_string())
}

fn query_values(url: &str) -> std::collections::HashMap<String, String> {
    query_pairs(url).into_iter().collect()
}

fn query_pairs(url: &str) -> Vec<(String, String)> {
    let Some((_, query)) = url.split_once('?') else {
        return Vec::new();
    };
    query
        .split('&')
        .filter_map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            Some((percent_decode(key)?, percent_decode(value)?))
        })
        .collect()
}

fn percent_decode(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => decoded.push(b' '),
            b'%' if index + 2 < bytes.len() => {
                let high = (bytes[index + 1] as char).to_digit(16)? as u8;
                let low = (bytes[index + 2] as char).to_digit(16)? as u8;
                decoded.push((high << 4) | low);
                index += 2;
            }
            b'%' => return None,
            byte => decoded.push(byte),
        }
        index += 1;
    }
    String::from_utf8(decoded).ok()
}

fn localized_import_status(locale: hackstem_core::LocaleCode, success: bool) -> &'static str {
    match (locale, success) {
        (hackstem_core::LocaleCode::En, true) => "Configuration imported",
        (hackstem_core::LocaleCode::De, true) => "Konfiguration importiert",
        (hackstem_core::LocaleCode::Es, true) => "Configuración importada",
        (hackstem_core::LocaleCode::En, false) => "Configuration could not be imported",
        (hackstem_core::LocaleCode::De, false) => "Konfiguration konnte nicht importiert werden",
        (hackstem_core::LocaleCode::Es, false) => "No se pudo importar la configuración",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{AppStore, embedded_translations};
    use crate::ui::theme::embedded_theme_tokens;
    use crate::views::assistant::assistant_view;
    use crate::views::decision::task_picker_sheet;
    use nsh_base::button;
    use nsh_core::platform::{HttpBody, Os};
    use nsh_engine::{EngineConfig, Environment, Root};
    use nsh_testing::{Headless, MemoryStorage, StubNetwork, StubResponse, StubRoute};
    use serde_json::{Value, json};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    #[test]
    fn parses_tab_and_settings() {
        assert_eq!(
            parse("fieldsafety://open?tab=alerts&settings=1"),
            LinkTarget {
                tab: Some(3),
                settings: Some(true),
                ..LinkTarget::default()
            }
        );
        assert_eq!(parse("fieldsafety://open?tab=windows").tab, Some(1));
        assert_eq!(parse("fieldsafety://open?settings=0").settings, Some(false));
        assert_eq!(
            parse("fieldsafety://open?sheet=site&range=7d&offline=1"),
            LinkTarget {
                tab: None,
                settings: None,
                sheet: Some(SheetTarget::Site),
                range_7d: Some(true),
                offline: Some(true),
                ..LinkTarget::default()
            }
        );
    }

    #[test]
    fn parses_supported_language_overrides() {
        assert_eq!(
            parse("fieldsafety://open?lang=en").locale,
            Some(LocaleCode::En)
        );
        assert_eq!(
            parse("fieldsafety://open?lang=de").locale,
            Some(LocaleCode::De)
        );
        assert_eq!(
            parse("fieldsafety://open?lang=es").locale,
            Some(LocaleCode::Es)
        );
        assert_eq!(parse("fieldsafety://open?lang=fr").locale, None);
    }

    #[test]
    fn parses_role_overrides_for_mock_scenarios() {
        assert_eq!(
            parse("fieldsafety://open?role=manager").role,
            Some(Role::SiteManager)
        );
        assert_eq!(
            parse("fieldsafety://open?role=technician").role,
            Some(Role::SiteTechnician)
        );
        assert_eq!(parse("fieldsafety://open?role=unknown").role, None);
    }

    #[test]
    fn ignores_unknown_input() {
        assert_eq!(parse("fieldsafety://open"), LinkTarget::default());
        assert_eq!(
            parse("fieldsafety://open?tab=nope&x=1"),
            LinkTarget::default()
        );
    }

    #[test]
    fn parses_encoded_multilingual_questions_in_order() {
        let target = parse(
            "fieldsafety://open?tab=assistant&ai=mock&reset=1&mock_url=http%3A%2F%2Flocalhost%3A8788%2Fv1&ask=Can+I+move+this+task%3F&ask=%E9%82%A3%E5%91%A8%E5%9B%9B%E5%91%A2%EF%BC%9F",
        );
        assert_eq!(target.tab, Some(2));
        assert_eq!(target.ai, Some(AiTarget::Mock));
        assert!(target.reset);
        assert_eq!(target.mock_url.as_deref(), Some("http://localhost:8788/v1"));
        assert_eq!(target.asks, ["Can I move this task?", "那周四呢？"]);
    }

    #[test]
    fn parses_ai_offline_and_weekly_plan_entry() {
        let target = parse("fieldsafety://open?ai=offline&why=weekly");
        assert_eq!(target.ai, Some(AiTarget::Offline));
        assert!(target.weekly_plan_why);
    }

    #[test]
    fn config_links_decode_url_encoded_values_and_reject_malformed_data() {
        let encoded =
            hackstem_core::config::encode_base64_url(b"endpoint = \"http://localhost\"\n");
        let url = format!(
            "fieldsafety://config?mwe={}",
            encoded.replace('-', "%2B").replace('_', "%2F")
        );
        let decoded = query_values(&url);
        assert_eq!(
            decode_text(&decoded["mwe"]).unwrap(),
            "endpoint = \"http://localhost\"\n"
        );
        assert!(decode_text("%%%bad").is_err());
        assert!(parse_mwe_config("[not valid").is_err());
        assert!(parse_tasks_config("[tasks]").is_err());
    }

    #[test]
    fn config_link_accepts_standard_base64_padding_and_encoded_plus() {
        let encoded = hackstem_core::config::encode_base64_url(b"tasks = []");
        let padded = format!("{}=", encoded.replace('-', "+").replace('_', "/"));
        let url = format!("fieldsafety://config?tasks={}", padded.replace('+', "%2B"));
        let values = query_values(&url);
        assert_eq!(decode_text(&values["tasks"]).unwrap(), "tasks = []");
    }

    #[component]
    fn ConfigImportHarness() -> impl IntoElement {
        let store = AppStore::new();
        provide_context(store);
        let mwe = hackstem_core::config::encode_base64_url(
            b"endpoint = \"http://127.0.0.1:8787/forecast\"\nauth_value = \"local secret\"\n",
        );
        let tasks = hackstem_core::config::encode_base64_url(
            b"[[tasks]]\nid = \"ice_repair\"\nrole = \"site_technician\"\npriority = \"high\"\nname = \"Ice repair\"\n[tasks.thresholds.extra.ice_thickness]\nlimit = 1.0\nwarn = 0.5\ndirection = \"max\"\nunit = \"mm\"\nlabel = \"Ice thickness\"\n",
        );
        let valid_url = format!("fieldsafety://config?mwe={mwe}&tasks={tasks}");
        let malformed_url = "fieldsafety://config?mwe=%%%&tasks=%5Btasks%5D";
        view()
            .child(
                button()
                    .test_id("import-config")
                    .on_press(move || import_config(store, &valid_url))
                    .child(text("Import")),
            )
            .child(
                button()
                    .test_id("import-malformed")
                    .on_press(move || import_config(store, malformed_url))
                    .child(text("Import malformed")),
            )
            .child(
                button()
                    .test_id("open-task-picker")
                    .on_press(move || store.task_sheet_open.set(true))
                    .child(text("Choose a task")),
            )
            .child(text(store.config_import_status).test_id("import-status"))
            .child(text(move || store.task_id.get().slug().to_owned()).test_id("active-task"))
            .child(task_picker_sheet())
    }

    #[component]
    fn AssistantDeepLinkHarness() -> impl IntoElement {
        let store = AppStore::new();
        store.push_chat_with_tools(
            true,
            "Old conversation".to_owned(),
            "User".into(),
            None,
            Vec::new(),
            None,
        );
        provide_context(store);
        let offline_link = "fieldsafety://open?tab=assistant&offline=0&ai=offline&reset=1&ask=Can+I+move+this+task+from+Tuesday+to+Wednesday%3F".to_owned();
        let mock_followup_link = "fieldsafety://open?tab=assistant&offline=0&ai=mock&reset=1&mock_url=http%3A%2F%2F127.0.0.1%3A8788%2Fv1&ask=Can%20I%20move%20this%20task%20from%20Tuesday%20to%20Wednesday%3F&ask=What%20about%20Thursday%3F".to_owned();
        let weekly_why_link = "fieldsafety://open?offline=0&ai=mock&reset=1&mock_url=http%3A%2F%2F127.0.0.1%3A8788%2Fv1&why=weekly".to_owned();
        view()
            .flex_1()
            .child(
                button()
                    .test_id("launch-offline-ask")
                    .on_press(move || apply(store, &offline_link))
                    .child(text("Offline ask")),
            )
            .child(
                button()
                    .test_id("launch-mock-followup")
                    .on_press(move || apply(store, &mock_followup_link))
                    .child(text("Mock follow-up")),
            )
            .child(
                button()
                    .test_id("launch-weekly-why")
                    .on_press(move || apply(store, &weekly_why_link))
                    .child(text("Weekly why")),
            )
            .child(
                text(move || format!("{:?}", store.ai_config.with(|config| config.protocol)))
                    .test_id("active-ai-protocol"),
            )
            .child(
                text(move || format!("{:?}:{}", store.role.get(), store.windows_range_7d.get()))
                    .test_id("active-role-range"),
            )
            .child(assistant_view())
    }

    #[component]
    fn LocaleDeepLinkHarness() -> impl IntoElement {
        let store = AppStore::new();
        provide_context(store);
        view()
            .child(
                button()
                    .test_id("locale-en")
                    .on_press(move || apply(store, "fieldsafety://open?lang=en"))
                    .child(text("English")),
            )
            .child(
                button()
                    .test_id("locale-de")
                    .on_press(move || apply(store, "fieldsafety://open?lang=de"))
                    .child(text("Deutsch")),
            )
            .child(
                button()
                    .test_id("locale-es")
                    .on_press(move || apply(store, "fieldsafety://open?lang=es"))
                    .child(text("Español")),
            )
            .child(text(move || store.locale.get().as_str().to_owned()).test_id("locale-code"))
    }

    #[test]
    fn language_deeplinks_update_the_app_locale() -> Result<(), String> {
        let root = Root::of::<LocaleDeepLinkHarness>()
            .tokens(embedded_theme_tokens())
            .translations(embedded_translations());
        let mut app = Headless::start(EngineConfig {
            environment: Environment {
                os: Os::MacOs,
                reduce_motion: true,
                ..Environment::default()
            },
            storage: Some(MemoryStorage::new([])),
            ..EngineConfig::new(root)
        })
        .map_err(|error| error.to_string())?;
        app.first_render()?;

        for (button_id, expected_locale) in [
            ("locale-en", "en"),
            ("locale-de", "de"),
            ("locale-es", "es"),
        ] {
            app.press(&format!("id:{button_id}"))?;
            app.wait_for("id:locale-code")?;
            assert!(
                app.screen().texts().contains(&expected_locale),
                "expected locale {expected_locale}, got {:?}",
                app.screen().texts()
            );
        }
        Ok(())
    }

    fn copilot_stub_network(tool_name: &'static str) -> (Arc<StubNetwork>, Arc<Mutex<Vec<Value>>>) {
        let count = Arc::new(AtomicUsize::new(0));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let request_count = Arc::clone(&count);
        let captured_requests = Arc::clone(&requests);
        let route = StubRoute::Handler(Arc::new(move |request, reply| {
            let body = match &request.body {
                HttpBody::Bytes(bytes) => {
                    serde_json::from_slice::<Value>(bytes).expect("mock Copilot request is JSON")
                }
                _ => panic!("mock Copilot request has a byte body"),
            };
            captured_requests
                .lock()
                .expect("captured request mutex")
                .push(body);
            let index = request_count.fetch_add(1, Ordering::SeqCst);
            let response_body = if index.is_multiple_of(2) {
                let arguments = if tool_name == "plan_week" {
                    json!({
                        "tasks": ["crane_operation"],
                        "site": "hardegsen",
                        "crew_size": 1,
                        "from_date": "2026-12-03",
                        "days": 7
                    })
                } else {
                    json!({
                        "task": "blade_delamination_repair",
                        "site": "hardegsen",
                        "date": "2026-12-04",
                        "start": 8,
                        "end": 16
                    })
                };
                json!({
                    "choices": [{
                        "message": {
                            "role": "assistant",
                            "content": null,
                            "tool_calls": [{
                                "id": format!("call_{index}"),
                                "type": "function",
                                "function": {
                                    "name": tool_name,
                                    "arguments": arguments.to_string()
                                }
                            }]
                        }
                    }]
                })
            } else if tool_name == "plan_week" {
                json!({"choices": [{"message": {"content": "Plan checked against deterministic schedule."}}]})
            } else {
                json!({"choices": [{"message": {"content": format!("Grounded answer {}.", index / 2 + 1)}}]})
            };
            let mut response = StubResponse::default();
            response.status = 200;
            response.body = response_body.to_string().into_bytes();
            reply.send(response);
        }));
        let network = Arc::new(StubNetwork::new([(
            "POST http://127.0.0.1:8788/v1/chat/completions".to_owned(),
            route,
        )]));
        (network, requests)
    }

    const AI_CONFIG_KEY: &str = "hackstem.ai_config.v1";
    const SAVED_AI_CONFIG: &str = r#"{"protocol":"gemini","base_url":"https://example.invalid","api_key":"","model":"saved-model","timeout_secs":20}"#;

    fn assistant_deeplink_storage() -> Arc<MemoryStorage> {
        MemoryStorage::new([(AI_CONFIG_KEY.into(), SAVED_AI_CONFIG.into())])
    }

    fn start_assistant_deeplink_test(
        network: Arc<StubNetwork>,
        storage: Arc<MemoryStorage>,
    ) -> Result<Headless, String> {
        let root = Root::of::<AssistantDeepLinkHarness>()
            .tokens(embedded_theme_tokens())
            .translations(embedded_translations());
        let mut app = Headless::start(EngineConfig {
            environment: Environment {
                os: Os::MacOs,
                reduce_motion: true,
                ..Environment::default()
            },
            network: Some(network),
            storage: Some(storage),
            ..EngineConfig::new(root)
        })
        .map_err(|error| error.to_string())?;
        app.first_render()?;
        Ok(app)
    }

    #[test]
    fn offline_question_deeplink_resets_conversation_and_uses_offline_advisor() -> Result<(), String>
    {
        let storage = assistant_deeplink_storage();
        let mut app =
            start_assistant_deeplink_test(Arc::new(StubNetwork::default()), storage.clone())?;
        assert!(app.shows("Gemini"));
        app.press("id:launch-offline-ask")?;
        app.wait_for("id:tool-card-offline_assess_task_1-0")?;
        assert!(!app.shows("Old conversation"));
        assert!(app.shows("Offline advisor"));
        assert!(app.shows("Can I move this task from Tuesday to Wednesday?"));
        assert!(app.shows("Offline"));
        assert_eq!(storage.entries()[AI_CONFIG_KEY], SAVED_AI_CONFIG);
        Ok(())
    }

    #[test]
    fn repeated_mock_asks_wait_for_history_before_followup() -> Result<(), String> {
        let (network, requests) = copilot_stub_network("assess_task");
        let storage = assistant_deeplink_storage();
        let mut app = start_assistant_deeplink_test(network, storage.clone())?;
        assert!(app.shows("Gemini"));
        app.press("id:launch-mock-followup")?;
        app.wait_for("Grounded answer 2.")?;
        assert!(!app.shows("Old conversation"));
        assert!(app.shows("OpenAiChat"));
        assert_eq!(storage.entries()[AI_CONFIG_KEY], SAVED_AI_CONFIG);
        let requests = requests.lock().map_err(|error| error.to_string())?;
        assert_eq!(requests.len(), 4);
        let second_turn = requests[2]["messages"]
            .as_array()
            .ok_or("second turn messages missing")?;
        assert!(second_turn.iter().any(|message| {
            message["role"] == "user"
                && message["content"].as_str().is_some_and(|content| {
                    content.contains("Can I move this task from Tuesday to Wednesday?")
                })
        }));
        assert!(second_turn.iter().any(|message| {
            // The reply starts with the deterministic verdict line, then the model's text.
            message["role"] == "assistant"
                && message["content"]
                    .as_str()
                    .is_some_and(|content| content.ends_with("Grounded answer 1."))
        }));
        assert!(second_turn.iter().any(|message| {
            message["role"] == "user"
                && message["content"]
                    .as_str()
                    .is_some_and(|content| content.contains("What about Thursday?"))
        }));
        Ok(())
    }

    #[test]
    fn weekly_why_deeplink_uses_the_copilot_plan_week_tool() -> Result<(), String> {
        let (network, requests) = copilot_stub_network("plan_week");
        let mut app = start_assistant_deeplink_test(network, MemoryStorage::new([]))?;
        app.press("id:launch-weekly-why")?;
        app.wait_for("Plan checked against deterministic schedule.")?;
        app.wait_for("Weekly crew plan")?;
        assert!(app.shows("Explain this week's plan for Hardegsen Wind Farm with 1 crew."));
        assert!(app.shows("SiteManager:true"));
        assert!(app.shows("llm-mock-demo"));
        assert!(!app.shows("Unverified response replaced"));
        let requests = requests.lock().map_err(|error| error.to_string())?;
        let copilot_requests: Vec<_> = requests
            .iter()
            .filter(|request| request["tools"].is_array())
            .collect();
        assert_eq!(copilot_requests.len(), 2);
        assert_eq!(copilot_requests[0]["messages"][1]["role"], "user");
        assert!(
            copilot_requests[0]["messages"][1]["content"]
                .as_str()
                .is_some_and(|content| content.contains("Explain this week's plan"))
        );
        Ok(())
    }

    #[test]
    fn config_deeplink_import_updates_device_settings_and_reports_errors() -> Result<(), String> {
        let storage = MemoryStorage::new([("hackstem.offline_mode.v1".into(), "1".into())]);
        let mut app = Headless::start(EngineConfig {
            storage: Some(storage.clone()),
            environment: Environment::default(),
            ..EngineConfig::new(
                Root::of::<ConfigImportHarness>()
                    .tokens(embedded_theme_tokens())
                    .translations(embedded_translations()),
            )
        })
        .map_err(|error| error.to_string())?;
        app.first_render()?;
        app.press("id:import-config")?;
        app.wait_for("Configuration imported")?;
        assert_eq!(
            storage.entries()["hackstem.weather_provider.v1"],
            "my_weather_energy"
        );
        let mwe: serde_json::Value =
            serde_json::from_str(&storage.entries()["hackstem.mwe_config.v1"])
                .map_err(|error| error.to_string())?;
        assert_eq!(mwe["auth_value"], "local secret");
        let tasks: serde_json::Value =
            serde_json::from_str(&storage.entries()["hackstem.tasks_config.v1"])
                .map_err(|error| error.to_string())?;
        assert_eq!(tasks["tasks"][0]["id"], "ice_repair");
        assert_eq!(
            tasks["tasks"][0]["thresholds"]["extra"]["ice_thickness"]["limit"],
            1.0
        );
        app.press("id:open-task-picker")?;
        app.wait_for("id:task-ice_repair")?;
        app.press("id:task-ice_repair")?;
        assert!(app.shows("ice_repair"));

        app.press("id:import-malformed")?;
        app.wait_for("text:/^Configuration could not be imported:/")?;
        Ok(())
    }
}
