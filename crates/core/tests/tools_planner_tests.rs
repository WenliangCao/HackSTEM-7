use std::collections::BTreeMap;

use chrono::{Duration, NaiveDate, NaiveDateTime, Timelike};
use hackstem_core::EvalOptions;
use hackstem_core::config::{TasksConfig, load_embedded_tasks_config};
use hackstem_core::model::{
    ExtraThresholdBound, ForecastSeries, HourlyWeather, LocaleCode, MetricKind, Priority, Role,
    Site, TaskId, TaskSpec, TaskThresholds, ThresholdBound, ThresholdDirection, WorkingHours,
};
use hackstem_core::planner::{ScheduledTaskSlot, plan_week};
use hackstem_core::tools::{ToolContext, execute_tool, tool_descriptors};
use serde_json::{Value, json};

fn date() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 3).expect("fixed test date")
}

fn site(id: &str, name: &str) -> Site {
    Site {
        id: id.into(),
        name: name.into(),
        lat: 51.65,
        lon: 9.83,
        timezone: "Europe/Berlin".into(),
    }
}

fn hour(at: NaiveDateTime) -> HourlyWeather {
    HourlyWeather {
        local_time: at,
        epoch_ms: at.and_utc().timestamp_millis(),
        wind_speed_ms: 3.0,
        wind_gust_ms: 5.0,
        lightning_probability_pct: 0.0,
        lightning_is_estimated: false,
        precipitation_mm_h: 0.0,
        temperature_2m_c: 20.0,
        relative_humidity_pct: 50.0,
        visibility_m: Some(10_000.0),
        snowfall_cm_h: Some(0.0),
        weather_code: None,
        cape_j_kg: None,
        lpi_j_kg: None,
        extra: BTreeMap::new(),
        missing_fields: Vec::new(),
    }
}

fn forecast(site: Site, days: usize, start_hour: u32) -> ForecastSeries {
    let mut hours = Vec::new();
    for day in 0..days {
        let current_date = date() + Duration::days(day as i64);
        for hour_of_day in start_hour..20 {
            hours.push(hour(
                current_date
                    .and_hms_opt(hour_of_day, 0, 0)
                    .expect("valid test hour"),
            ));
        }
    }
    ForecastSeries {
        site,
        source: "test".into(),
        fetched_at_epoch_ms: date()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis(),
        hours,
    }
}

fn simple_task(id: &str, priority: Priority, duration: usize) -> TaskSpec {
    TaskSpec {
        id: TaskId::from_slug(id).expect("task slug"),
        role: Role::SiteManager,
        priority,
        name: id.replace('_', " "),
        min_consecutive_hours: Some(duration),
        working_hours: Some(WorkingHours::new(6, 20)),
        thresholds: TaskThresholds {
            wind_speed_ms: Some(ThresholdBound::new(10.0, None)),
            ..TaskThresholds::default()
        },
        rationales: BTreeMap::new(),
    }
}

fn options() -> EvalOptions {
    EvalOptions::new(
        date()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis(),
    )
}

fn test_context<'a>(
    sites: &'a [Site],
    forecasts: &'a BTreeMap<String, ForecastSeries>,
    tasks: &'a TasksConfig,
    role: Role,
    locale: LocaleCode,
) -> ToolContext<'a> {
    ToolContext {
        sites,
        forecasts,
        default_site_id: "hardegsen",
        default_task_id: &TaskId::BladeDelaminationRepair,
        tasks,
        role,
        locale,
        today: date(),
        eval_options: options(),
    }
}

fn task_config() -> TasksConfig {
    let mut config = load_embedded_tasks_config().expect("embedded tasks");
    let mut custom = simple_task("custom_welding", Priority::High, 1);
    custom.name = "Custom welding".into();
    custom.thresholds.extra.insert(
        "icing_idx".into(),
        ExtraThresholdBound {
            limit: 0.5,
            warn: Some(0.4),
            direction: ThresholdDirection::Max,
            unit: Some("index".into()),
            label: Some("Ice index".into()),
        },
    );
    custom.rationales.insert(
        "wind_speed_ms".into(),
        "Organizer rationale: keep the site below the wind cap.".into(),
    );
    config.tasks.push(custom);
    config
}

fn set_wind(forecast: &mut ForecastSeries, from_hour: u32, until_hour: u32, wind: f64) {
    for hour in &mut forecast.hours {
        if hour.local_time.date() == date()
            && (from_hour..until_hour).contains(&hour.local_time.hour())
        {
            hour.wind_speed_ms = wind;
        }
    }
}

fn slot_start(slot: &ScheduledTaskSlot) -> u32 {
    slot.window.start.hour()
}

#[test]
fn planner_prioritizes_critical_then_high_then_medium_when_windows_are_scarce() {
    let forecast = forecast(site("hardegsen", "Hardegsen"), 1, 6);
    let tasks = vec![
        simple_task("medium_job", Priority::Medium, 2),
        simple_task("high_job", Priority::High, 2),
        simple_task("critical_job", Priority::Critical, 2),
    ];
    let result = plan_week(&forecast, &tasks, 1, date(), 1, options());
    assert_eq!(result.scheduled.len(), 3);
    assert_eq!(result.scheduled[0].task_id.slug(), "critical_job");
    assert_eq!(result.scheduled[1].task_id.slug(), "high_job");
    assert_eq!(result.scheduled[2].task_id.slug(), "medium_job");
    assert_eq!(slot_start(&result.scheduled[0]), 6);
    assert_eq!(slot_start(&result.scheduled[2]), 10);
}

#[test]
fn planner_uses_crew_count_for_parallel_or_sequential_slots() {
    let forecast = forecast(site("hardegsen", "Hardegsen"), 1, 6);
    let tasks = vec![
        simple_task("first_job", Priority::High, 2),
        simple_task("second_job", Priority::High, 2),
    ];
    let one_crew = plan_week(&forecast, &tasks, 1, date(), 1, options());
    let two_crews = plan_week(&forecast, &tasks, 2, date(), 1, options());
    assert_eq!(one_crew.scheduled.len(), 2);
    assert_ne!(
        slot_start(&one_crew.scheduled[0]),
        slot_start(&one_crew.scheduled[1])
    );
    assert_eq!(two_crews.scheduled.len(), 2);
    assert_eq!(
        slot_start(&two_crews.scheduled[0]),
        slot_start(&two_crews.scheduled[1])
    );
    assert_eq!(
        two_crews
            .scheduled
            .iter()
            .map(|slot| slot.crew_index)
            .collect::<Vec<_>>(),
        vec![1, 2]
    );
}

#[test]
fn planner_explains_weather_blocks_and_crew_capacity_blocks() {
    let mut stormy = forecast(site("hardegsen", "Hardegsen"), 1, 6);
    set_wind(&mut stormy, 6, 20, 15.0);
    let weather_block = plan_week(
        &stormy,
        &[simple_task("weather_job", Priority::Critical, 2)],
        2,
        date(),
        1,
        options(),
    );
    assert_eq!(weather_block.unscheduled.len(), 1);
    assert!(
        weather_block.unscheduled[0]
            .reason
            .contains("blocking hazards")
    );
    assert!(
        weather_block.unscheduled[0]
            .blocking_hazards
            .contains(&MetricKind::WindSpeedMs)
    );

    let safe = forecast(site("hardegsen", "Hardegsen"), 1, 6);
    let mut capacity_task_one = simple_task("priority_one", Priority::Critical, 4);
    capacity_task_one.working_hours = Some(WorkingHours::new(6, 12));
    let mut capacity_task_two = simple_task("priority_two", Priority::Medium, 4);
    capacity_task_two.working_hours = Some(WorkingHours::new(6, 12));
    let crew_block = plan_week(
        &safe,
        &[capacity_task_one, capacity_task_two],
        1,
        date(),
        1,
        options(),
    );
    assert_eq!(crew_block.unscheduled.len(), 1);
    assert!(crew_block.unscheduled[0].reason.contains("conflict"));
    assert!(crew_block.unscheduled[0].reason.contains("1 crew(s)"));
}

#[test]
fn planner_is_deterministic_and_clamps_horizon_and_crew() {
    let forecast = forecast(site("hardegsen", "Hardegsen"), 7, 6);
    let tasks = vec![
        simple_task("zeta", Priority::High, 2),
        simple_task("alpha", Priority::High, 2),
    ];
    let first = plan_week(&forecast, &tasks, 0, date(), 99, options());
    let second = plan_week(&forecast, &tasks, 0, date(), 99, options());
    assert_eq!(first, second);
    assert_eq!(first.crew_size, 1);
    assert_eq!(first.days, 7);
    assert_eq!(first.scheduled[0].task_id.slug(), "alpha");
}

#[test]
fn all_tools_cover_assessment_windows_plan_and_site_comparison() {
    let tasks = task_config();
    let sites = vec![
        site("hardegsen", "Hardegsen"),
        site("north_sea", "North Sea"),
        site("zaragoza", "Zaragoza"),
    ];
    let mut hardegsen = forecast(sites[0].clone(), 7, 0);
    // Requested hours are blocked, but later safe windows make this a Delay.
    set_wind(&mut hardegsen, 9, 16, 20.0);
    let mut north_sea = forecast(sites[1].clone(), 7, 0);
    for hour in &mut north_sea.hours {
        hour.wind_speed_ms = 20.0;
    }
    let zaragoza = forecast(sites[2].clone(), 7, 0);
    let forecasts = BTreeMap::from([
        ("hardegsen".into(), hardegsen),
        ("north_sea".into(), north_sea),
        ("zaragoza".into(), zaragoza),
    ]);
    let ctx = test_context(
        &sites,
        &forecasts,
        &tasks,
        Role::SiteManager,
        LocaleCode::En,
    );

    let go = execute_tool(
        "assess_task",
        &json!({"date":date().to_string(), "start":6, "end":9}),
        &ctx,
    );
    assert!(go.ok);
    assert_eq!(go.verdict, Some(hackstem_core::Action::Go));
    let delay = execute_tool(
        "assess_task",
        &json!({"date":date().to_string(), "start":"08:00", "end":"16:00"}),
        &ctx,
    );
    assert!(delay.ok);
    assert_eq!(delay.verdict, Some(hackstem_core::Action::Delay));
    assert_eq!(delay.data["planned_start"], "2026-12-03T08:00:00");
    let no_go = execute_tool(
        "assess_task",
        &json!({"site":"north_sea", "date":date().to_string(), "start":8, "end":16}),
        &ctx,
    );
    assert_eq!(no_go.verdict, Some(hackstem_core::Action::NoGo));

    let windows = execute_tool(
        "find_windows",
        &json!({"task":"blade_delamination_repair", "days":7}),
        &ctx,
    );
    assert!(windows.ok);
    assert!(windows.data["window_count"].as_u64().unwrap() >= 7);
    assert!(windows.data["earliest_window"].is_object());
    assert!(
        windows
            .title(LocaleCode::En)
            .contains("Blade delamination repair")
    );
    assert!(
        windows
            .title(LocaleCode::De)
            .contains("Rotorblattreparatur")
    );
    assert!(windows.title(LocaleCode::Es).contains("Reparación de pala"));

    let week_plan = execute_tool(
        "plan_week",
        &json!({"tasks":["blade_delamination_repair"], "crew_size":2, "days":3}),
        &ctx,
    );
    assert!(week_plan.ok);
    assert_eq!(week_plan.data["crew_size"], 2);
    assert!(!week_plan.data["scheduled"].as_array().unwrap().is_empty());

    let comparison = execute_tool(
        "compare_sites",
        &json!({"task":"blade_delamination_repair"}),
        &ctx,
    );
    assert!(comparison.ok);
    assert_eq!(comparison.data["best_site"], "zaragoza");
    assert_eq!(comparison.data["sites"].as_array().unwrap().len(), 3);

    let invalid = execute_tool("not_a_tool", &json!({}), &ctx);
    assert!(!invalid.ok);
    assert!(
        invalid.data["error"]
            .as_str()
            .unwrap()
            .contains("unknown tool")
    );
}

#[test]
fn assessment_supports_custom_tasks_data_gaps_and_hhmm() {
    let mut tasks = task_config();
    let mut forecast = forecast(site("hardegsen", "Hardegsen"), 1, 0);
    let custom = tasks.find_by_slug("custom_welding").unwrap().clone();
    for hour in &mut forecast.hours {
        hour.extra.insert("icing_idx".into(), 0.2);
    }
    forecast
        .hours
        .iter_mut()
        .find(|hour| hour.local_time.hour() == 8)
        .unwrap()
        .missing_fields
        .push("icing_idx".into());
    let sites = vec![forecast.site.clone()];
    let forecasts = BTreeMap::from([("hardegsen".into(), forecast)]);
    let ctx = test_context(
        &sites,
        &forecasts,
        &tasks,
        Role::SiteManager,
        LocaleCode::En,
    );
    let output = execute_tool(
        "assess_task",
        &json!({"task":custom.id.slug(), "start":"08:00", "end":"10:00"}),
        &ctx,
    );
    assert!(output.ok);
    assert_eq!(output.data["task"], "custom_welding");
    assert_eq!(output.data["planned_end"], "2026-12-03T10:00:00");
    assert!(output.data["has_data_gaps"].as_bool().unwrap());

    let invalid_time = execute_tool(
        "assess_task",
        &json!({"start":"08:30", "end":"10:00"}),
        &ctx,
    );
    assert!(!invalid_time.ok);
    tasks.tasks.clear();
}

#[test]
fn hourly_conditions_reports_standard_extra_thresholds_and_missing_fields() {
    let tasks = task_config();
    let site = site("hardegsen", "Hardegsen");
    let mut forecast = forecast(site.clone(), 1, 6);
    for hour in &mut forecast.hours {
        hour.extra.insert("icing_idx".into(), 0.45);
        hour.extra.insert("wave_h".into(), 1.2);
    }
    let missing_hour = forecast
        .hours
        .iter_mut()
        .find(|hour| hour.local_time.hour() == 8)
        .unwrap();
    missing_hour.missing_fields.push("wave_h".into());
    let forecasts = BTreeMap::from([("hardegsen".into(), forecast)]);
    let sites = vec![site];
    let ctx = test_context(
        &sites,
        &forecasts,
        &tasks,
        Role::SiteManager,
        LocaleCode::En,
    );
    let output = execute_tool(
        "hourly_conditions",
        &json!({"date":date().to_string(), "start_hour":8, "end_hour":9, "task":"custom_welding"}),
        &ctx,
    );
    assert!(output.ok);
    assert_eq!(output.data["metrics"].as_array().unwrap().len(), 11);
    assert_eq!(output.data["hours"][0]["values"]["wind_speed_ms"], 3.0);
    assert_eq!(output.data["hours"][0]["values"]["icing_idx"], 0.45);
    assert_eq!(output.data["hours"][0]["statuses"]["icing_idx"], "warn");
    assert!(
        output.data["hours"][0]["missing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "wave_h")
    );
    assert_eq!(output.data["thresholds"]["icing_idx"]["unit"], "index");
    assert!(
        output.data["hours"][0]["warn"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "icing_idx")
    );
}

#[test]
fn requirements_prefer_organizer_rationales_and_descriptors_are_dynamic() {
    let tasks = task_config();
    let output = execute_tool(
        "task_requirements",
        &json!({"task":"custom_welding"}),
        &test_context(
            &[],
            &BTreeMap::new(),
            &tasks,
            Role::SiteManager,
            LocaleCode::En,
        ),
    );
    assert!(output.ok);
    assert_eq!(
        output.data["rationales"]["wind_speed_ms"],
        "Organizer rationale: keep the site below the wind cap."
    );
    assert!(
        output.data["rationales"]["icing_idx"]
            .as_str()
            .unwrap()
            .contains("configured maximum threshold")
    );
    let sites = vec![site("hardegsen", "Hardegsen")];
    let descriptors = tool_descriptors(&tasks, &sites, &["icing_idx".into(), "wave_h".into()]);
    assert_eq!(descriptors.len(), 7);
    assert!(
        descriptors
            .iter()
            .all(|descriptor| descriptor.parameters_schema["type"] == "object")
    );
    let descriptor_json = serde_json::to_string(&descriptors).unwrap();
    assert!(descriptor_json.contains("custom_welding"));
    assert!(descriptor_json.contains("hardegsen"));
    assert!(descriptor_json.contains("icing_idx"));
    assert!(descriptor_json.contains("wave_h"));
}

#[test]
fn safety_guidance_covers_critical_topics_and_always_localizes_disclaimer() {
    for (locale, disclaimer) in [
        (
            "en",
            "Always follow on-site procedures, permit-to-work rules, and supervisor instructions.",
        ),
        (
            "de",
            "Es gelten stets die örtlichen Arbeits- und Sicherheitsvorschriften sowie Weisungen der Standortleitung.",
        ),
        (
            "es",
            "Siga siempre los procedimientos del emplazamiento, los permisos de trabajo y las instrucciones del responsable.",
        ),
    ] {
        for (hazard, phrase) in [("lightning", "30"), ("wind", "rope"), ("icing", "ice")] {
            let tasks = task_config();
            let forecasts = BTreeMap::new();
            let ctx = test_context(&[], &forecasts, &tasks, Role::SiteManager, LocaleCode::En);
            let output = execute_tool(
                "safety_guidance",
                &json!({"hazard":hazard, "locale":locale}),
                &ctx,
            );
            assert!(output.ok);
            assert_eq!(output.data["disclaimer"], disclaimer);
            let rules = output.data["rules"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" ");
            if locale == "en" {
                assert!(rules.to_lowercase().contains(&phrase.to_lowercase()));
            }
        }
    }
}

#[test]
fn malformed_required_arguments_are_reported_without_panicking() {
    let tasks = task_config();
    let forecasts = BTreeMap::new();
    let ctx = test_context(&[], &forecasts, &tasks, Role::SiteManager, LocaleCode::En);
    let missing = execute_tool("safety_guidance", &json!({}), &ctx);
    assert!(!missing.ok);
    let bad_date = execute_tool("find_windows", &json!({"date":"not-a-date"}), &ctx);
    assert!(!bad_date.ok);
}

#[test]
fn assessment_explains_the_asked_period_with_values_limits_and_hours() {
    let tasks = task_config();
    let mut forecast = forecast(site("hardegsen", "Hardegsen"), 1, 6);
    set_wind(&mut forecast, 15, 18, 13.5);
    let sites = vec![forecast.site.clone()];
    let forecasts = BTreeMap::from([("hardegsen".into(), forecast)]);
    let ctx = test_context(
        &sites,
        &forecasts,
        &tasks,
        Role::SiteManager,
        LocaleCode::En,
    );

    let output = execute_tool(
        "assess_task",
        &json!({"task":"custom_welding", "start":15, "end":18}),
        &ctx,
    );
    assert!(output.ok);
    assert_eq!(output.data["forecast_hours_in_period"], 3);
    let findings = output.data["planned_period_findings"].as_array().unwrap();
    let wind = findings
        .iter()
        .find(|finding| finding["metric"] == "wind_speed_ms")
        .expect("wind finding in the asked period");
    assert_eq!(wind["status"], "exceeded");
    assert_eq!(wind["worst_value"], 13.5);
    assert_eq!(wind["limit"], 10.0);
    assert_eq!(wind["first_exceeded_hour"], "2026-12-03T15:00:00");
    assert_eq!(wind["hours_exceeded"], 3);
    assert_eq!(wind["margin_to_limit"], -3.5);
    assert_eq!(wind["over_limit_by"], 3.5);
    assert!(
        output.summary_en.starts_with("No-go · ") || output.summary_en.starts_with("Wait · "),
        "{}",
        output.summary_en
    );

    let calm = execute_tool(
        "assess_task",
        &json!({"task":"custom_welding", "start":8, "end":12}),
        &ctx,
    );
    assert!(
        calm.data["planned_period_findings"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn assessment_reports_when_the_forecast_does_not_reach_the_date() {
    let tasks = task_config();
    let forecast = forecast(site("hardegsen", "Hardegsen"), 2, 6);
    let sites = vec![forecast.site.clone()];
    let forecasts = BTreeMap::from([("hardegsen".into(), forecast)]);
    let ctx = test_context(
        &sites,
        &forecasts,
        &tasks,
        Role::SiteManager,
        LocaleCode::En,
    );

    let output = execute_tool(
        "assess_task",
        &json!({"task":"custom_welding", "date":"2026-12-10"}),
        &ctx,
    );
    assert!(output.ok);
    assert_eq!(output.data["forecast_hours_in_period"], 0);
    assert_eq!(output.data["forecast_ends"], "2026-12-04T19:00:00");
}

#[test]
fn verdict_cards_carry_the_same_facts_as_the_assessment_line() {
    use hackstem_core::tools::verdict_card_from_assessment;

    let tasks = task_config();
    let mut forecast = forecast(site("hardegsen", "Hardegsen"), 2, 6);
    set_wind(&mut forecast, 15, 18, 13.5);
    let sites = vec![forecast.site.clone()];
    let forecasts = BTreeMap::from([("hardegsen".into(), forecast)]);
    for (locale, args) in [
        (
            LocaleCode::En,
            json!({"task":"custom_welding", "start":15, "end":18}),
        ),
        (
            LocaleCode::De,
            json!({"task":"custom_welding", "start":8, "end":12}),
        ),
        (
            LocaleCode::Es,
            json!({"task":"custom_welding", "start":6, "end":20}),
        ),
        (
            LocaleCode::En,
            json!({"task":"custom_welding", "date":"2026-12-10"}),
        ),
    ] {
        let ctx = test_context(&sites, &forecasts, &tasks, Role::SiteManager, locale);
        let output = execute_tool("assess_task", &args, &ctx);
        assert!(output.ok);
        let line = match locale {
            LocaleCode::En => &output.summary_en,
            LocaleCode::De => &output.summary_de,
            LocaleCode::Es => &output.summary_es,
        };
        let card = verdict_card_from_assessment(&output.data, locale).expect("card");
        assert!(line.starts_with(&card.status), "{line} / {card:?}");
        for part in [&card.task, &card.day, &card.window] {
            assert!(line.contains(part.as_str()), "{line} / {card:?}");
        }
        if let Some(note) = &card.note {
            assert!(line.contains(note.as_str()), "{line} / {card:?}");
        }
        assert!(!card.recommended);
    }
}
