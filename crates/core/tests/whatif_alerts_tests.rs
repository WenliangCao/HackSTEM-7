use std::cell::RefCell;
use std::collections::HashSet;

use chrono::{Duration, NaiveDate, NaiveDateTime, Timelike};
use hackstem_core::alerts::{
    due_pre_armed_alerts, generate_alert_timeline, merge_alerts_by_timestamp,
};
use hackstem_core::config::{load_embedded_sites_config, load_embedded_tasks_config};
use hackstem_core::intent::{IntentError, parse_and_validate_intent};
use hackstem_core::offline_advisor::{explain_assessment, explain_what_if};
use hackstem_core::sms::{SMS_MAX_CHARS, format_merged_alerts_sms, format_sms_alert};
use hackstem_core::what_if::{solve, solve_with};
use hackstem_core::{
    Action, AdvisorOutput, AlertChannel, AlertSeverity, AssessmentReport, CautionReason,
    EvalOptions, ForecastSeries, HourEvaluation, LocaleCode, MetricCheck, MetricKind, MetricStatus,
    ParsedIntent, PlannedPeriod, RiskLevel, Role, Site, TaskId, TaskSpec, TasksConfig, TimeWindow,
    WhatIfIntentKind, WhatIfResult, WorkingHours,
};

const HOUR_MS: i64 = 3_600_000;

fn time(value: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M").expect("test date and time")
}

fn day() -> NaiveDate {
    time("2026-12-04 08:00").date()
}

fn at(hour: u32) -> NaiveDateTime {
    day().and_hms_opt(hour, 0, 0).expect("test hour")
}

fn epoch(local: NaiveDateTime) -> i64 {
    local.and_utc().timestamp_millis() - HOUR_MS
}

fn site() -> Site {
    load_embedded_sites_config()
        .expect("embedded sites")
        .find("hardegsen")
        .expect("Hardegsen")
        .clone()
}

fn tasks() -> TasksConfig {
    load_embedded_tasks_config().expect("embedded tasks")
}

fn planned() -> PlannedPeriod {
    PlannedPeriod {
        start: at(8),
        end: at(16),
    }
}

fn window(start: NaiveDateTime, end: NaiveDateTime) -> TimeWindow {
    TimeWindow {
        start,
        end,
        hours: usize::try_from((end - start).num_hours()).expect("positive test window"),
        has_warn: false,
        warn_metrics: Vec::new(),
    }
}

fn forecast() -> ForecastSeries {
    ForecastSeries {
        site: site(),
        source: "deterministic-test".into(),
        fetched_at_epoch_ms: epoch(at(6)),
        hours: Vec::new(),
    }
}

fn report(action: Action, risk_level: RiskLevel) -> AssessmentReport {
    let recommended_window = (action != Action::NoGo).then(|| window(at(8), at(16)));
    AssessmentReport {
        role: Role::SiteTechnician,
        task: TaskId::BladeDelaminationRepair,
        site: site(),
        planned: planned(),
        action,
        risk_level,
        caution_reasons: Vec::new(),
        all_windows_in_horizon: recommended_window.clone().into_iter().collect(),
        recommended_window,
        hourly: (8..18)
            .map(|hour| evaluated_hour(hour, true, 0.0))
            .collect(),
        primary_hazards: Vec::new(),
        expected_improvement_at: None,
        cache_age_hours: 1.0,
        is_stale: false,
        uses_estimated_lightning: false,
        extra_hazards: Vec::new(),
        has_data_gaps: false,
    }
}

fn evaluated_hour(hour: u32, suitable: bool, lightning: f64) -> HourEvaluation {
    let mut violated_metrics = Vec::new();
    if !suitable {
        violated_metrics.push(MetricKind::WindGustMs);
    }
    if lightning >= 5.0 {
        violated_metrics.push(MetricKind::LightningProbabilityPct);
    }
    HourEvaluation {
        local_time: at(hour),
        epoch_ms: epoch(at(hour)),
        suitable,
        has_warn: false,
        checks: vec![MetricCheck {
            metric: MetricKind::LightningProbabilityPct,
            actual: lightning,
            warn: 2.0,
            limit: 5.0,
            status: if lightning >= 5.0 {
                MetricStatus::Exceeded
            } else {
                MetricStatus::Ok
            },
            is_estimated: false,
        }],
        violated_metrics,
        extra_checks: Vec::new(),
        missing_data: Vec::new(),
    }
}

fn intent(kind: WhatIfIntentKind) -> ParsedIntent {
    ParsedIntent {
        intent: kind,
        task: TaskId::BladeDelaminationRepair,
        site: site().id,
        target_day: None,
        second_task: None,
    }
}

fn stub_report(
    forecast: &ForecastSeries,
    role: Role,
    task: &TaskSpec,
    planned: PlannedPeriod,
    _options: EvalOptions,
) -> AssessmentReport {
    let mut report = report(Action::Go, RiskLevel::Low);
    report.site = forecast.site.clone();
    report.role = role;
    report.task = task.id.clone();
    report.planned = planned;
    report.recommended_window = Some(window(planned.start, planned.end));
    report.all_windows_in_horizon = report.recommended_window.clone().into_iter().collect();
    report
}

fn solve_stub(
    intent: &ParsedIntent,
    primary: AssessmentReport,
    secondary: Option<AssessmentReport>,
) -> WhatIfResult {
    solve_with(
        intent,
        &forecast(),
        Role::SiteTechnician,
        &tasks(),
        planned(),
        EvalOptions::new(epoch(at(6))),
        |_, _, task, _, _| {
            if task.id == intent.task {
                primary.clone()
            } else {
                secondary.clone().expect("secondary stub report")
            }
        },
    )
    .expect("valid what-if")
}

#[test]
fn parses_plain_and_markdown_fenced_json() {
    let json = r#"{"intent":"reschedule","task":"blade_delamination_repair","site":"hardegsen","target_day":"2026-12-09","second_task":null}"#;
    let expected_day = NaiveDate::from_ymd_opt(2026, 12, 9).expect("target day");
    for payload in [
        json.to_owned(),
        format!("  ```json\n{json}\n```  "),
        format!("```\n{json}\n```"),
        format!("```JSON\r\n{json}\r\n```"),
    ] {
        let parsed = parse_and_validate_intent(&payload, &[site()]).expect("intent JSON");
        assert_eq!(parsed.intent, WhatIfIntentKind::Reschedule);
        assert_eq!(parsed.target_day, Some(expected_day));
    }
    let chained = r#"{"intent":"chain_tasks","task":"blade_delamination_repair","site":"hardegsen","second_task":"tower_nacelle_inspection"}"#;
    assert_eq!(
        parse_and_validate_intent(chained, &[site()])
            .expect("chain intent")
            .second_task,
        Some(TaskId::TowerNacelleInspection)
    );
}

#[test]
fn rejects_unknown_fields_enum_variants_and_invalid_dates() {
    let valid = r#"{"intent":"explain","task":"blade_delamination_repair","site":"hardegsen"}"#;
    let mut bad_payloads = vec![
        valid.replace("\"explain\"", "\"override_safety\""),
        valid.replace("blade_delamination_repair", "unconfigured_task"),
        valid.replace('}', ",\"ignore_limits\":true}"),
        valid.replace('}', ",\"second_task\":\"unknown\"}"),
        valid.replace("\"site\":", "\"site\":42,\"unused\":"),
        format!("```rust\n{valid}\n```"),
        format!("```json\n{valid}\n``` trailing text"),
        format!("{valid} {valid}"),
        "not json".into(),
    ];
    for date in [
        "2026-12-32",
        "2026-02-29",
        "04/12/2026",
        "2026-1-4",
        "+10000-12-04",
        "-0001-12-04",
        "2026-12-04T08:00:00",
    ] {
        bad_payloads.push(valid.replace('}', &format!(",\"target_day\":\"{date}\"}}")));
    }
    for payload in bad_payloads {
        assert!(
            matches!(
                parse_and_validate_intent(&payload, &[site()]),
                Err(IntentError::InvalidJson(_))
            ),
            "accepted invalid payload: {payload}"
        );
    }
}

#[test]
fn rejects_unknown_site_and_missing_intent_fields() {
    let payload = r#"{"intent":"explain","task":"blade_delamination_repair","site":"missing"}"#;
    assert_eq!(
        parse_and_validate_intent(payload, &[site()]),
        Err(IntentError::UnknownSite("missing".into()))
    );
    let valid = payload.replace("missing", "hardegsen");
    for (kind, field) in [("reschedule", "target_day"), ("chain_tasks", "second_task")] {
        let json = valid.replace("explain", kind);
        assert_eq!(
            parse_and_validate_intent(&json, &[site()]),
            Err(IntentError::MissingField(field))
        );
        let json = json.replace('}', &format!(",\"{field}\":null}}"));
        assert_eq!(
            parse_and_validate_intent(&json, &[site()]),
            Err(IntentError::MissingField(field))
        );
    }
}

#[test]
fn explain_preserves_the_evaluation_and_feasibility() {
    for (action, risk, feasible) in [
        (Action::Go, RiskLevel::Low, true),
        (Action::Delay, RiskLevel::Caution, true),
        (Action::NoGo, RiskLevel::High, false),
    ] {
        let expected = report(action, risk);
        let result = solve_stub(&intent(WhatIfIntentKind::Explain), expected.clone(), None);
        assert_eq!(result.feasible, feasible);
        assert_eq!(result.primary_report, expected);
        assert!(result.secondary_report.is_none());
        assert!(!result.summary_facts.is_empty());
    }
}

#[test]
fn reschedule_passes_shifted_period_and_evaluation_context() {
    let target_day = day().succ_opt().expect("tomorrow");
    for (start, end) in [
        ("2026-12-04 08:15", "2026-12-04 16:45"),
        ("2026-12-04 22:30", "2026-12-05 03:45"),
        ("2026-12-04 09:00", "2026-12-06 09:00"),
    ] {
        let original = PlannedPeriod {
            start: time(start),
            end: time(end),
        };
        let mut request = intent(WhatIfIntentKind::Reschedule);
        request.target_day = Some(target_day);
        let options = EvalOptions::new(epoch(at(7)));
        let calls = RefCell::new(Vec::new());
        let result = solve_with(
            &request,
            &forecast(),
            Role::SiteManager,
            &tasks(),
            original,
            options,
            |forecast, role, task, period, received_options| {
                assert_eq!(forecast.source, "deterministic-test");
                assert_eq!(role, Role::SiteManager);
                assert_eq!(task.id, request.task);
                assert_eq!(received_options, options);
                calls.borrow_mut().push(period);
                stub_report(forecast, role, task, period, received_options)
            },
        )
        .expect("reschedule");
        let periods = calls.borrow();
        assert_eq!(periods.len(), 1);
        assert_eq!(periods[0].start.date(), target_day);
        assert_eq!(periods[0].start.time(), original.start.time());
        assert_eq!(periods[0].end.time(), original.end.time());
        assert_eq!(
            periods[0].end - periods[0].start,
            original.end - original.start
        );
        assert!(result.feasible);
        assert!(
            result
                .summary_facts
                .iter()
                .any(|fact| fact.contains(&target_day.to_string()))
        );
    }
}

#[test]
fn reschedule_reports_no_go_from_stub() {
    let mut request = intent(WhatIfIntentKind::Reschedule);
    request.target_day = Some(day());
    let result = solve_stub(&request, report(Action::NoGo, RiskLevel::High), None);
    assert!(!result.feasible);
    assert!(
        result
            .summary_facts
            .iter()
            .any(|fact| fact.contains("NONE"))
    );
}

#[test]
fn earliest_window_sorts_candidates_instead_of_using_recommendation() {
    let mut primary = report(Action::Go, RiskLevel::Low);
    primary.recommended_window = Some(window(at(14), at(18)));
    primary.all_windows_in_horizon = vec![
        window(at(14), at(18)),
        window(at(6), at(10)),
        window(at(10), at(13)),
    ];
    let result = solve_stub(&intent(WhatIfIntentKind::EarliestWindow), primary, None);
    assert!(result.feasible);
    assert!(result.summary_facts[0].contains("2026-12-04 06:00"));
    let result = solve_stub(
        &intent(WhatIfIntentKind::EarliestWindow),
        report(Action::NoGo, RiskLevel::High),
        None,
    );
    assert!(!result.feasible);
    assert!(result.summary_facts[0].contains("NONE"));
}

fn chain_request() -> ParsedIntent {
    let mut request = intent(WhatIfIntentKind::ChainTasks);
    request.second_task = Some(TaskId::TowerNacelleInspection);
    request
}

fn chain_reports(
    primary_windows: Vec<TimeWindow>,
    secondary_windows: Vec<TimeWindow>,
) -> (AssessmentReport, AssessmentReport) {
    let mut primary = report(Action::Go, RiskLevel::Low);
    primary.all_windows_in_horizon = primary_windows;
    let mut secondary = primary.clone();
    secondary.task = TaskId::TowerNacelleInspection;
    secondary.all_windows_in_horizon = secondary_windows;
    (primary, secondary)
}

#[test]
fn chain_allocates_minimum_durations_inside_overlapping_windows() {
    let (primary, secondary) =
        chain_reports(vec![window(at(8), at(16))], vec![window(at(8), at(16))]);
    let result = solve_stub(&chain_request(), primary, Some(secondary));
    assert!(result.feasible);
    let (first, second) = result.chained_windows.expect("scheduled pair");
    assert_eq!((first.start, first.end, first.hours), (at(8), at(11), 3));
    assert_eq!(
        (second.start, second.end, second.hours),
        (at(11), at(13), 2)
    );
    assert!(result.secondary_report.is_some());
}

#[test]
fn chain_can_schedule_secondary_before_primary() {
    let (primary, secondary) =
        chain_reports(vec![window(at(10), at(14))], vec![window(at(8), at(10))]);
    let result = solve_stub(&chain_request(), primary, Some(secondary));
    assert!(result.feasible);
    let (first, second) = result.chained_windows.expect("reverse order");
    assert_eq!((first.start, first.end), (at(10), at(13)));
    assert_eq!((second.start, second.end), (at(8), at(10)));
    assert!(second.end <= first.start);
}

#[test]
fn chain_rejects_overlaps_short_windows_and_other_days() {
    for (primary_windows, secondary_windows) in [
        (vec![window(at(8), at(12))], vec![window(at(8), at(12))]),
        (vec![window(at(8), at(10))], vec![window(at(12), at(16))]),
        (vec![], vec![window(at(12), at(16))]),
        (
            vec![window(
                at(8) + Duration::days(1),
                at(16) + Duration::days(1),
            )],
            vec![window(at(8), at(16))],
        ),
        (
            vec![window(at(22), at(2) + Duration::days(1))],
            vec![window(at(8), at(12))],
        ),
    ] {
        let (primary, secondary) = chain_reports(primary_windows, secondary_windows);
        let result = solve_stub(&chain_request(), primary, Some(secondary));
        assert!(!result.feasible);
        assert!(result.chained_windows.is_none());
    }
}

#[test]
fn chain_searches_all_pairs_and_clips_windows_to_target_day() {
    let (primary, secondary) = chain_reports(
        vec![
            window(at(21), at(23)),
            window(at(0) - Duration::hours(4), at(6)),
        ],
        vec![
            window(at(8) + Duration::days(1), at(12) + Duration::days(1)),
            window(at(3), at(6)),
        ],
    );
    let result = solve_stub(&chain_request(), primary, Some(secondary));
    let (first, second) = result.chained_windows.expect("pair after day clipping");
    assert_eq!((first.start, first.end), (at(0), at(3)));
    assert_eq!((second.start, second.end), (at(3), at(5)));
}

#[test]
fn chain_passes_target_day_to_both_evaluations_and_keeps_warnings() {
    for target in [None, day().succ_opt()] {
        let mut request = chain_request();
        request.target_day = target;
        let calls = RefCell::new(Vec::new());
        let result = solve_with(
            &request,
            &forecast(),
            Role::SiteTechnician,
            &tasks(),
            planned(),
            EvalOptions::new(0),
            |forecast, role, task, period, options| {
                calls.borrow_mut().push((task.id.clone(), period));
                let mut report = stub_report(forecast, role, task, period, options);
                report.all_windows_in_horizon[0].has_warn = true;
                report.all_windows_in_horizon[0].warn_metrics = vec![MetricKind::WindSpeedMs];
                report
            },
        )
        .expect("chain");
        let calls = calls.borrow();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, request.task);
        assert_eq!(calls[1].0, request.second_task.expect("second task"));
        for (_, period) in calls.iter() {
            assert_eq!(period.start.date(), target.unwrap_or(day()));
            assert_eq!(period.start.time(), planned().start.time());
        }
        let (first, second) = result.chained_windows.expect("chain windows");
        assert!(first.has_warn && second.has_warn);
        assert_eq!(first.warn_metrics, [MetricKind::WindSpeedMs]);
    }
}

#[test]
fn chain_site_access_requires_the_entire_planned_duration() {
    let mut request = chain_request();
    request.task = TaskId::SiteAccess;
    let (mut primary, secondary) =
        chain_reports(vec![window(at(8), at(16))], vec![window(at(14), at(18))]);
    primary.task = TaskId::SiteAccess;
    let result = solve_stub(&request, primary, Some(secondary));
    let (first, second) = result.chained_windows.expect("full-period site access");
    assert_eq!(first.end - first.start, Duration::hours(8));
    assert_eq!((second.start, second.end), (at(16), at(18)));
}

#[test]
fn solver_rejects_unknown_specs_missing_fields_and_mismatched_sites() {
    let evaluate = |_: &ForecastSeries,
                    _: Role,
                    _: &TaskSpec,
                    _: PlannedPeriod,
                    _: EvalOptions|
     -> AssessmentReport { panic!("invalid requests must not reach evaluator") };
    let mut unknown_site = intent(WhatIfIntentKind::Explain);
    unknown_site.site = "other-site".into();
    let mut unknown_second = chain_request();
    unknown_second.second_task = Some(TaskId::CraneOperation);
    let mut only_primary = tasks();
    only_primary
        .tasks
        .retain(|task| task.id == TaskId::BladeDelaminationRepair);
    for (request, config) in [
        (intent(WhatIfIntentKind::Reschedule), tasks()),
        (intent(WhatIfIntentKind::ChainTasks), tasks()),
        (unknown_site, tasks()),
        (
            intent(WhatIfIntentKind::Explain),
            TasksConfig { tasks: vec![] },
        ),
        (unknown_second, only_primary),
    ] {
        assert!(
            solve_with(
                &request,
                &forecast(),
                Role::SiteTechnician,
                &config,
                planned(),
                EvalOptions::new(0),
                evaluate
            )
            .is_err()
        );
    }
}

#[test]
fn alert_severity_follows_action_and_risk() {
    for (action, risk, severity) in [
        (Action::Go, RiskLevel::Low, None),
        (Action::Go, RiskLevel::Caution, Some(AlertSeverity::Warning)),
        (Action::Delay, RiskLevel::Low, Some(AlertSeverity::Info)),
        (
            Action::Delay,
            RiskLevel::Caution,
            Some(AlertSeverity::Warning),
        ),
        (Action::NoGo, RiskLevel::Low, Some(AlertSeverity::Critical)),
        (Action::Go, RiskLevel::High, Some(AlertSeverity::Critical)),
    ] {
        let timeline = generate_alert_timeline(&report(action, risk));
        assert_eq!(timeline.first().map(|alert| alert.severity), severity);
        if let Some(alert) = timeline.first() {
            assert_eq!(alert.channel, AlertChannel::InApp);
            assert_eq!(alert.trigger_epoch_ms, epoch(at(8)));
            assert_eq!(alert.trigger_at, at(8));
        }
    }
}

#[test]
fn offline_alerts_warn_an_hour_before_each_new_hazard_onset() {
    let mut report = report(Action::Go, RiskLevel::Low);
    report.hourly = vec![
        evaluated_hour(8, false, 0.0),
        evaluated_hour(9, false, 0.0),
        evaluated_hour(10, true, 0.0),
        evaluated_hour(11, false, 0.0),
        evaluated_hour(12, false, 0.0),
        evaluated_hour(13, true, 0.0),
        evaluated_hour(14, false, 0.0),
    ];
    let timeline = generate_alert_timeline(&report);
    assert_eq!(
        timeline
            .iter()
            .map(|alert| alert.trigger_at)
            .collect::<Vec<_>>(),
        [at(8), at(10), at(13)]
    );
    assert_eq!(
        timeline
            .iter()
            .map(|alert| alert.trigger_epoch_ms)
            .collect::<Vec<_>>(),
        [epoch(at(8)), epoch(at(10)), epoch(at(13))]
    );
    assert!(
        timeline
            .iter()
            .all(|alert| alert.channel == AlertChannel::PreArmedOffline
                && alert.severity == AlertSeverity::Critical)
    );
    assert_eq!(timeline[1].hazards, [MetricKind::WindGustMs]);
}

#[test]
fn lightning_spikes_alert_even_during_existing_unsuitable_run() {
    let mut report = report(Action::Go, RiskLevel::Low);
    report.hourly = vec![
        evaluated_hour(8, false, 0.0),
        evaluated_hour(9, false, 5.0),
        evaluated_hour(10, false, 5.0),
        evaluated_hour(11, false, 20.0),
        evaluated_hour(12, false, 0.0),
        evaluated_hour(13, false, 5.0),
    ];
    let timeline = generate_alert_timeline(&report);
    assert_eq!(timeline.len(), 3);
    assert_eq!(
        timeline
            .iter()
            .map(|alert| alert.trigger_at)
            .collect::<Vec<_>>(),
        [at(8), at(10), at(12)]
    );
    assert!(
        timeline[0]
            .hazards
            .contains(&MetricKind::LightningProbabilityPct)
    );
    assert!(timeline[0].hazards.contains(&MetricKind::WindGustMs));
}

#[test]
fn same_timestamp_alerts_merge_keeping_most_severe_headline_and_all_causes() {
    let ts = at(13) + Duration::minutes(45);
    let ts_epoch = epoch(ts);
    let warning = hackstem_core::ScheduledAlert {
        id: "warn".into(),
        trigger_at: ts,
        trigger_epoch_ms: ts_epoch,
        role: Role::SiteTechnician,
        task: TaskId::BladeDelaminationRepair,
        site_id: "hardegsen".into(),
        severity: AlertSeverity::Warning,
        channel: AlertChannel::InApp,
        headline: "Wind approaching warning level".into(),
        detail: "Wind reaches 9.4 m/s.".into(),
        hazards: vec![MetricKind::WindSpeedMs],
        based_on_cache_age_hours: 0.0,
        based_on_stale_cache: false,
    };
    let gusts = hackstem_core::ScheduledAlert {
        id: "gusts".into(),
        trigger_at: ts,
        trigger_epoch_ms: ts_epoch,
        role: Role::SiteTechnician,
        task: TaskId::BladeDelaminationRepair,
        site_id: "hardegsen".into(),
        severity: AlertSeverity::Critical,
        channel: AlertChannel::PreArmedOffline,
        headline: "Stop work — gusts over limit".into(),
        detail: "Gusts reach 14.8 m/s at 14:00.".into(),
        hazards: vec![MetricKind::WindGustMs],
        based_on_cache_age_hours: 0.0,
        based_on_stale_cache: false,
    };
    let lightning = hackstem_core::ScheduledAlert {
        id: "lightning".into(),
        trigger_at: ts,
        trigger_epoch_ms: ts_epoch,
        role: Role::SiteTechnician,
        task: TaskId::BladeDelaminationRepair,
        site_id: "hardegsen".into(),
        severity: AlertSeverity::Critical,
        channel: AlertChannel::PreArmedOffline,
        headline: "Stop work — lightning risk".into(),
        detail: "Thunderstorm likely from 14:00.".into(),
        hazards: vec![MetricKind::LightningProbabilityPct],
        based_on_cache_age_hours: 0.0,
        based_on_stale_cache: false,
    };

    let merged = merge_alerts_by_timestamp(vec![warning, gusts, lightning]);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].severity, AlertSeverity::Critical);
    assert_eq!(merged[0].channel, AlertChannel::PreArmedOffline);
    assert_eq!(merged[0].headline, "Stop work — lightning risk");
    assert!(merged[0].detail.contains("Thunderstorm likely from 14:00."));
    assert!(merged[0].detail.contains("Gusts reach 14.8 m/s at 14:00."));
    assert!(merged[0].detail.contains("Wind reaches 9.4 m/s."));
    assert_eq!(
        merged[0].hazards,
        vec![
            MetricKind::LightningProbabilityPct,
            MetricKind::WindGustMs,
            MetricKind::WindSpeedMs,
        ]
    );

    let mut rep = report(Action::Go, RiskLevel::Caution);
    rep.primary_hazards = vec![MetricKind::WindSpeedMs];
    let sms = format_merged_alerts_sms(&rep, &merged);
    assert!(sms.chars().count() <= SMS_MAX_CHARS);
    assert!(sms.contains("Risk: Lightning,Gusts+1"));
}

#[test]
fn what_if_respects_working_hours_across_reschedule_earliest_and_chain() {
    let start = NaiveDate::from_ymd_opt(2026, 12, 3)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap();
    let hours: Vec<_> = (0..48)
        .map(|offset| {
            let local_time = start + Duration::hours(offset);
            let day1_daytime = (6..20).contains(&offset);
            hackstem_core::HourlyWeather {
                local_time,
                epoch_ms: epoch(local_time),
                wind_speed_ms: if day1_daytime { 16.0 } else { 5.0 },
                wind_gust_ms: if day1_daytime { 20.0 } else { 7.0 },
                lightning_probability_pct: 0.0,
                lightning_is_estimated: false,
                precipitation_mm_h: 0.0,
                temperature_2m_c: 10.0,
                relative_humidity_pct: 70.0,
                visibility_m: Some(12000.0),
                snowfall_cm_h: Some(0.0),
                weather_code: Some(0),
                cape_j_kg: Some(0.0),
                lpi_j_kg: Some(0.0),
                extra: std::collections::BTreeMap::new(),
                missing_fields: Vec::new(),
            }
        })
        .collect();
    let forecast = ForecastSeries {
        site: load_embedded_sites_config()
            .unwrap()
            .find("hardegsen")
            .unwrap()
            .clone(),
        source: "test".into(),
        fetched_at_epoch_ms: epoch(start),
        hours,
    };
    let mut tasks = load_embedded_tasks_config().unwrap();
    tasks
        .tasks
        .iter_mut()
        .find(|t| t.id == TaskId::TowerNacelleInspection)
        .unwrap()
        .working_hours = Some(WorkingHours::new(10, 16));
    let planned = PlannedPeriod {
        start: start + Duration::hours(8),
        end: start + Duration::hours(16),
    };
    let options = EvalOptions::new(epoch(start));

    let earliest = solve(
        &ParsedIntent {
            intent: WhatIfIntentKind::EarliestWindow,
            task: TaskId::BladeDelaminationRepair,
            site: "hardegsen".into(),
            target_day: None,
            second_task: None,
        },
        &forecast,
        Role::SiteManager,
        &tasks,
        planned,
        options,
    )
    .expect("earliest solve");
    let first_win = &earliest.primary_report.all_windows_in_horizon[0];
    assert_eq!(first_win.start.hour(), 6);
    assert_eq!(
        first_win.start.date(),
        NaiveDate::from_ymd_opt(2026, 12, 4).unwrap()
    );
    assert_eq!(first_win.end.hour(), 20);

    let chained = solve(
        &ParsedIntent {
            intent: WhatIfIntentKind::ChainTasks,
            task: TaskId::BladeDelaminationRepair,
            site: "hardegsen".into(),
            target_day: Some(NaiveDate::from_ymd_opt(2026, 12, 4).unwrap()),
            second_task: Some(TaskId::TowerNacelleInspection),
        },
        &forecast,
        Role::SiteManager,
        &tasks,
        planned,
        options,
    )
    .expect("chain solve");
    let (primary_win, secondary_win) = chained.chained_windows.expect("chained pair");
    assert!(primary_win.start.hour() >= 6 && primary_win.end.hour() <= 20);
    assert!(secondary_win.start.hour() >= 10 && secondary_win.end.hour() <= 16);
}

#[test]
fn timeline_is_deterministic_deduplicated_and_uses_forecast_epochs() {
    let mut report = report(Action::Delay, RiskLevel::Caution);
    report.hourly = vec![
        evaluated_hour(12, false, 5.0),
        evaluated_hour(8, true, 0.0),
        evaluated_hour(12, false, 5.0),
    ];
    report.cache_age_hours = 7.5;
    let timeline = generate_alert_timeline(&report);
    assert_eq!(timeline, generate_alert_timeline(&report));
    assert_eq!(timeline.len(), 2);
    assert_eq!(
        timeline
            .iter()
            .map(|alert| &alert.id)
            .collect::<HashSet<_>>()
            .len(),
        timeline.len()
    );
    assert!(
        timeline
            .windows(2)
            .all(|pair| pair[0].trigger_epoch_ms <= pair[1].trigger_epoch_ms)
    );
    assert_eq!(timeline[1].trigger_epoch_ms, epoch(at(11)));
    assert!(
        timeline
            .iter()
            .all(|alert| alert.based_on_cache_age_hours == 7.5 && alert.site_id == "hardegsen")
    );
    report.planned.start = at(14);
    report.planned.end = at(16);
    assert_eq!(
        generate_alert_timeline(&report)[0].trigger_epoch_ms,
        epoch(at(8))
    );
    report.hourly.clear();
    assert!(generate_alert_timeline(&report).is_empty());
}

#[test]
fn immediate_alert_uses_first_evaluated_hour_in_planned_period() {
    let mut report = report(Action::Go, RiskLevel::Caution);
    report.hourly = (6..18)
        .map(|hour| evaluated_hour(hour, true, 0.0))
        .collect();
    let timeline = generate_alert_timeline(&report);
    assert_eq!(timeline[0].trigger_at, at(8));
    assert_eq!(timeline[0].trigger_epoch_ms, epoch(at(8)));
}

#[test]
fn due_alerts_use_exclusive_lower_inclusive_upper_bound_and_offline_channel() {
    let mut report = report(Action::Delay, RiskLevel::Caution);
    report.hourly = vec![
        evaluated_hour(8, false, 0.0),
        evaluated_hour(9, true, 0.0),
        evaluated_hour(10, false, 0.0),
        evaluated_hour(11, true, 0.0),
        evaluated_hour(12, false, 0.0),
    ];
    let timeline = generate_alert_timeline(&report);
    let due = due_pre_armed_alerts(&timeline, epoch(at(8)), epoch(at(11)));
    assert_eq!(
        due.iter().map(|alert| alert.trigger_at).collect::<Vec<_>>(),
        [at(9), at(11)]
    );
    assert!(
        due.iter()
            .all(|alert| alert.channel == AlertChannel::PreArmedOffline)
    );
    assert!(due_pre_armed_alerts(&timeline, epoch(at(11)), epoch(at(11))).is_empty());
    assert!(due_pre_armed_alerts(&timeline, epoch(at(12)), epoch(at(8))).is_empty());
    assert_eq!(
        due_pre_armed_alerts(&timeline, epoch(at(8)) - 1, epoch(at(8))).len(),
        1
    );
}

#[test]
fn sms_always_fits_all_tasks_and_preserves_mandatory_fields() {
    for task in TaskId::ALL {
        for name in [
            "Hardegsen".to_owned(),
            "Árbol München 北海 🚧".repeat(500),
            "X".repeat(10_000),
        ] {
            for (action, action_label, risk, risk_label) in [
                (Action::Go, "GO", RiskLevel::Low, "LOW"),
                (Action::Go, "GO", RiskLevel::Caution, "CAUTION"),
                (Action::Delay, "DELAY", RiskLevel::Caution, "CAUTION"),
                (Action::NoGo, "NO-GO", RiskLevel::High, "HIGH"),
            ] {
                let mut report = report(action, risk);
                report.task = task.clone();
                report.site.name = name.clone();
                report.primary_hazards = vec![
                    MetricKind::LightningProbabilityPct,
                    MetricKind::VisibilityMinM,
                    MetricKind::WindGustMs,
                ];
                report.is_stale = true;
                report.cache_age_hours = 7.0;
                if action != Action::NoGo {
                    report.recommended_window = Some(window(at(22), at(3) + Duration::days(1)));
                }
                let sms = format_sms_alert(&report);
                assert!(
                    sms.chars().count() <= SMS_MAX_CHARS,
                    "{} chars: {sms}",
                    sms.chars().count()
                );
                assert!(sms.is_ascii());
                assert!(sms.starts_with("[SAFE-ALERT] "));
                assert!(sms.contains(task.short_label()));
                assert!(sms.contains(action_label) && sms.contains(risk_label));
                assert!(sms.contains("Safe ") && sms.contains("Risk: Lightning"));
                assert!(sms.contains("Stale 7h"));
                assert!(!sms.contains("\n"));
                if action == Action::NoGo {
                    assert!(sms.contains("Safe NONE"));
                } else {
                    assert!(sms.contains("12-04 22:00-12-05 03:00"));
                }
                if name == "Hardegsen" {
                    assert!(sms.contains("Hardegsen"));
                }
            }
        }
    }
}

#[test]
fn sms_handles_missing_hazards_empty_name_and_extreme_cache_ages() {
    let mut report = report(Action::NoGo, RiskLevel::High);
    report.site.name.clear();
    report.is_stale = true;
    for age in [f64::MAX, f64::INFINITY, f64::NAN, -10.0] {
        report.cache_age_hours = age;
        let sms = format_sms_alert(&report);
        assert!(sms.is_ascii() && sms.chars().count() <= 160);
        assert!(sms.contains("hardegsen") && sms.contains("Risk: NONE"));
    }
}

fn assert_complete(output: &AdvisorOutput) {
    for field in [
        &output.headline,
        &output.what,
        &output.why,
        &output.who,
        &output.action_text,
    ] {
        assert!(!field.trim().is_empty());
        assert!(!field.contains("TODO") && !field.contains("implemented by"));
    }
    assert_eq!(output.source_label, "Offline Deterministic");
}

#[test]
fn advisor_localizes_all_actions_and_roles() {
    for (locale, go, caution, delay, no_go, manager, technician) in [
        (
            LocaleCode::En,
            "Work can proceed",
            "Proceed with caution",
            "Reschedule the work",
            "Do not start work",
            "Site Manager",
            "Site Technician",
        ),
        (
            LocaleCode::De,
            "Arbeit kann beginnen",
            "Mit Vorsicht arbeiten",
            "Arbeit verschieben",
            "Arbeit nicht beginnen",
            "Standortleitung",
            "Servicetechnik",
        ),
        (
            LocaleCode::Es,
            "Se puede trabajar",
            "Trabajar con precaución",
            "Reprogramar el trabajo",
            "No iniciar el trabajo",
            "Responsable del emplazamiento",
            "Técnico de campo",
        ),
    ] {
        for (action, risk, headline) in [
            (Action::Go, RiskLevel::Low, go),
            (Action::Go, RiskLevel::Caution, caution),
            (Action::Delay, RiskLevel::Caution, delay),
            (Action::NoGo, RiskLevel::High, no_go),
        ] {
            let mut report = report(action, risk);
            for (role, role_text) in [
                (Role::SiteManager, manager),
                (Role::SiteTechnician, technician),
            ] {
                report.role = role;
                let output = explain_assessment(&report, locale);
                assert_complete(&output);
                assert_eq!(output.headline, headline);
                assert!(output.who.contains(role_text));
                assert!(output.what.contains("Hardegsen"));
            }
        }
    }
}

#[test]
fn advisor_explains_each_caution_hazards_and_estimated_lightning() {
    let mut report = report(Action::Go, RiskLevel::Caution);
    report.primary_hazards = vec![MetricKind::LightningProbabilityPct, MetricKind::WindGustMs];
    report.caution_reasons = vec![
        CautionReason::DelayedOrSubWindow,
        CautionReason::WarningMargin {
            metrics: vec![MetricKind::RelativeHumidityPct],
        },
        CautionReason::PostWindowHazard {
            hazard_at: at(18),
            metrics: vec![MetricKind::LightningProbabilityPct],
        },
        CautionReason::StaleCache { age_hours: 7.0 },
    ];
    report.is_stale = true;
    report.uses_estimated_lightning = true;
    report.expected_improvement_at = Some(at(19));
    for (locale, hazard, margin, stale, estimate, post) in [
        (
            LocaleCode::En,
            "lightning",
            "humidity",
            "stale",
            "estimated",
            "after the window",
        ),
        (
            LocaleCode::De,
            "Blitzgefahr",
            "Luftfeuchtigkeit",
            "veraltet",
            "geschätzt",
            "nach dem Zeitfenster",
        ),
        (
            LocaleCode::Es,
            "rayos",
            "humedad",
            "desactualizado",
            "estimado",
            "después de la ventana",
        ),
    ] {
        let output = explain_assessment(&report, locale);
        assert_complete(&output);
        for expected in [hazard, margin, stale, estimate, post, "7.0", "18:00"] {
            assert!(
                output.why.contains(expected),
                "missing {expected}: {}",
                output.why
            );
        }
        assert_eq!(output.why.matches(stale).count(), 1);
        assert!(output.when_improves.expect("improvement").contains("19:00"));
    }
    report.caution_reasons.clear();
    assert!(
        explain_assessment(&report, LocaleCode::En)
            .why
            .contains("stale")
    );
}

#[test]
fn advisor_translates_every_task_and_hazard() {
    for task in TaskId::ALL {
        let mut report = report(Action::NoGo, RiskLevel::High);
        report.task = task;
        report.primary_hazards = vec![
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
        let english = explain_assessment(&report, LocaleCode::En);
        for locale in [LocaleCode::De, LocaleCode::Es] {
            let localized = explain_assessment(&report, locale);
            assert_complete(&localized);
            assert_ne!(localized.what, english.what);
            assert_ne!(localized.why, english.why);
        }
    }
}

#[test]
fn advisor_what_if_outputs_all_intents_and_both_chain_outcomes_in_each_locale() {
    let mut requests = vec![
        intent(WhatIfIntentKind::Explain),
        intent(WhatIfIntentKind::EarliestWindow),
    ];
    let mut reschedule = intent(WhatIfIntentKind::Reschedule);
    reschedule.target_day = Some(day());
    requests.push(reschedule);
    requests.push(chain_request());
    for request in requests {
        for feasible in [true, false] {
            let primary = if feasible {
                report(Action::Go, RiskLevel::Low)
            } else {
                report(Action::NoGo, RiskLevel::High)
            };
            let mut secondary = primary.clone();
            secondary.task = TaskId::TowerNacelleInspection;
            let result = solve_stub(&request, primary, Some(secondary));
            for locale in [LocaleCode::En, LocaleCode::De, LocaleCode::Es] {
                let output = explain_what_if(&result, locale);
                assert_complete(&output);
                if request.intent == WhatIfIntentKind::ChainTasks {
                    if feasible {
                        assert!(output.what.contains("08:00") && output.what.contains("11:00"));
                    } else {
                        assert!(output.when_improves.is_none());
                    }
                }
                if request.intent == WhatIfIntentKind::EarliestWindow && feasible {
                    assert!(
                        output
                            .when_improves
                            .expect("earliest improvement")
                            .contains("08:00")
                    );
                }
            }
        }
    }
}

#[test]
fn what_if_advisor_uses_earliest_window_and_secondary_cautions() {
    let mut primary = report(Action::Go, RiskLevel::Low);
    primary.recommended_window = Some(window(at(14), at(18)));
    primary.all_windows_in_horizon = vec![window(at(14), at(18)), window(at(6), at(10))];
    let result = solve_stub(&intent(WhatIfIntentKind::EarliestWindow), primary, None);
    let output = explain_what_if(&result, LocaleCode::En);
    assert!(output.action_text.contains("06:00") && !output.action_text.contains("14:00"));
    let (primary, mut secondary) =
        chain_reports(vec![window(at(10), at(14))], vec![window(at(8), at(10))]);
    secondary.is_stale = true;
    secondary.cache_age_hours = 9.0;
    secondary.primary_hazards = vec![MetricKind::WindSpeedMs];
    let result = solve_stub(&chain_request(), primary, Some(secondary));
    let output = explain_what_if(&result, LocaleCode::En);
    assert!(output.why.contains("strong wind") && output.why.contains("9.0"));
    assert!(
        output
            .when_improves
            .expect("earliest chained start")
            .contains("08:00")
    );
}
