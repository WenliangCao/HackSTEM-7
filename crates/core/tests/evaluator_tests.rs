use chrono::{Duration, NaiveDate, NaiveDateTime, Timelike};
use hackstem_core::cache::compute_cache_status;
use hackstem_core::config::{
    load_embedded_sites_config, load_embedded_tasks_config, parse_app_config, parse_tasks_config,
};
use hackstem_core::evaluator::{
    evaluate, evaluate_hour, find_windows, find_windows_within, post_window_hazards,
    window_factor_readings,
};
use hackstem_core::{
    Action, AssessmentReport, CautionReason, EvalOptions, ForecastSeries, HourlyWeather,
    MetricKind, MetricStatus, PlannedPeriod, RiskLevel, Role, Site, TaskId, TaskSpec,
    TaskThresholds, ThresholdBound, WorkingHours,
};
use serde::Deserialize;

const METRICS: [MetricKind; 9] = [
    MetricKind::WindSpeedMs,
    MetricKind::WindGustMs,
    MetricKind::LightningProbabilityPct,
    MetricKind::PrecipitationMmH,
    MetricKind::TemperatureMinC,
    MetricKind::TemperatureMaxC,
    MetricKind::RelativeHumidityPct,
    MetricKind::VisibilityMinM,
    MetricKind::SnowfallCmH,
];

fn time(offset: i64) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 12, 3)
        .expect("valid date")
        .and_hms_opt(8, 0, 0)
        .expect("valid time")
        + Duration::hours(offset)
}

fn weather(offset: i64) -> HourlyWeather {
    let local_time = time(offset);
    HourlyWeather {
        local_time,
        epoch_ms: local_time.and_utc().timestamp_millis() - 3_600_000,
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
        extra: std::collections::BTreeMap::new(),
        missing_fields: Vec::new(),
    }
}

fn forecast(count: usize) -> ForecastSeries {
    ForecastSeries {
        site: Site {
            id: "hardegsen".into(),
            name: "Hardegsen".into(),
            lat: 51.65,
            lon: 9.83,
            timezone: "Europe/Berlin".into(),
        },
        source: "test".into(),
        fetched_at_epoch_ms: weather(0).epoch_ms,
        hours: (0..count).map(|offset| weather(offset as i64)).collect(),
    }
}

fn task(id: TaskId) -> TaskSpec {
    load_embedded_tasks_config()
        .expect("embedded task config")
        .find(id)
        .expect("configured task")
        .clone()
}

fn wind_task(required_hours: usize) -> TaskSpec {
    TaskSpec {
        min_consecutive_hours: Some(required_hours),
        thresholds: TaskThresholds {
            wind_speed_ms: Some(ThresholdBound::new(10.0, Some(8.5))),
            ..TaskThresholds::default()
        },
        ..task(TaskId::TowerNacelleInspection)
    }
}

fn metric_task(metric: MetricKind, bound: ThresholdBound) -> TaskSpec {
    let mut task = wind_task(1);
    task.thresholds = TaskThresholds::default();
    match metric {
        MetricKind::WindSpeedMs => task.thresholds.wind_speed_ms = Some(bound),
        MetricKind::WindGustMs => task.thresholds.wind_gust_ms = Some(bound),
        MetricKind::LightningProbabilityPct => {
            task.thresholds.lightning_probability_pct = Some(bound)
        }
        MetricKind::PrecipitationMmH => task.thresholds.precipitation_mm_h = Some(bound),
        MetricKind::TemperatureMinC => task.thresholds.temperature_min_c = Some(bound),
        MetricKind::TemperatureMaxC => task.thresholds.temperature_max_c = Some(bound),
        MetricKind::RelativeHumidityPct => task.thresholds.relative_humidity_pct = Some(bound),
        MetricKind::VisibilityMinM => task.thresholds.visibility_min_m = Some(bound),
        MetricKind::SnowfallCmH => task.thresholds.snowfall_cm_h = Some(bound),
    }
    task
}

fn set_actual(hour: &mut HourlyWeather, metric: MetricKind, actual: f64) {
    match metric {
        MetricKind::WindSpeedMs => hour.wind_speed_ms = actual,
        MetricKind::WindGustMs => hour.wind_gust_ms = actual,
        MetricKind::LightningProbabilityPct => hour.lightning_probability_pct = actual,
        MetricKind::PrecipitationMmH => hour.precipitation_mm_h = actual,
        MetricKind::TemperatureMinC | MetricKind::TemperatureMaxC => hour.temperature_2m_c = actual,
        MetricKind::RelativeHumidityPct => hour.relative_humidity_pct = actual,
        MetricKind::VisibilityMinM => hour.visibility_m = Some(actual),
        MetricKind::SnowfallCmH => hour.snowfall_cm_h = Some(actual),
    }
}

fn assess(
    forecast: &ForecastSeries,
    task: &TaskSpec,
    start_offset: i64,
    end_offset: i64,
) -> AssessmentReport {
    evaluate(
        forecast,
        task.role,
        task,
        PlannedPeriod {
            start: time(start_offset),
            end: time(end_offset),
        },
        EvalOptions::new(weather(0).epoch_ms),
    )
}

#[test]
fn all_six_embedded_tasks_allow_a_fully_safe_planned_period() {
    let forecast = forecast(10);
    let minimums = [None, Some(5), Some(4), Some(5), Some(3), Some(2)];
    for (id, minimum) in TaskId::ALL.into_iter().zip(minimums) {
        let task = task(id.clone());
        assert_eq!(task.min_consecutive_hours, minimum, "{id:?}");
        let report = assess(&forecast, &task, 0, 8);
        assert_eq!(report.action, Action::Go, "{id:?}");
        assert_eq!(report.risk_level, RiskLevel::Low, "{id:?}");
        assert!(report.caution_reasons.is_empty());
        assert_eq!(report.role, task.role);
        assert_eq!(report.task, id);
        assert_eq!(report.site, forecast.site);
        let window = report.recommended_window.expect("planned window");
        assert_eq!(
            (window.start, window.end, window.hours),
            (time(0), time(8), 8)
        );
    }
}

#[test]
fn all_six_embedded_tasks_block_lightning_at_the_exact_limit() {
    let mut forecast = forecast(10);
    for hour in &mut forecast.hours {
        hour.lightning_probability_pct = 5.0;
    }
    for id in TaskId::ALL {
        let report = assess(&forecast, &task(id.clone()), 0, 8);
        assert_eq!(report.action, Action::NoGo, "{id:?}");
        assert_eq!(report.risk_level, RiskLevel::High, "{id:?}");
        assert!(report.recommended_window.is_none());
        assert!(report.all_windows_in_horizon.is_empty());
        assert_eq!(
            report.primary_hazards,
            vec![MetricKind::LightningProbabilityPct]
        );
    }
}

#[test]
fn every_metric_respects_strict_limits_and_inclusive_warning_boundaries() {
    let bounds = [
        (10.0, 8.5),
        (12.0, 10.5),
        (5.0, 2.0),
        (1.0, 0.5),
        (5.0, 7.0),
        (35.0, 33.0),
        (95.0, 90.0),
        (1000.0, 1500.0),
        (0.5, 0.25),
    ];
    for (metric, (limit, warn)) in METRICS.into_iter().zip(bounds) {
        let task = metric_task(metric, ThresholdBound::new(limit, Some(warn)));
        let safe_direction = if metric.is_lower_bound() { 1.0 } else { -1.0 };
        let cases = [
            (limit, MetricStatus::Exceeded),
            (limit - safe_direction * 0.1, MetricStatus::Exceeded),
            ((limit + warn) / 2.0, MetricStatus::Warn),
            (warn, MetricStatus::Warn),
            (warn + safe_direction * 0.1, MetricStatus::Ok),
        ];
        for (actual, expected) in cases {
            let mut hour = weather(0);
            set_actual(&mut hour, metric, actual);
            let result = evaluate_hour(&hour, &task);
            assert_eq!(result.local_time, hour.local_time);
            assert_eq!(result.epoch_ms, hour.epoch_ms);
            assert_eq!(result.checks.len(), 1);
            let check = &result.checks[0];
            assert_eq!(check.metric, metric);
            assert_eq!(check.actual, actual);
            assert_eq!(check.limit, limit);
            assert_eq!(check.warn, warn);
            assert_eq!(check.status, expected, "{metric:?}: {actual}");
            assert_eq!(result.suitable, expected != MetricStatus::Exceeded);
            assert_eq!(result.has_warn, expected == MetricStatus::Warn);
            let violations = if expected == MetricStatus::Exceeded {
                vec![metric]
            } else {
                Vec::new()
            };
            assert_eq!(result.violated_metrics, violations);
        }
    }
}

#[test]
fn checks_and_all_violations_follow_the_prescribed_metric_order() {
    let mut task = wind_task(1);
    task.thresholds = TaskThresholds {
        wind_speed_ms: Some(ThresholdBound::new(1.0, None)),
        wind_gust_ms: Some(ThresholdBound::new(1.0, None)),
        lightning_probability_pct: Some(ThresholdBound::new(0.0, None)),
        precipitation_mm_h: Some(ThresholdBound::new(0.0, None)),
        temperature_min_c: Some(ThresholdBound::new(30.0, None)),
        temperature_max_c: Some(ThresholdBound::new(10.0, None)),
        relative_humidity_pct: Some(ThresholdBound::new(1.0, None)),
        visibility_min_m: Some(ThresholdBound::new(20_000.0, None)),
        snowfall_cm_h: Some(ThresholdBound::new(0.0, None)),
        extra: std::collections::BTreeMap::new(),
    };
    let mut hour = weather(0);
    hour.lightning_is_estimated = true;
    let result = evaluate_hour(&hour, &task);
    assert_eq!(
        result
            .checks
            .iter()
            .map(|check| check.metric)
            .collect::<Vec<_>>(),
        METRICS
    );
    assert_eq!(result.violated_metrics, METRICS);
    assert!(!result.suitable);
    assert!(!result.has_warn);
    for check in &result.checks {
        assert_eq!(
            check.is_estimated,
            check.metric == MetricKind::LightningProbabilityPct
        );
    }
    hour.lightning_is_estimated = false;
    assert!(
        evaluate_hour(&hour, &task)
            .checks
            .iter()
            .all(|check| !check.is_estimated)
    );
}

#[test]
fn missing_optional_readings_and_unconfigured_thresholds_are_skipped() {
    let mut task = wind_task(1);
    task.thresholds.visibility_min_m = Some(ThresholdBound::new(1000.0, None));
    task.thresholds.snowfall_cm_h = Some(ThresholdBound::new(0.5, None));
    let mut hour = weather(0);
    hour.visibility_m = None;
    hour.snowfall_cm_h = None;
    hour.lightning_probability_pct = 100.0;
    let result = evaluate_hour(&hour, &task);
    assert!(result.suitable);
    assert!(!result.has_warn);
    assert_eq!(result.checks.len(), 1);
    assert_eq!(result.checks[0].metric, MetricKind::WindSpeedMs);
    task.thresholds = TaskThresholds::default();
    let result = evaluate_hour(&hour, &task);
    assert!(result.suitable);
    assert!(result.checks.is_empty());
    assert!(result.violated_metrics.is_empty());
}

#[test]
fn missing_warn_values_derive_each_physical_buffer_and_are_used_in_checks() {
    let cases = [
        (MetricKind::WindSpeedMs, 10.0, 8.5),
        (MetricKind::WindGustMs, 12.0, 10.5),
        (MetricKind::LightningProbabilityPct, 5.0, 2.5),
        (MetricKind::PrecipitationMmH, 1.0, 0.5),
        (MetricKind::TemperatureMinC, 5.0, 7.0),
        (MetricKind::TemperatureMaxC, 35.0, 33.0),
        (MetricKind::RelativeHumidityPct, 95.0, 90.0),
        (MetricKind::VisibilityMinM, 1000.0, 1500.0),
        (MetricKind::SnowfallCmH, 0.5, 0.25),
    ];
    for (metric, limit, expected_warn) in cases {
        let bound = ThresholdBound::new(limit, None);
        assert_eq!(bound.effective_warn(metric), expected_warn, "{metric:?}");
        let mut hour = weather(0);
        set_actual(&mut hour, metric, expected_warn);
        let result = evaluate_hour(&hour, &metric_task(metric, bound));
        assert!(result.suitable);
        assert!(result.has_warn);
        assert_eq!(result.checks[0].warn, expected_warn);
    }
}

#[test]
fn explicit_warn_overrides_fallback_and_nonnegative_buffers_are_clamped() {
    for metric in METRICS {
        assert_eq!(
            ThresholdBound::new(10.0, Some(9.0)).effective_warn(metric),
            9.0
        );
    }
    for metric in [
        MetricKind::WindSpeedMs,
        MetricKind::WindGustMs,
        MetricKind::RelativeHumidityPct,
    ] {
        assert_eq!(ThresholdBound::new(1.0, None).effective_warn(metric), 0.0);
    }
}

#[test]
fn windows_are_maximal_and_split_at_unsuitable_hours() {
    let task = wind_task(2);
    let mut forecast = forecast(11);
    forecast.hours[2].wind_speed_ms = 10.0;
    forecast.hours[6].wind_speed_ms = 10.0;
    let hours: Vec<_> = forecast
        .hours
        .iter()
        .map(|hour| evaluate_hour(hour, &task))
        .collect();
    let windows = find_windows(&hours, 2);
    let spans: Vec<_> = windows
        .iter()
        .map(|window| (window.start, window.end, window.hours))
        .collect();
    assert_eq!(
        spans,
        vec![
            (time(0), time(2), 2),
            (time(3), time(6), 3),
            (time(7), time(11), 4)
        ]
    );
}

#[test]
fn windows_split_at_missing_duplicate_and_backwards_local_hours() {
    let task = wind_task(2);
    for offsets in [[0, 1, 3, 4], [0, 1, 1, 2], [2, 3, 0, 1]] {
        let hours: Vec<_> = offsets
            .iter()
            .map(|offset| evaluate_hour(&weather(*offset), &task))
            .collect();
        let windows = find_windows(&hours, 2);
        assert_eq!(windows.len(), 2, "{offsets:?}");
        assert!(windows.iter().all(|window| window.hours == 2));
    }
}

#[test]
fn window_contiguity_uses_local_time_rather_than_epoch_time() {
    let task = wind_task(2);
    let first = evaluate_hour(&weather(0), &task);
    let mut second = evaluate_hour(&weather(1), &task);
    second.epoch_ms = first.epoch_ms;
    assert_eq!(find_windows(&[first, second], 2)[0].hours, 2);
}

#[test]
fn windows_deduplicate_all_warning_metrics_in_the_run() {
    let mut task = wind_task(2);
    task.thresholds.wind_gust_ms = Some(ThresholdBound::new(12.0, Some(10.5)));
    let hours: Vec<_> = (0..4)
        .map(|offset| {
            let mut hour = weather(offset);
            hour.wind_speed_ms = 9.0;
            hour.wind_gust_ms = 11.0;
            evaluate_hour(&hour, &task)
        })
        .collect();
    let windows = find_windows(&hours, 2);
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].hours, 4);
    assert!(windows[0].has_warn);
    assert_eq!(
        windows[0].warn_metrics,
        vec![MetricKind::WindSpeedMs, MetricKind::WindGustMs]
    );
}

#[test]
fn a_midnight_crossing_window_runs_from_2200_to_0300() {
    let task = wind_task(5);
    let hours: Vec<_> = (14..19)
        .map(|offset| evaluate_hour(&weather(offset), &task))
        .collect();
    let windows = find_windows(&hours, 5);
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].start, time(14));
    assert_eq!(windows[0].end, time(19));
    assert!(windows[0].end.date() > windows[0].start.date());
    assert_eq!(windows[0].hours, 5);
    let report = evaluate(
        &forecast(24),
        task.role,
        &task,
        PlannedPeriod {
            start: time(14),
            end: time(19),
        },
        EvalOptions {
            default_working_hours: None,
            ..EvalOptions::new(weather(0).epoch_ms)
        },
    );
    assert_eq!(report.action, Action::Go);
    assert_eq!(report.risk_level, RiskLevel::Low);
    assert_eq!(report.recommended_window, Some(windows[0].clone()));
}

#[test]
fn exactly_n_hours_qualify_but_n_minus_one_do_not() {
    let task = wind_task(4);
    let hours: Vec<_> = (0..4)
        .map(|offset| evaluate_hour(&weather(offset), &task))
        .collect();
    assert_eq!(find_windows(&hours, 4).len(), 1);
    assert!(find_windows(&hours[..3], 4).is_empty());
    assert_eq!(assess(&forecast(4), &task, 0, 4).action, Action::Go);
    assert_eq!(assess(&forecast(3), &task, 0, 4).action, Action::NoGo);
}

#[test]
fn zero_minimum_still_requires_one_suitable_hour() {
    let task = wind_task(0);
    let hour = evaluate_hour(&weather(0), &task);
    assert_eq!(find_windows(&[hour], 0)[0].hours, 1);
    assert!(find_windows(&[], 0).is_empty());
    assert_eq!(assess(&forecast(1), &task, 0, 1).action, Action::Go);
    assert_eq!(assess(&forecast(0), &task, 0, 1).action, Action::NoGo);
}

#[test]
fn a_clean_go_is_low_risk_and_uses_the_entire_planned_window() {
    let report = assess(&forecast(8), &wind_task(3), 0, 4);
    assert_eq!(report.action, Action::Go);
    assert_eq!(report.risk_level, RiskLevel::Low);
    assert!(report.caution_reasons.is_empty());
    assert!(report.primary_hazards.is_empty());
    assert_eq!(report.expected_improvement_at, None);
    let window = report.recommended_window.expect("Go window");
    assert_eq!((window.start, window.end), (time(0), time(4)));
    assert_eq!(report.all_windows_in_horizon[0].hours, 8);
}

#[test]
fn delay_recommends_the_first_later_window_and_reports_improvement() {
    let mut forecast = forecast(10);
    for hour in &mut forecast.hours[..3] {
        hour.wind_speed_ms = 10.0;
    }
    let report = assess(&forecast, &wind_task(3), 0, 3);
    assert_eq!(report.action, Action::Delay);
    assert_eq!(report.risk_level, RiskLevel::Caution);
    assert_eq!(
        report.caution_reasons,
        vec![CautionReason::DelayedOrSubWindow]
    );
    assert_eq!(report.expected_improvement_at, Some(time(3)));
    assert_eq!(
        report.recommended_window.expect("later window").start,
        time(3)
    );
}

#[test]
fn delay_prefers_a_window_at_or_after_planned_start_over_an_earlier_one() {
    let mut forecast = forecast(28);
    for hour in &mut forecast.hours[3..22] {
        hour.wind_speed_ms = 10.0;
    }
    let report = evaluate(
        &forecast,
        Role::SiteManager,
        &wind_task(3),
        PlannedPeriod {
            start: time(10),
            end: time(12),
        },
        EvalOptions::new(weather(0).epoch_ms),
    );
    assert_eq!(report.action, Action::Delay);
    assert_eq!(
        report.recommended_window.expect("later window").start,
        time(22)
    );
    assert_eq!(report.expected_improvement_at, Some(time(22)));
}

#[test]
fn delay_falls_back_to_the_earliest_horizon_window() {
    let mut forecast = forecast(20);
    for hour in &mut forecast.hours[3..] {
        hour.wind_speed_ms = 10.0;
    }
    let report = assess(&forecast, &wind_task(3), 10, 12);
    assert_eq!(report.action, Action::Delay);
    assert_eq!(
        report.recommended_window.expect("earlier window").start,
        time(0)
    );
    assert_eq!(report.expected_improvement_at, Some(time(0)));
}

#[test]
fn a_window_straddling_planned_boundaries_does_not_produce_go() {
    let report = assess(&forecast(6), &wind_task(3), 1, 3);
    assert_eq!(report.action, Action::Delay);
    let window = report.recommended_window.expect("horizon window");
    assert_eq!((window.start, window.end), (time(0), time(6)));
}

#[test]
fn go_selects_the_earliest_suitable_window_even_if_a_later_one_has_no_warn() {
    let mut forecast = forecast(8);
    forecast.hours[0].wind_speed_ms = 9.0;
    forecast.hours[1].wind_speed_ms = 9.0;
    forecast.hours[2].wind_speed_ms = 10.0;
    let report = assess(&forecast, &wind_task(2), 0, 8);
    assert_eq!(report.action, Action::Go);
    let window = report.recommended_window.expect("earliest planned window");
    assert_eq!((window.start, window.end), (time(0), time(2)));
    assert!(window.has_warn);
}

#[test]
fn no_go_is_high_risk_even_with_stale_data_and_reports_no_window() {
    let mut forecast = forecast(8);
    forecast.fetched_at_epoch_ms -= 7 * 3_600_000;
    for hour in &mut forecast.hours {
        hour.wind_speed_ms = 10.0;
    }
    let report = assess(&forecast, &wind_task(3), 0, 4);
    assert_eq!(report.action, Action::NoGo);
    assert_eq!(report.risk_level, RiskLevel::High);
    assert!(report.caution_reasons.is_empty());
    assert!(report.recommended_window.is_none());
    assert!(report.all_windows_in_horizon.is_empty());
    assert_eq!(report.expected_improvement_at, None);
    assert!(report.is_stale);
}

#[test]
fn no_go_reports_the_first_suitable_hour_even_if_the_run_is_too_short() {
    let mut forecast = forecast(8);
    for hour in &mut forecast.hours[..6] {
        hour.wind_speed_ms = 10.0;
    }
    let report = assess(&forecast, &wind_task(4), 0, 4);
    assert_eq!(report.action, Action::NoGo);
    assert_eq!(report.expected_improvement_at, Some(time(6)));
}

#[test]
fn no_go_does_not_report_an_earlier_suitable_hour_as_improvement() {
    let mut forecast = forecast(8);
    for hour in &mut forecast.hours[1..] {
        hour.wind_speed_ms = 10.0;
    }
    let report = assess(&forecast, &wind_task(3), 4, 8);
    assert_eq!(report.action, Action::NoGo);
    assert_eq!(report.expected_improvement_at, None);
}

#[test]
fn a_subwindow_alone_causes_caution_when_the_buffer_is_disabled() {
    let mut forecast = forecast(8);
    for hour in &mut forecast.hours[4..] {
        hour.wind_speed_ms = 10.0;
    }
    let task = wind_task(3);
    let report = evaluate(
        &forecast,
        task.role,
        &task,
        PlannedPeriod {
            start: time(0),
            end: time(8),
        },
        EvalOptions {
            post_window_buffer_hours: 0,
            ..EvalOptions::new(weather(0).epoch_ms)
        },
    );
    assert_eq!(report.action, Action::Go);
    assert_eq!(report.risk_level, RiskLevel::Caution);
    assert_eq!(
        report.caution_reasons,
        vec![CautionReason::DelayedOrSubWindow]
    );
}

#[test]
fn incomplete_planned_coverage_causes_caution_without_an_unsafe_hour() {
    let report = assess(&forecast(2), &wind_task(2), 0, 4);
    assert_eq!(report.action, Action::Go);
    assert_eq!(report.risk_level, RiskLevel::Caution);
    assert!(report.hourly.iter().all(|hour| hour.suitable));
    assert_eq!(
        report.caution_reasons,
        vec![CautionReason::DelayedOrSubWindow]
    );
}

#[test]
fn warning_margin_alone_causes_caution_and_deduplicates_metrics() {
    let mut forecast = forecast(8);
    for hour in &mut forecast.hours[..4] {
        hour.wind_speed_ms = 8.5;
    }
    let report = assess(&forecast, &wind_task(3), 0, 4);
    assert_eq!(report.action, Action::Go);
    assert_eq!(report.risk_level, RiskLevel::Caution);
    assert_eq!(
        report.caution_reasons,
        vec![CautionReason::WarningMargin {
            metrics: vec![MetricKind::WindSpeedMs]
        }]
    );
    assert!(report.primary_hazards.is_empty());
}

#[test]
fn post_window_hazard_alone_causes_caution_and_reports_the_earliest_hazard() {
    let mut forecast = forecast(8);
    forecast.hours[4].wind_speed_ms = 10.0;
    forecast.hours[5].wind_speed_ms = 12.0;
    let report = assess(&forecast, &wind_task(3), 0, 4);
    assert_eq!(report.action, Action::Go);
    assert_eq!(report.risk_level, RiskLevel::Caution);
    assert_eq!(
        report.caution_reasons,
        vec![CautionReason::PostWindowHazard {
            hazard_at: time(4),
            metrics: vec![MetricKind::WindSpeedMs]
        }]
    );
    assert_eq!(report.primary_hazards, vec![MetricKind::WindSpeedMs]);
}

#[test]
fn post_window_buffer_includes_the_last_hour_but_excludes_its_end() {
    let mut forecast = forecast(8);
    forecast.hours[5].wind_speed_ms = 10.0;
    let report = assess(&forecast, &wind_task(3), 0, 4);
    assert_eq!(
        report.caution_reasons,
        vec![CautionReason::PostWindowHazard {
            hazard_at: time(5),
            metrics: vec![MetricKind::WindSpeedMs]
        }]
    );
    forecast.hours[5].wind_speed_ms = 3.0;
    forecast.hours[6].wind_speed_ms = 10.0;
    let report = assess(&forecast, &wind_task(3), 0, 4);
    assert_eq!(report.risk_level, RiskLevel::Low);
    assert!(report.caution_reasons.is_empty());
}

#[test]
fn stale_cache_alone_causes_caution() {
    let mut forecast = forecast(8);
    forecast.fetched_at_epoch_ms -= 7 * 3_600_000;
    let report = assess(&forecast, &wind_task(3), 0, 4);
    assert_eq!(report.action, Action::Go);
    assert_eq!(report.risk_level, RiskLevel::Caution);
    assert_eq!(
        report.caution_reasons,
        vec![CautionReason::StaleCache { age_hours: 7.0 }]
    );
    assert_eq!(report.cache_age_hours, 7.0);
    assert!(report.is_stale);
}

#[test]
fn all_four_caution_reasons_are_collected_in_order() {
    let mut forecast = forecast(8);
    forecast.fetched_at_epoch_ms -= 7 * 3_600_000;
    for hour in &mut forecast.hours[..3] {
        hour.wind_speed_ms = 9.0;
    }
    for hour in &mut forecast.hours[3..] {
        hour.wind_speed_ms = 10.0;
    }
    let report = assess(&forecast, &wind_task(3), 0, 6);
    assert_eq!(report.action, Action::Go);
    assert_eq!(report.risk_level, RiskLevel::Caution);
    assert_eq!(
        report.caution_reasons,
        vec![
            CautionReason::DelayedOrSubWindow,
            CautionReason::WarningMargin {
                metrics: vec![MetricKind::WindSpeedMs]
            },
            CautionReason::PostWindowHazard {
                hazard_at: time(3),
                metrics: vec![MetricKind::WindSpeedMs]
            },
            CautionReason::StaleCache { age_hours: 7.0 },
        ]
    );
}

#[test]
fn site_access_requires_the_full_planned_period_and_cannot_use_a_shorter_subwindow() {
    let mut forecast = forecast(8);
    forecast.hours[3].lightning_probability_pct = 5.0;
    let task = task(TaskId::SiteAccess);
    let report = assess(&forecast, &task, 0, 4);
    assert_eq!(report.action, Action::Delay);
    let window = report.recommended_window.expect("full replacement period");
    assert_eq!(
        (window.start, window.end, window.hours),
        (time(4), time(8), 4)
    );
    forecast.hours.truncate(7);
    let report = assess(&forecast, &task, 0, 4);
    assert_eq!(report.action, Action::NoGo);
}

#[test]
fn role_horizons_are_24_and_168_hours_with_an_exclusive_end() {
    let forecast = forecast(180);
    let task = wind_task(3);
    for role in [Role::SiteTechnician, Role::SiteManager] {
        let report = evaluate(
            &forecast,
            role,
            &task,
            PlannedPeriod {
                start: time(0),
                end: time(4),
            },
            EvalOptions::new(weather(0).epoch_ms),
        );
        let count = role.planning_horizon_hours();
        assert_eq!(report.hourly.len(), count);
        assert_eq!(report.hourly[0].local_time, time(0));
        assert_eq!(report.hourly[count - 1].local_time, time(count as i64 - 1));
    }
}

#[test]
fn a_later_window_can_be_in_the_manager_horizon_but_outside_the_technician_horizon() {
    let mut forecast = forecast(180);
    for hour in &mut forecast.hours {
        hour.wind_speed_ms = 10.0;
    }
    for hour in &mut forecast.hours[24..28] {
        hour.wind_speed_ms = 3.0;
    }
    let task = wind_task(4);
    let planned = PlannedPeriod {
        start: time(0),
        end: time(4),
    };
    let options = EvalOptions::new(weather(0).epoch_ms);
    let technician = evaluate(&forecast, Role::SiteTechnician, &task, planned, options);
    let manager = evaluate(&forecast, Role::SiteManager, &task, planned, options);
    assert_eq!(technician.action, Action::NoGo);
    assert_eq!(technician.expected_improvement_at, None);
    assert_eq!(manager.action, Action::Delay);
    assert_eq!(manager.expected_improvement_at, Some(time(24)));
}

#[test]
fn planned_hours_are_retained_when_now_is_later_than_planned_start() {
    let mut forecast = forecast(40);
    forecast.fetched_at_epoch_ms = weather(10).epoch_ms;
    let task = wind_task(3);
    let report = evaluate(
        &forecast,
        task.role,
        &task,
        PlannedPeriod {
            start: time(0),
            end: time(4),
        },
        EvalOptions::new(weather(10).epoch_ms),
    );
    assert_eq!(report.action, Action::Go);
    assert_eq!(report.risk_level, RiskLevel::Low);
    assert_eq!(
        report.hourly.first().expect("first hour").local_time,
        time(0)
    );
    assert_eq!(
        report.hourly.last().expect("last hour").local_time,
        time(23)
    );
}

#[test]
fn a_forecast_starting_at_planned_start_is_included_when_now_is_earlier() {
    let forecast = forecast(8);
    let task = wind_task(3);
    let report = evaluate(
        &forecast,
        task.role,
        &task,
        PlannedPeriod {
            start: time(0),
            end: time(4),
        },
        EvalOptions::new(weather(-2).epoch_ms),
    );
    assert_eq!(report.action, Action::Go);
    assert_eq!(report.hourly[0].local_time, time(0));
    assert_eq!(
        report.recommended_window.expect("planned window").start,
        time(0)
    );
}

#[test]
fn horizon_starts_at_the_first_future_forecast_hour_when_planning_is_later() {
    let forecast = forecast(40);
    let task = wind_task(3);
    let report = evaluate(
        &forecast,
        task.role,
        &task,
        PlannedPeriod {
            start: time(8),
            end: time(12),
        },
        EvalOptions::new(weather(2).epoch_ms + 1),
    );
    assert_eq!(report.action, Action::Go);
    assert_eq!(
        report.hourly.first().expect("first hour").local_time,
        time(3)
    );
    assert_eq!(
        report.hourly.last().expect("last hour").local_time,
        time(26)
    );
}

#[test]
fn planned_hours_are_evaluated_even_when_all_forecast_hours_are_in_the_past() {
    let mut forecast = forecast(8);
    forecast.fetched_at_epoch_ms = weather(100).epoch_ms;
    let task = wind_task(3);
    let report = evaluate(
        &forecast,
        task.role,
        &task,
        PlannedPeriod {
            start: time(0),
            end: time(4),
        },
        EvalOptions::new(weather(100).epoch_ms),
    );
    assert_eq!(report.action, Action::Go);
    assert_eq!(report.hourly.len(), 8);
}

#[test]
fn horizon_is_bounded_by_elapsed_local_hours_even_if_the_forecast_has_gaps() {
    let mut forecast = forecast(30);
    forecast
        .hours
        .retain(|hour| hour.local_time == time(0) || hour.local_time >= time(23));
    let report = assess(&forecast, &wind_task(1), 0, 1);
    assert_eq!(report.hourly.len(), 2);
    assert_eq!(report.hourly[1].local_time, time(23));
}

#[test]
fn primary_hazards_are_ranked_by_planned_frequency_and_deduplicated() {
    let mut forecast = forecast(8);
    let mut task = wind_task(4);
    task.thresholds.wind_gust_ms = Some(ThresholdBound::new(12.0, Some(10.5)));
    task.thresholds.lightning_probability_pct = Some(ThresholdBound::new(5.0, Some(2.0)));
    forecast.hours[0].wind_speed_ms = 10.0;
    forecast.hours[0].wind_gust_ms = 12.0;
    for hour in &mut forecast.hours[1..4] {
        hour.lightning_probability_pct = 5.0;
    }
    for hour in &mut forecast.hours[4..] {
        hour.wind_speed_ms = 10.0;
    }
    let report = assess(&forecast, &task, 0, 4);
    assert_eq!(
        report.primary_hazards,
        vec![
            MetricKind::LightningProbabilityPct,
            MetricKind::WindSpeedMs,
            MetricKind::WindGustMs
        ]
    );
}

#[test]
fn estimated_lightning_flag_uses_all_horizon_hours_even_without_a_threshold() {
    let mut forecast = forecast(30);
    forecast.hours[23].lightning_is_estimated = true;
    let report = assess(&forecast, &wind_task(3), 0, 4);
    assert!(report.uses_estimated_lightning);
    forecast.hours[23].lightning_is_estimated = false;
    forecast.hours[24].lightning_is_estimated = true;
    let report = assess(&forecast, &wind_task(3), 0, 4);
    assert!(!report.uses_estimated_lightning);
}

#[test]
fn hardegsen_fixture_allows_morning_work_with_caution_before_the_lightning_spike() {
    #[derive(Deserialize)]
    struct Fixture {
        site_id: String,
        timezone: String,
        fetched_at_epoch_ms: i64,
        hours: Vec<HourlyWeather>,
    }
    let fixture: Fixture =
        serde_json::from_str(include_str!("../../../fixtures/hardegsen_demo.json"))
            .expect("Hardegsen fixture");
    let sites = load_embedded_sites_config().expect("site config");
    let site = sites.find(&fixture.site_id).expect("fixture site").clone();
    assert_eq!(site.timezone, fixture.timezone);
    let forecast = ForecastSeries {
        site,
        source: "fixture".into(),
        fetched_at_epoch_ms: fixture.fetched_at_epoch_ms,
        hours: fixture.hours,
    };
    let report = assess(&forecast, &task(TaskId::BladeDelaminationRepair), 0, 8);
    assert_eq!(report.action, Action::Go);
    assert_eq!(report.risk_level, RiskLevel::Caution);
    let window = report.recommended_window.as_ref().expect("morning window");
    assert_eq!(window.start, time(0));
    assert!(window.end >= time(4));
    assert!(
        report
            .hourly
            .iter()
            .filter(|hour| hour.local_time >= time(0) && hour.local_time < time(4))
            .all(|hour| hour.suitable)
    );
    assert!(
        report
            .caution_reasons
            .contains(&CautionReason::DelayedOrSubWindow)
    );
    assert!(report.caution_reasons.iter().any(|reason| matches!(reason, CautionReason::PostWindowHazard { hazard_at, metrics } if *hazard_at == time(6) && metrics.contains(&MetricKind::LightningProbabilityPct))));
}

#[test]
fn go_verdict_window_factors_are_never_exceeded_even_when_planned_period_has_later_hazards() {
    let mut forecast = forecast(11);
    for hour in &mut forecast.hours[4..6] {
        hour.wind_speed_ms = 9.4;
        hour.wind_gust_ms = 11.0;
    }
    for hour in &mut forecast.hours[6..8] {
        hour.wind_speed_ms = 11.0;
        hour.wind_gust_ms = 17.5;
        hour.lightning_probability_pct = 32.0;
    }
    forecast.hours[6].lightning_probability_pct = 30.0;
    forecast.hours[7].lightning_is_estimated = true;
    forecast.hours[10].precipitation_mm_h = 8.0;

    let report = assess(&forecast, &task(TaskId::BladeDelaminationRepair), 0, 8);
    assert_eq!(report.action, Action::Go);
    assert_eq!(report.risk_level, RiskLevel::Caution);
    let window = report.recommended_window.as_ref().expect("safe window");
    assert_eq!((window.start, window.end), (time(0), time(6)));

    let factors = window_factor_readings(&report);
    assert!(
        factors
            .iter()
            .all(|reading| reading.status != MetricStatus::Exceeded)
    );
    for (reading, metric, actual) in [
        (&factors[0], MetricKind::WindSpeedMs, 9.4),
        (&factors[1], MetricKind::WindGustMs, 11.0),
    ] {
        assert_eq!(reading.metric, metric);
        assert_eq!(reading.status, MetricStatus::Warn);
        assert_eq!(reading.actual, actual);
        assert_eq!(reading.peak_hour, time(4));
        assert_eq!(reading.span_start, Some(time(4)));
        assert_eq!(reading.span_end, Some(time(6)));
    }

    let hazards = post_window_hazards(&report);
    assert_eq!(hazards.len(), 3);
    assert_eq!(hazards[0].metric, MetricKind::LightningProbabilityPct);
    assert_eq!(hazards[0].actual, 32.0);
    assert_eq!(hazards[0].peak_hour, time(7));
    assert!(hazards[0].is_estimated);
    assert_eq!(hazards[1].metric, MetricKind::WindGustMs);
    assert_eq!(hazards[1].actual, 17.5);
    for hazard in hazards {
        assert_eq!(hazard.status, MetricStatus::Exceeded);
        assert_eq!(hazard.span_start, Some(time(6)));
        assert_eq!(hazard.span_end, Some(time(8)));
    }
}

#[test]
fn nogo_verdict_factors_reflect_planned_exceeded_hazards() {
    let mut forecast = forecast(10);
    for hour in &mut forecast.hours {
        hour.temperature_2m_c = 4.0;
    }
    forecast.hours[3].temperature_2m_c = -2.0;
    forecast.hours[8].temperature_2m_c = -10.0;
    let task = metric_task(
        MetricKind::TemperatureMinC,
        ThresholdBound::new(5.0, Some(7.0)),
    );
    let report = assess(&forecast, &task, 0, 8);
    assert_eq!(report.action, Action::NoGo);
    let readings = window_factor_readings(&report);
    assert_eq!(readings.len(), 1);
    let reading = &readings[0];
    assert_eq!(reading.status, MetricStatus::Exceeded);
    assert_eq!(reading.metric, MetricKind::TemperatureMinC);
    assert_eq!(reading.actual, -2.0);
    assert_eq!(reading.ratio_to_limit, 1.0);
    assert_eq!(reading.peak_hour, time(3));
    assert_eq!(reading.span_start, Some(time(0)));
    assert_eq!(reading.span_end, Some(time(8)));
    assert_eq!(post_window_hazards(&report), readings);
}

#[test]
fn cache_age_is_fractional_and_only_strictly_older_data_is_stale() {
    let forecast = forecast(8);
    let fetched = forecast.fetched_at_epoch_ms;
    let cases = [
        (0, 0.0, false),
        (5_400_000, 1.5, false),
        (21_600_000, 6.0, false),
        (21_600_001, 21_600_001.0 / 3_600_000.0, true),
    ];
    for (elapsed_ms, age_hours, is_stale) in cases {
        let status = compute_cache_status(&forecast, fetched + elapsed_ms, 6.0);
        assert_eq!(status.fetched_at_epoch_ms, fetched);
        assert_eq!(status.age_hours, age_hours);
        assert_eq!(status.is_stale, is_stale);
    }
    assert!(compute_cache_status(&forecast, fetched + 5_400_000, 1.0).is_stale);
}

#[test]
fn cache_age_is_clamped_to_zero_for_a_future_fetch_timestamp() {
    let forecast = forecast(8);
    let status = compute_cache_status(&forecast, forecast.fetched_at_epoch_ms - 3_600_000, 6.0);
    assert_eq!(status.age_hours, 0.0);
    assert!(!status.is_stale);
}

#[test]
fn remaining_horizon_counts_hours_at_or_after_now_including_all_future_hours() {
    let forecast = forecast(6);
    let cases = [
        (weather(-2).epoch_ms, 6),
        (weather(0).epoch_ms, 6),
        (weather(1).epoch_ms - 1, 5),
        (weather(3).epoch_ms, 3),
        (weather(3).epoch_ms + 1, 2),
        (weather(100).epoch_ms, 0),
    ];
    for (now, expected) in cases {
        assert_eq!(
            compute_cache_status(&forecast, now, 6.0).remaining_horizon_hours,
            expected
        );
    }
}

#[test]
fn an_empty_forecast_produces_no_go_without_panicking() {
    let forecast = forecast(0);
    let report = assess(&forecast, &wind_task(3), 0, 4);
    assert_eq!(report.action, Action::NoGo);
    assert_eq!(report.risk_level, RiskLevel::High);
    assert!(report.hourly.is_empty());
    assert!(report.primary_hazards.is_empty());
    assert!(!report.uses_estimated_lightning);
    assert_eq!(report.expected_improvement_at, None);
    assert_eq!(
        compute_cache_status(&forecast, weather(0).epoch_ms, 6.0).remaining_horizon_hours,
        0
    );
}

#[test]
fn working_hours_default_06_to_20_clips_windows_and_never_crosses_overnight() {
    let forecast = forecast(48);
    let task = wind_task(3);
    let report = evaluate(
        &forecast,
        Role::SiteManager,
        &task,
        PlannedPeriod {
            start: time(14),
            end: time(19),
        },
        EvalOptions::new(weather(0).epoch_ms),
    );
    assert_eq!(report.action, Action::Delay);
    assert_eq!(report.all_windows_in_horizon.len(), 2);
    assert_eq!(
        (
            report.all_windows_in_horizon[0].start,
            report.all_windows_in_horizon[0].end
        ),
        (time(0), time(12))
    );
    assert_eq!(
        (
            report.all_windows_in_horizon[1].start,
            report.all_windows_in_horizon[1].end
        ),
        (time(22), time(36))
    );
    let recommended = report.recommended_window.expect("next morning window");
    assert_eq!((recommended.start, recommended.end), (time(22), time(36)));
}

#[test]
fn per_task_working_hours_override_and_all_day_shift_boundaries() {
    let forecast = forecast(48);
    let mut custom = wind_task(2);
    custom.working_hours = Some(WorkingHours::new(9, 15));
    let report = evaluate(
        &forecast,
        Role::SiteManager,
        &custom,
        PlannedPeriod {
            start: time(0),
            end: time(8),
        },
        EvalOptions::new(weather(0).epoch_ms),
    );
    assert_eq!(report.action, Action::Go);
    let win = report.recommended_window.expect("custom shift window");
    assert_eq!((win.start, win.end), (time(1), time(7)));

    let evaluated: Vec<_> = forecast
        .hours
        .iter()
        .map(|h| evaluate_hour(h, &custom))
        .collect();
    let all_day = find_windows_within(&evaluated, 3, Some(WorkingHours::ALL_DAY));
    assert!(all_day.len() >= 2);
    for w in &all_day {
        let last_hour = w.end - Duration::hours(1);
        assert_eq!(w.start.date(), last_hour.date());
    }
}

#[test]
fn invalid_working_hours_in_config_is_rejected() {
    let bad_app = r#"
default_weather_provider = "open_meteo"
default_site_id = "hardegsen"
default_locale = "en"
stale_after_hours = 6.0
post_window_buffer_hours = 2
[working_hours]
start_hour = 20
end_hour = 6
[ai]
protocol = "offline"
base_url = ""
api_key = ""
model = ""
timeout_secs = 20
"#;
    assert!(parse_app_config(bad_app).is_err());

    let bad_task = r#"
[[tasks]]
id = "site_access"
role = "site_manager"
priority = "critical"
name = "Site access"
working_hours = { start_hour = 8, end_hour = 25 }
[tasks.thresholds]
wind_speed_ms = { limit = 18.0 }
"#;
    assert!(parse_tasks_config(bad_task).is_err());
}

#[test]
fn seven_day_hardegsen_fixture_covers_full_week_of_varied_days() {
    #[derive(Deserialize)]
    struct Fixture {
        site_id: String,
        fetched_at_epoch_ms: i64,
        hours: Vec<HourlyWeather>,
    }
    let fixture: Fixture =
        serde_json::from_str(include_str!("../../../fixtures/hardegsen_demo.json"))
            .expect("Hardegsen 7-day fixture");
    let sites = load_embedded_sites_config().expect("site config");
    let site = sites.find(&fixture.site_id).expect("fixture site").clone();
    let forecast = ForecastSeries {
        site,
        source: "fixture".into(),
        fetched_at_epoch_ms: fixture.fetched_at_epoch_ms,
        hours: fixture.hours,
    };
    assert_eq!(forecast.hours.len(), 162);

    let repair = task(TaskId::BladeDelaminationRepair);
    let report = evaluate(
        &forecast,
        Role::SiteManager,
        &repair,
        PlannedPeriod {
            start: time(0),
            end: time(8),
        },
        EvalOptions::new(forecast.fetched_at_epoch_ms),
    );
    assert_eq!(report.all_windows_in_horizon.len(), 5);
    for w in &report.all_windows_in_horizon {
        assert!(w.start.hour() >= 6, "window started before 06:00: {w:?}");
        assert!(
            w.end.date() == w.start.date() && w.end.hour() <= 20,
            "window ended after 20:00 or crossed day: {w:?}"
        );
    }
}
