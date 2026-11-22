use chrono::{NaiveDate, Timelike};
use hackstem_core::briefing::{
    build_daily_briefing, build_daily_briefing_schedule, to_scheduled_alert,
};
use hackstem_core::config::{load_embedded_sites_config, load_embedded_tasks_config};
use hackstem_core::{
    Action, AlertChannel, AlertSeverity, EvalOptions, ForecastSeries, HourlyWeather, LocaleCode,
    Role, TaskId,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    site_id: String,
    fetched_at_epoch_ms: i64,
    hours: Vec<HourlyWeather>,
}

fn fixture_forecast() -> ForecastSeries {
    let fixture: Fixture =
        serde_json::from_str(include_str!("../../../fixtures/hardegsen_demo.json"))
            .expect("Hardegsen fixture");
    let site = load_embedded_sites_config()
        .expect("embedded sites")
        .find(&fixture.site_id)
        .expect("fixture site")
        .clone();
    ForecastSeries {
        site,
        source: "hardegsen-fixture".into(),
        fetched_at_epoch_ms: fixture.fetched_at_epoch_ms,
        hours: fixture.hours,
    }
}

fn tasks() -> hackstem_core::TasksConfig {
    load_embedded_tasks_config().expect("embedded tasks")
}

fn start_date(forecast: &ForecastSeries) -> NaiveDate {
    forecast.hours[0].local_time.date()
}

fn options(forecast: &ForecastSeries) -> EvalOptions {
    EvalOptions::new(forecast.fetched_at_epoch_ms)
}

#[test]
fn technician_and_manager_briefings_are_localized_for_en_de_es() {
    let forecast = fixture_forecast();
    let tasks = tasks();
    let date = start_date(&forecast);
    let cases = [
        (
            LocaleCode::En,
            "06:00 Briefing",
            "Safe window:",
            "Weekly plan",
            "tasks scheduled",
        ),
        (
            LocaleCode::De,
            "06:00 Briefing",
            "Sicheres Zeitfenster:",
            "Wochenplan",
            "Aufgaben eingeplant",
        ),
        (
            LocaleCode::Es,
            "Informe 06:00",
            "Intervalo seguro:",
            "Plan semanal",
            "tareas programadas",
        ),
    ];

    for (locale, localized_prefix, tech_summary, manager_summary, manager_count_phrase) in cases {
        let technician = build_daily_briefing(
            &forecast,
            &tasks,
            &TaskId::BladeDelaminationRepair,
            Role::SiteTechnician,
            locale,
            3,
            date,
            options(&forecast),
        )
        .expect("technician briefing");
        assert_eq!(technician.role, Role::SiteTechnician);
        assert_eq!(technician.verdict, Action::Go);
        assert!(technician.headline.starts_with(localized_prefix));
        assert!(technician.summary.contains(tech_summary));
        assert!(technician.offline_ready);

        let manager = build_daily_briefing(
            &forecast,
            &tasks,
            &TaskId::BladeDelaminationRepair,
            Role::SiteManager,
            locale,
            3,
            date,
            options(&forecast),
        )
        .expect("manager briefing");
        assert_eq!(manager.role, Role::SiteManager);
        assert!(manager.headline.starts_with(localized_prefix));
        assert!(manager.headline.contains(manager_summary));
        assert!(manager.summary.contains(manager_count_phrase));
        assert_eq!(manager.scheduled_count + manager.unscheduled_count, 3);
        assert!(manager.offline_ready);
    }
}

#[test]
fn briefing_trigger_is_six_local_and_epoch_keeps_forecast_timezone_offset() {
    let forecast = fixture_forecast();
    let tasks = tasks();
    let date = start_date(&forecast);
    let briefing = build_daily_briefing(
        &forecast,
        &tasks,
        &TaskId::BladeDelaminationRepair,
        Role::SiteTechnician,
        LocaleCode::En,
        1,
        date,
        options(&forecast),
    )
    .expect("daily briefing");

    assert_eq!(briefing.trigger_at.date(), date);
    assert_eq!(briefing.trigger_at.hour(), 6);
    assert_eq!(briefing.trigger_at.minute(), 0);
    assert_eq!(briefing.trigger_at.second(), 0);
    let local_as_utc = briefing.trigger_at.and_utc().timestamp_millis();
    assert_eq!(briefing.trigger_epoch_ms, local_as_utc - 3_600_000);
    assert_eq!(briefing.trigger_epoch_ms, 1_796_274_000_000);
}

#[test]
fn schedule_covers_each_cached_day_and_converts_to_offline_alerts() {
    let forecast = fixture_forecast();
    let tasks = tasks();
    let schedule = build_daily_briefing_schedule(
        &forecast,
        &tasks,
        &TaskId::BladeDelaminationRepair,
        Role::SiteTechnician,
        LocaleCode::En,
        1,
        options(&forecast),
    );
    let distinct_days = forecast
        .hours
        .iter()
        .map(|hour| hour.local_time.date())
        .collect::<std::collections::BTreeSet<_>>();

    assert_eq!(schedule.len(), distinct_days.len().min(7));
    assert!(schedule.windows(2).all(|pair| pair[0].date < pair[1].date));
    for briefing in &schedule {
        assert_eq!(briefing.trigger_at.hour(), 6);
        assert_eq!(briefing.trigger_at.minute(), 0);
        assert_eq!(briefing.trigger_at.second(), 0);
        assert_eq!(briefing.trigger_at.date(), briefing.date);
        let alert = to_scheduled_alert(briefing, TaskId::BladeDelaminationRepair);
        assert_eq!(alert.channel, AlertChannel::PreArmedOffline);
        assert_eq!(
            alert.severity,
            if briefing.has_plan_changes {
                AlertSeverity::Warning
            } else {
                AlertSeverity::Info
            }
        );
        assert_eq!(alert.trigger_at, briefing.trigger_at);
        assert!(alert.detail.contains(&briefing.summary));
    }
}

#[test]
fn manager_briefing_flags_tasks_blocked_by_high_winds() {
    let mut forecast = fixture_forecast();
    for hour in &mut forecast.hours {
        hour.wind_speed_ms = 40.0;
        hour.wind_gust_ms = 50.0;
    }
    let briefing = build_daily_briefing(
        &forecast,
        &tasks(),
        &TaskId::BladeDelaminationRepair,
        Role::SiteManager,
        LocaleCode::En,
        3,
        start_date(&forecast),
        options(&forecast),
    )
    .expect("manager briefing");

    assert!(briefing.has_plan_changes);
    assert_eq!(briefing.verdict, Action::NoGo);
    assert_eq!(briefing.scheduled_count, 0);
    assert_eq!(briefing.unscheduled_count, 3);
    assert!(briefing.headline.contains("Weekly plan updated"));
}

#[test]
fn empty_forecast_has_no_briefing() {
    let mut forecast = fixture_forecast();
    forecast.hours.clear();
    let date = NaiveDate::from_ymd_opt(2026, 12, 3).expect("valid date");
    assert!(
        build_daily_briefing(
            &forecast,
            &tasks(),
            &TaskId::BladeDelaminationRepair,
            Role::SiteTechnician,
            LocaleCode::En,
            1,
            date,
            options(&forecast),
        )
        .is_none()
    );
}
