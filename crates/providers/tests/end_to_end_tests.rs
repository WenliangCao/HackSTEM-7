use std::hint::black_box;
use std::time::{Duration as WallDuration, Instant};

use chrono::{Duration, FixedOffset, NaiveDateTime, Timelike};
use hackstem_core::config::{
    load_embedded_app_config, load_embedded_providers_config, load_embedded_sites_config,
    load_embedded_tasks_config,
};
use hackstem_core::{
    Action, AdvisorOutput, AlertChannel, AlertSeverity, CautionReason, EvalOptions, ForecastSeries,
    LocaleCode, MetricKind, MetricStatus, PlannedPeriod, RiskLevel, Role, TaskId, TimeWindow,
    WhatIfIntentKind, alerts, cache, evaluator, intent, offline_advisor, sms, what_if,
};
use hackstem_providers::ai::anthropic::AnthropicProtocol;
use hackstem_providers::ai::gemini::GeminiProtocol;
use hackstem_providers::ai::openai_chat::OpenAiChatProtocol;
use hackstem_providers::ai::openai_responses::OpenAiResponsesProtocol;
use hackstem_providers::ai::prompt::{build_intent_prompt, build_what_if_explanation_prompt};
use hackstem_providers::weather::fixture::FixtureProvider;
use hackstem_providers::weather::open_meteo::OpenMeteoProvider;
use hackstem_providers::{
    AiConfig, AiPrompt, AiProtocol, AiProtocolKind, HttpMethod, HttpResponse, WeatherFetchSpec,
    WeatherProvider,
};
use serde_json::{Value, json};

const WEEK_HOURS: usize = 168;
const ICON_D2_HOURS: usize = 48;
const LOCALES: [LocaleCode; 3] = [LocaleCode::En, LocaleCode::De, LocaleCode::Es];

fn datetime(value: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S").expect("valid scenario timestamp")
}

fn berlin_epoch(time: NaiveDateTime) -> i64 {
    time.and_local_timezone(FixedOffset::east_opt(3600).expect("December CET offset"))
        .single()
        .expect("unambiguous December local time")
        .timestamp_millis()
}

fn planned_day_shift() -> PlannedPeriod {
    PlannedPeriod {
        start: datetime("2026-12-03T08:00:00"),
        end: datetime("2026-12-03T16:00:00"),
    }
}

fn fetch_spec(start: NaiveDateTime) -> WeatherFetchSpec {
    WeatherFetchSpec {
        site: load_embedded_sites_config()
            .expect("embedded sites.toml")
            .find("hardegsen")
            .expect("configured Hardegsen site")
            .clone(),
        from_epoch_ms: berlin_epoch(start),
        to_epoch_ms: berlin_epoch(start + Duration::hours(WEEK_HOURS as i64)),
        forecast_days: 7,
    }
}

fn fixture_forecast() -> ForecastSeries {
    let spec = fetch_spec(planned_day_shift().start);
    assert!(
        FixtureProvider
            .build_requests(&spec)
            .expect("fixture needs no HTTP requests")
            .is_empty()
    );
    FixtureProvider
        .parse_responses(&spec, &[], 0)
        .expect("real embedded hardegsen_demo.json")
}

fn json_response(payload: Value) -> HttpResponse {
    HttpResponse {
        status: 200,
        body: serde_json::to_vec(&payload).expect("serializable simulated response"),
    }
}

fn seven_day_open_meteo_forecast() -> ForecastSeries {
    let start = datetime("2026-12-03T00:00:00");
    let spec = fetch_spec(start);
    let provider = OpenMeteoProvider::new(
        load_embedded_providers_config()
            .expect("embedded providers.toml")
            .open_meteo,
    );
    let requests = provider.build_requests(&spec).expect("weather requests");
    assert_eq!(requests.len(), 2);
    for request in &requests {
        assert_eq!(request.method, HttpMethod::Get);
        assert!(request.url.contains("wind_speed_unit=ms"));
        assert!(request.url.contains("timezone=Europe%2FBerlin"));
    }
    assert!(requests[0].url.contains("forecast_days=7"));
    assert!(requests[1].url.contains("models=icon_d2"));
    assert!(requests[1].url.contains("hourly=lightning_potential"));
    assert!(requests[1].url.contains("forecast_days=2"));

    let mut time = Vec::with_capacity(WEEK_HOURS);
    let mut wind = Vec::with_capacity(WEEK_HOURS);
    let mut gusts = Vec::with_capacity(WEEK_HOURS);
    let mut precipitation = Vec::with_capacity(WEEK_HOURS);
    let mut temperature = Vec::with_capacity(WEEK_HOURS);
    let mut humidity = Vec::with_capacity(WEEK_HOURS);
    let mut visibility = Vec::with_capacity(WEEK_HOURS);
    let mut snowfall = Vec::with_capacity(WEEK_HOURS);
    let mut weather_code = Vec::with_capacity(WEEK_HOURS);
    let mut cape = Vec::with_capacity(WEEK_HOURS);
    let mut lpi = Vec::with_capacity(ICON_D2_HOURS);

    for index in 0..WEEK_HOURS {
        let local_time = start + Duration::hours(index as i64);
        let hour = local_time.hour();
        let day = index / 24;
        let daylight = (8..18).contains(&hour);
        let storm = matches!(day, 0 | 2) && (14..18).contains(&hour);
        let unstable = day == 4 && (13..17).contains(&hour);
        time.push(local_time.format("%Y-%m-%dT%H:%M").to_string());
        wind.push(if storm {
            12.0
        } else {
            5.0 + f64::from(hour % 4) * 0.5
        });
        gusts.push(if storm {
            17.0
        } else {
            7.0 + f64::from(hour % 4) * 0.5
        });
        precipitation.push(if storm {
            3.0
        } else if unstable {
            0.4
        } else {
            0.0
        });
        temperature.push(if daylight {
            8.0 + f64::from(hour % 5) * 0.5
        } else {
            4.0
        });
        humidity.push(if storm {
            96.0
        } else if daylight {
            76.0
        } else {
            88.0
        });
        visibility.push(if storm { 3500.0 } else { 15000.0 });
        snowfall.push(0.0);
        weather_code.push(if storm {
            95
        } else if unstable {
            3
        } else {
            1
        });
        cape.push(if storm {
            1500.0
        } else if unstable {
            750.0
        } else {
            50.0
        });
        if index < ICON_D2_HOURS {
            lpi.push(if storm { 8.0 } else { 0.0 });
        }
    }

    let forecast_response = json_response(json!({
        "latitude": spec.site.lat,
        "longitude": spec.site.lon,
        "generationtime_ms": 0.45,
        "utc_offset_seconds": 3600,
        "timezone": spec.site.timezone,
        "timezone_abbreviation": "CET",
        "elevation": 218.0,
        "hourly_units": {
            "time": "iso8601", "wind_speed_10m": "m/s", "wind_gusts_10m": "m/s",
            "precipitation": "mm", "temperature_2m": "°C", "relative_humidity_2m": "%",
            "visibility": "m", "snowfall": "cm", "weather_code": "wmo code", "cape": "J/kg"
        },
        "hourly": {
            "time": time, "wind_speed_10m": wind, "wind_gusts_10m": gusts,
            "precipitation": precipitation, "temperature_2m": temperature,
            "relative_humidity_2m": humidity, "visibility": visibility,
            "snowfall": snowfall, "weather_code": weather_code, "cape": cape
        }
    }));
    let lightning_response = json_response(json!({
        "latitude": spec.site.lat,
        "longitude": spec.site.lon,
        "utc_offset_seconds": 3600,
        "timezone": spec.site.timezone,
        "hourly_units": {"time": "iso8601", "lightning_potential": "J/kg"},
        "hourly": {"time": &time[..ICON_D2_HOURS], "lightning_potential": lpi}
    }));
    provider
        .parse_responses(
            &spec,
            &[forecast_response, lightning_response],
            spec.from_epoch_ms,
        )
        .expect("168-hour Open-Meteo forecast with 48-hour ICON-D2 supplement")
}

fn assert_advice_fields(advice: &AdvisorOutput, locale: LocaleCode) {
    for field in [
        &advice.headline,
        &advice.what,
        &advice.why,
        &advice.who,
        &advice.action_text,
    ] {
        assert!(
            !field.trim().is_empty(),
            "missing {} advice field",
            locale.as_str()
        );
    }
    assert_eq!(advice.source_label, "Offline Deterministic");
    assert!(advice.who.contains(match locale {
        LocaleCode::En => "Site Technician",
        LocaleCode::De => "Servicetechnik",
        LocaleCode::Es => "Técnico de campo",
    }));
}

fn assert_safe_window(forecast: &ForecastSeries, task_id: TaskId, window: &TimeWindow) {
    let tasks = load_embedded_tasks_config().expect("embedded tasks.toml");
    let task = tasks.find(&task_id).expect("configured task");
    let hours: Vec<_> = forecast
        .hours
        .iter()
        .filter(|hour| hour.local_time >= window.start && hour.local_time < window.end)
        .collect();
    assert_eq!(
        hours.len(),
        window.hours,
        "window must have complete forecast coverage"
    );
    assert_eq!(
        window.end - window.start,
        Duration::hours(window.hours as i64)
    );
    for (index, hour) in hours.into_iter().enumerate() {
        assert_eq!(
            hour.local_time,
            window.start + Duration::hours(index as i64)
        );
        assert!(
            evaluator::evaluate_hour(hour, task).suitable,
            "unsafe {task_id:?} window hour"
        );
    }
}

#[test]
fn hardegsen_blade_repair_to_offline_alert_sms_and_three_language_advice() {
    let app = load_embedded_app_config().expect("embedded app.toml");
    let tasks = load_embedded_tasks_config().expect("embedded tasks.toml");
    let providers = load_embedded_providers_config().expect("embedded providers.toml");
    assert_eq!(providers.open_meteo.wind_speed_unit, "ms");
    let forecast = fixture_forecast();
    assert_eq!(forecast.source, "fixture");
    assert_eq!(forecast.site.id, "hardegsen");
    let task = tasks
        .find(TaskId::BladeDelaminationRepair)
        .expect("blade repair");
    let report = evaluator::evaluate(
        &forecast,
        Role::SiteTechnician,
        task,
        planned_day_shift(),
        EvalOptions {
            now_epoch_ms: forecast.fetched_at_epoch_ms,
            stale_after_hours: app.stale_after_hours,
            post_window_buffer_hours: app.post_window_buffer_hours,
            default_working_hours: Some(app.working_hours),
        },
    );
    assert_eq!(report.action, Action::Go);
    assert_eq!(report.risk_level, RiskLevel::Caution);
    assert!(!report.is_stale);
    assert!(!report.uses_estimated_lightning);
    assert!(
        report
            .primary_hazards
            .contains(&MetricKind::LightningProbabilityPct)
    );
    let window = report.recommended_window.as_ref().expect("morning window");
    assert_eq!(window.start, datetime("2026-12-03T08:00:00"));
    assert_eq!(window.end, datetime("2026-12-03T14:00:00"));
    assert_eq!(window.hours, 6);
    assert_safe_window(&forecast, task.id.clone(), window);
    let onset = datetime("2026-12-03T14:00:00");
    assert!(report.caution_reasons.iter().any(|reason| matches!(
        reason,
        CautionReason::PostWindowHazard { hazard_at, metrics }
            if *hazard_at == onset && metrics.contains(&MetricKind::LightningProbabilityPct)
    )));

    let timeline = alerts::generate_alert_timeline(&report);
    assert!(
        timeline
            .windows(2)
            .all(|pair| pair[0].trigger_epoch_ms <= pair[1].trigger_epoch_ms)
    );
    let warning_time = onset - Duration::hours(1);
    let warning_epoch = berlin_epoch(warning_time);
    let pre_armed = timeline
        .iter()
        .find(|alert| {
            alert.channel == AlertChannel::PreArmedOffline
                && alert.trigger_at == warning_time
                && alert.hazards.contains(&MetricKind::LightningProbabilityPct)
        })
        .expect("pre-armed lightning alert one hour before onset");
    assert_eq!(pre_armed.trigger_epoch_ms, warning_epoch);
    assert_eq!(pre_armed.severity, AlertSeverity::Critical);
    assert_eq!(pre_armed.role, Role::SiteTechnician);
    assert_eq!(pre_armed.task, task.id);
    assert_eq!(pre_armed.site_id, forecast.site.id);
    assert!(pre_armed.detail.contains("2026-12-03 14:00"));
    assert!(
        alerts::due_pre_armed_alerts(&timeline, warning_epoch - 60_000, warning_epoch - 1)
            .is_empty()
    );
    assert_eq!(
        alerts::due_pre_armed_alerts(&timeline, warning_epoch - 1, warning_epoch),
        vec![pre_armed.clone()]
    );
    assert!(alerts::due_pre_armed_alerts(&timeline, warning_epoch, warning_epoch + 1).is_empty());

    let message = sms::format_sms_alert(&report);
    assert!(message.chars().count() <= 160, "oversized SMS: {message}");
    assert!(message.is_ascii());
    for required in [
        "[SAFE-ALERT]",
        "Hardegsen",
        "Blade Repair",
        "GO",
        "CAUTION",
        "08:00-14:00",
    ] {
        assert!(
            message.contains(required),
            "missing {required} in SMS: {message}"
        );
    }
    assert!(message.contains("Risk:"));

    for locale in LOCALES {
        let advice = offline_advisor::explain_assessment(&report, locale);
        assert_advice_fields(&advice, locale);
        assert_eq!(
            advice.headline,
            match locale {
                LocaleCode::En => "Proceed with caution",
                LocaleCode::De => "Mit Vorsicht arbeiten",
                LocaleCode::Es => "Trabajar con precaución",
            }
        );
        assert!(advice.why.contains(match locale {
            LocaleCode::En => "lightning",
            LocaleCode::De => "Blitzgefahr",
            LocaleCode::Es => "rayos",
        }));
        assert!(advice.what.contains("Hardegsen"));
        assert!(advice.action_text.contains("2026-12-03 08:00"));
        assert!(advice.action_text.contains("2026-12-03 14:00"));
    }
}

fn simulated_intent_response(kind: AiProtocolKind, strict_json: &str) -> HttpResponse {
    json_response(match kind {
        AiProtocolKind::OpenAiChat => json!({
            "id": "chatcmpl-e2e", "object": "chat.completion", "created": 1796299200,
            "model": "integration-test-model",
            "choices": [{"index": 0, "message": {"role": "assistant", "content": strict_json}, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 320, "completion_tokens": 55, "total_tokens": 375}
        }),
        AiProtocolKind::OpenAiResponses => json!({
            "id": "resp-e2e", "object": "response", "status": "completed",
            "model": "integration-test-model",
            "output": [{"id": "msg-e2e", "type": "message", "status": "completed", "role": "assistant",
                "content": [{"type": "output_text", "text": strict_json, "annotations": []}]}],
            "usage": {"input_tokens": 320, "output_tokens": 55, "total_tokens": 375}
        }),
        AiProtocolKind::Anthropic => json!({
            "id": "msg-e2e", "type": "message", "role": "assistant", "model": "integration-test-model",
            "content": [{"type": "text", "text": strict_json}], "stop_reason": "end_turn", "stop_sequence": null,
            "usage": {"input_tokens": 320, "output_tokens": 55}
        }),
        AiProtocolKind::Gemini => json!({
            "candidates": [{"index": 0, "content": {"role": "model", "parts": [{"text": strict_json}]},
                "finishReason": "STOP", "safetyRatings": []}],
            "usageMetadata": {"promptTokenCount": 320, "candidatesTokenCount": 55, "totalTokenCount": 375}
        }),
        AiProtocolKind::Offline => panic!("offline advice does not use a cloud protocol"),
    })
}

fn assert_prompt_request(protocol: &dyn AiProtocol, config: &AiConfig, prompt: &AiPrompt) {
    let request = protocol
        .build_request(config, prompt)
        .expect("build cloud request");
    assert_eq!(request.method, HttpMethod::Post);
    let body: Value = serde_json::from_slice(request.body.as_deref().expect("JSON request body"))
        .expect("valid request JSON");
    let (system, user) = match protocol.kind() {
        AiProtocolKind::OpenAiChat => {
            assert!(request.url.ends_with("/chat/completions"));
            if prompt.expect_json {
                assert_eq!(body["response_format"]["type"], "json_object");
            }
            (
                &body["messages"][0]["content"],
                &body["messages"][1]["content"],
            )
        }
        AiProtocolKind::OpenAiResponses => {
            assert!(request.url.ends_with("/responses"));
            if prompt.expect_json {
                assert_eq!(body["text"]["format"]["type"], "json_object");
            }
            (&body["instructions"], &body["input"])
        }
        AiProtocolKind::Anthropic => {
            assert!(request.url.ends_with("/messages"));
            (&body["system"], &body["messages"][0]["content"])
        }
        AiProtocolKind::Gemini => {
            assert!(request.url.ends_with(":generateContent"));
            if prompt.expect_json {
                assert_eq!(
                    body["generationConfig"]["responseMimeType"],
                    "application/json"
                );
            }
            (
                &body["systemInstruction"]["parts"][0]["text"],
                &body["contents"][0]["parts"][0]["text"],
            )
        }
        AiProtocolKind::Offline => panic!("expected a cloud protocol"),
    };
    assert_eq!(system.as_str(), Some(prompt.system.as_str()));
    assert_eq!(user.as_str(), Some(prompt.user.as_str()));
}

fn assert_what_if_pipeline(protocol: &dyn AiProtocol) {
    let forecast = fixture_forecast();
    let sites = load_embedded_sites_config().expect("embedded sites.toml");
    let tasks = load_embedded_tasks_config().expect("embedded tasks.toml");
    let tomorrow = datetime("2026-12-04T00:00:00").date();
    let question_time = datetime("2026-12-03T13:00:00");
    let config = AiConfig {
        protocol: protocol.kind(),
        base_url: "https://ai.example.invalid/v1".into(),
        api_key: "integration-test-key".into(),
        model: "integration-test-model".into(),
        timeout_secs: 20,
        reasoning_effort: String::new(),
    };

    for (question, kind, second_task) in [
        (
            "Can I move blade repair to tomorrow?",
            WhatIfIntentKind::Reschedule,
            None,
        ),
        (
            "Can one technician do blade repair and tower inspection tomorrow?",
            WhatIfIntentKind::ChainTasks,
            Some(TaskId::TowerNacelleInspection),
        ),
    ] {
        let prompt = build_intent_prompt(
            question,
            Role::SiteTechnician,
            &forecast.site,
            &sites.sites,
            &question_time.date().to_string(),
        );
        assert!(prompt.expect_json);
        let context: Value = serde_json::from_str(&prompt.user).expect("intent prompt context");
        assert_eq!(context["question"], question);
        assert_eq!(context["today_iso"], "2026-12-03");
        assert_eq!(context["current_role"], "site_technician");
        assert_prompt_request(protocol, &config, &prompt);

        let strict_json = json!({
            "intent": kind, "task": "blade_delamination_repair", "site": "hardegsen",
            "target_day": "2026-12-04", "second_task": second_task
        })
        .to_string();
        let extracted = protocol
            .parse_response(&simulated_intent_response(protocol.kind(), &strict_json))
            .expect("extract strict intent from realistic cloud response");
        let parsed = intent::parse_and_validate_intent(&extracted, &sites.sites)
            .expect("validate cloud intent against configured sites and task enums");
        assert_eq!(parsed.intent, kind);
        assert_eq!(parsed.task, TaskId::BladeDelaminationRepair);
        assert_eq!(parsed.target_day, Some(tomorrow));
        assert_eq!(parsed.second_task, second_task);

        let result = what_if::solve(
            &parsed,
            &forecast,
            Role::SiteTechnician,
            &tasks,
            planned_day_shift(),
            EvalOptions::new(berlin_epoch(question_time)),
        )
        .expect("real evaluator-backed what-if solver");
        assert!(
            result.feasible,
            "{:?}: {question}: {:?}",
            protocol.kind(),
            result.summary_facts
        );
        assert_eq!(result.primary_report.action, Action::Go);
        assert_eq!(result.primary_report.task, TaskId::BladeDelaminationRepair);
        assert_eq!(result.primary_report.role, Role::SiteTechnician);
        assert_eq!(
            result.primary_report.planned.start,
            datetime("2026-12-04T08:00:00")
        );
        assert_eq!(
            result.primary_report.planned.end,
            datetime("2026-12-04T16:00:00")
        );
        let recommended = result
            .primary_report
            .recommended_window
            .as_ref()
            .expect("tomorrow repair window");
        assert_eq!(recommended.start.date(), tomorrow);
        assert!(recommended.start >= result.primary_report.planned.start);
        assert!(recommended.end <= result.primary_report.planned.end);
        assert!(recommended.hours >= 3);
        assert_safe_window(&forecast, TaskId::BladeDelaminationRepair, recommended);

        if kind == WhatIfIntentKind::ChainTasks {
            let secondary = result
                .secondary_report
                .as_ref()
                .expect("real inspection report");
            assert_eq!(secondary.task, TaskId::TowerNacelleInspection);
            let (repair, inspection) = result
                .chained_windows
                .as_ref()
                .expect("non-overlapping task schedule");
            assert_eq!(repair.hours, 3);
            assert_eq!(inspection.hours, 2);
            assert!(repair.end <= inspection.start || inspection.end <= repair.start);
            for window in [repair, inspection] {
                assert_eq!(window.start.date(), tomorrow);
                assert!(
                    window.end
                        <= tomorrow
                            .succ_opt()
                            .expect("following day")
                            .and_time(chrono::NaiveTime::MIN)
                );
            }
            assert_safe_window(&forecast, TaskId::BladeDelaminationRepair, repair);
            assert_safe_window(&forecast, TaskId::TowerNacelleInspection, inspection);
        } else {
            assert!(result.secondary_report.is_none());
            assert!(result.chained_windows.is_none());
        }

        for locale in LOCALES {
            let explanation = build_what_if_explanation_prompt(&result, question, locale);
            let facts: Value = serde_json::from_str(&explanation.user).expect("explanation facts");
            assert_eq!(facts["question"], question);
            assert_eq!(facts["feasible"], true);
            assert_eq!(
                facts["primary_report"],
                serde_json::to_value(&result.primary_report).expect("report JSON")
            );
            assert_eq!(
                facts["secondary_report"],
                serde_json::to_value(&result.secondary_report).expect("secondary JSON")
            );
            assert_eq!(
                facts["chained_windows"],
                serde_json::to_value(&result.chained_windows).expect("schedule JSON")
            );
            assert_prompt_request(protocol, &config, &explanation);
            let advice = offline_advisor::explain_what_if(&result, locale);
            assert_advice_fields(&advice, locale);
            assert!(advice.what.contains("2026-12-04"));
            if let Some((repair, inspection)) = &result.chained_windows {
                for time in [repair.start, repair.end, inspection.start, inspection.end] {
                    assert!(
                        advice
                            .what
                            .contains(&time.format("%Y-%m-%d %H:%M").to_string())
                    );
                }
                assert_eq!(
                    advice.headline,
                    match locale {
                        LocaleCode::En => "Both tasks fit without overlap",
                        LocaleCode::De => "Beide Aufgaben passen ohne Überschneidung",
                        LocaleCode::Es => "Ambas tareas caben sin solaparse",
                    }
                );
            } else {
                assert!(
                    advice
                        .action_text
                        .contains(&recommended.start.format("%Y-%m-%d %H:%M").to_string())
                );
                assert!(
                    advice
                        .action_text
                        .contains(&recommended.end.format("%Y-%m-%d %H:%M").to_string())
                );
                assert!(advice.headline.starts_with(match locale {
                    LocaleCode::En => "Rescheduling:",
                    LocaleCode::De => "Umplanung:",
                    LocaleCode::Es => "Reprogramación:",
                }));
            }
        }
    }
}

#[test]
fn openai_chat_intent_to_real_what_if_and_multilingual_offline_advice() {
    assert_what_if_pipeline(&OpenAiChatProtocol);
}

#[test]
fn openai_responses_intent_to_real_what_if_and_multilingual_offline_advice() {
    assert_what_if_pipeline(&OpenAiResponsesProtocol);
}

#[test]
fn anthropic_intent_to_real_what_if_and_multilingual_offline_advice() {
    assert_what_if_pipeline(&AnthropicProtocol);
}

#[test]
fn gemini_intent_to_real_what_if_and_multilingual_offline_advice() {
    assert_what_if_pipeline(&GeminiProtocol);
}

#[test]
fn open_meteo_week_and_icon_d2_to_all_six_tasks_for_both_role_horizons() {
    let forecast = seven_day_open_meteo_forecast();
    assert_eq!(forecast.source, "open_meteo");
    assert_eq!(forecast.hours.len(), WEEK_HOURS);
    assert_eq!(
        forecast.hours[0].local_time,
        datetime("2026-12-03T00:00:00")
    );
    assert_eq!(
        forecast.hours[167].local_time,
        datetime("2026-12-09T23:00:00")
    );
    assert_eq!(
        forecast.hours[0].epoch_ms,
        berlin_epoch(forecast.hours[0].local_time)
    );
    assert!(
        forecast
            .hours
            .iter()
            .all(|hour| hour.lightning_is_estimated)
    );
    assert!(
        forecast.hours[..ICON_D2_HOURS]
            .iter()
            .all(|hour| hour.lpi_j_kg.is_some())
    );
    assert!(
        forecast.hours[ICON_D2_HOURS..]
            .iter()
            .all(|hour| hour.lpi_j_kg.is_none())
    );
    for (index, expected) in [(14, 35.0), (62, 60.0), (109, 8.0)] {
        assert_eq!(forecast.hours[index].lightning_probability_pct, expected);
    }
    let tasks = load_embedded_tasks_config().expect("embedded tasks.toml");
    let options = EvalOptions::new(forecast.fetched_at_epoch_ms);
    for role in [Role::SiteManager, Role::SiteTechnician] {
        for task_id in TaskId::ALL {
            let task = tasks
                .find(&task_id)
                .expect("each of the six configured tasks");
            let report = evaluator::evaluate(&forecast, role, task, planned_day_shift(), options);
            assert_eq!(report.task, task_id);
            assert_eq!(report.role, role);
            assert_eq!(report.hourly.len(), role.planning_horizon_hours());
            assert!(report.uses_estimated_lightning);
            assert!(!report.is_stale);
            assert_eq!(report.risk_level, RiskLevel::Caution);
            assert!(
                report
                    .primary_hazards
                    .contains(&MetricKind::LightningProbabilityPct)
            );
            assert_eq!(
                report.action,
                if task_id == TaskId::SiteAccess {
                    Action::Delay
                } else {
                    Action::Go
                }
            );
            let window = report
                .recommended_window
                .as_ref()
                .expect("safe window for task");
            assert!(window.hours >= task.min_consecutive_hours.unwrap_or(8));
            assert_safe_window(&forecast, task_id, window);
            for hour in &report.hourly {
                let lightning = hour
                    .checks
                    .iter()
                    .find(|check| check.metric == MetricKind::LightningProbabilityPct)
                    .expect("lightning checked for every task");
                assert!(lightning.is_estimated);
                if !hour.suitable {
                    assert!(
                        hour.checks
                            .iter()
                            .any(|check| check.status == MetricStatus::Exceeded)
                    );
                }
            }
            if role == Role::SiteManager {
                for index in [14, 62, 109] {
                    assert!(
                        report.hourly[index]
                            .violated_metrics
                            .contains(&MetricKind::LightningProbabilityPct)
                    );
                }
            }
        }
    }
}

#[test]
fn real_six_task_seven_day_evaluator_performance_and_forecast_cache_footprint() {
    const ITERATIONS: u32 = 100;
    const WARMUP_ITERATIONS: usize = 5;

    let forecast = seven_day_open_meteo_forecast();
    let tasks = load_embedded_tasks_config().expect("embedded tasks.toml");
    let task_specs = TaskId::ALL.map(|id| tasks.find(id).expect("configured benchmark task"));
    let planned = planned_day_shift();
    let options = EvalOptions::new(forecast.fetched_at_epoch_ms);
    let serialized =
        serde_json::to_vec(&forecast).expect("serialize complete normalized forecast cache");
    let restored: ForecastSeries =
        serde_json::from_slice(&serialized).expect("restore offline forecast");
    assert_eq!(restored, forecast);
    assert_eq!(
        cache::compute_cache_status(&restored, options.now_epoch_ms, 6.0).remaining_horizon_hours,
        WEEK_HOURS
    );

    for _ in 0..WARMUP_ITERATIONS {
        for task in task_specs {
            let report = evaluator::evaluate(&forecast, Role::SiteManager, task, planned, options);
            assert_eq!(report.hourly.len(), WEEK_HOURS);
            black_box(report);
        }
    }

    let mut evaluated_task_hours = 0;
    let started = Instant::now();
    for _ in 0..ITERATIONS {
        for task in task_specs {
            let report = evaluator::evaluate(
                black_box(&forecast),
                Role::SiteManager,
                black_box(task),
                black_box(planned),
                black_box(options),
            );
            evaluated_task_hours += report.hourly.len();
            black_box(report);
        }
    }
    let elapsed = started.elapsed();
    let average = elapsed / ITERATIONS;
    assert_eq!(
        evaluated_task_hours,
        ITERATIONS as usize * TaskId::ALL.len() * WEEK_HOURS
    );
    println!(
        "PERF profile={} tasks={} forecast_hours={} iterations={ITERATIONS} total_ns={} average_us={:.3} forecast_cache_bytes={} offline_horizon_hours={WEEK_HOURS}",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        task_specs.len(),
        WEEK_HOURS,
        elapsed.as_nanos(),
        elapsed.as_secs_f64() * 1_000_000.0 / f64::from(ITERATIONS),
        serialized.len(),
    );
    assert!(
        average < WallDuration::from_millis(50),
        "full six-task seven-day evaluation took {average:?}"
    );
}
