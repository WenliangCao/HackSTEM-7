use chrono::{Duration, NaiveDate, NaiveDateTime};

use crate::config::TasksConfig;
use crate::model::{
    Action, AssessmentReport, EvalOptions, ForecastSeries, ParsedIntent, PlannedPeriod, Role,
    TaskSpec, TimeWindow, WhatIfIntentKind, WhatIfResult,
};

/// Deterministic what-if solver parameterized by an evaluator function so tests can run in isolation.
pub fn solve_with<F>(
    intent: &ParsedIntent,
    forecast: &ForecastSeries,
    role: Role,
    tasks: &TasksConfig,
    default_planned: PlannedPeriod,
    options: EvalOptions,
    eval_fn: F,
) -> Result<WhatIfResult, String>
where
    F: Fn(&ForecastSeries, Role, &TaskSpec, PlannedPeriod, EvalOptions) -> AssessmentReport,
{
    if intent.site != forecast.site.id {
        return Err(format!("forecast does not cover site {}", intent.site));
    }
    if default_planned.end <= default_planned.start {
        return Err("planned period must have positive duration".into());
    }
    let task = tasks
        .find(&intent.task)
        .ok_or_else(|| format!("unknown task: {}", intent.task.slug()))?;
    let planned = match intent.intent {
        WhatIfIntentKind::Reschedule => shift_period(
            default_planned,
            intent.target_day.ok_or("missing target_day")?,
        )?,
        WhatIfIntentKind::ChainTasks => shift_period(
            default_planned,
            intent.target_day.unwrap_or(default_planned.start.date()),
        )?,
        _ => default_planned,
    };
    let second_task = if intent.intent == WhatIfIntentKind::ChainTasks {
        let id = intent.second_task.as_ref().ok_or("missing second_task")?;
        Some(
            tasks
                .find(id)
                .ok_or_else(|| format!("unknown task: {}", id.slug()))?,
        )
    } else {
        None
    };
    let primary_report = eval_fn(forecast, role, task, planned, options);
    let mut result = WhatIfResult {
        intent: intent.clone(),
        feasible: primary_report.action != Action::NoGo,
        primary_report,
        secondary_report: None,
        chained_windows: None,
        summary_facts: Vec::new(),
    };
    match intent.intent {
        WhatIfIntentKind::Explain | WhatIfIntentKind::Reschedule => {
            result.summary_facts.push(format!(
                "{}: {:?} ({:?})",
                task.id.short_label(),
                result.primary_report.action,
                result.primary_report.risk_level
            ));
            if intent.intent == WhatIfIntentKind::Reschedule {
                result.summary_facts.push(format!(
                    "Requested period: {} to {}",
                    planned.start, planned.end
                ));
            }
            result.summary_facts.push(window_fact(
                "Recommended window",
                result.primary_report.recommended_window.as_ref(),
            ));
        }
        WhatIfIntentKind::EarliestWindow => {
            let earliest = result
                .primary_report
                .all_windows_in_horizon
                .iter()
                .min_by_key(|window| (window.start, window.end));
            result.feasible = earliest.is_some();
            result
                .summary_facts
                .push(window_fact("Earliest window", earliest));
        }
        WhatIfIntentKind::ChainTasks => {
            if let Some(second_task) = second_task {
                let secondary_report = eval_fn(forecast, role, second_task, planned, options);
                let day_start = planned.start.date().and_time(chrono::NaiveTime::MIN);
                let day_end = day_start
                    .checked_add_signed(Duration::days(1))
                    .ok_or("target day is out of range")?;
                let primary_duration = task_duration(task, planned)?;
                let secondary_duration = task_duration(second_task, planned)?;
                for primary in &result.primary_report.all_windows_in_horizon {
                    for secondary in &secondary_report.all_windows_in_horizon {
                        let pair = fit_order(
                            primary,
                            secondary,
                            primary_duration,
                            secondary_duration,
                            day_start,
                            day_end,
                        )
                        .or_else(|| {
                            fit_order(
                                secondary,
                                primary,
                                secondary_duration,
                                primary_duration,
                                day_start,
                                day_end,
                            )
                            .map(|(second, first)| (first, second))
                        });
                        if let Some(pair) = pair {
                            let key = |(first, second): &(TimeWindow, TimeWindow)| {
                                (first.start.min(second.start), first.end.max(second.end))
                            };
                            if result
                                .chained_windows
                                .as_ref()
                                .is_none_or(|current| key(&pair) < key(current))
                            {
                                result.chained_windows = Some(pair);
                            }
                        }
                    }
                }
                result.feasible = result.chained_windows.is_some();
                if let Some((primary, secondary)) = &result.chained_windows {
                    result
                        .summary_facts
                        .push(window_fact(task.id.short_label(), Some(primary)));
                    result
                        .summary_facts
                        .push(window_fact(second_task.id.short_label(), Some(secondary)));
                } else {
                    result.summary_facts.push(format!(
                        "No non-overlapping windows for both tasks on {}",
                        planned.start.date()
                    ));
                }
                result.secondary_report = Some(secondary_report);
            }
        }
    }
    Ok(result)
}

fn shift_period(planned: PlannedPeriod, day: NaiveDate) -> Result<PlannedPeriod, String> {
    let start = day.and_time(planned.start.time());
    let end = start
        .checked_add_signed(planned.end - planned.start)
        .ok_or("rescheduled period is out of range")?;
    Ok(PlannedPeriod { start, end })
}

fn task_duration(task: &TaskSpec, planned: PlannedPeriod) -> Result<Duration, String> {
    let duration = match task.min_consecutive_hours {
        Some(hours) => i64::try_from(hours).ok().and_then(Duration::try_hours),
        None => Some(planned.end - planned.start),
    }
    .filter(|duration| *duration > Duration::zero());
    duration.ok_or_else(|| format!("invalid duration for {}", task.id.slug()))
}

fn fit_order(
    first: &TimeWindow,
    second: &TimeWindow,
    first_duration: Duration,
    second_duration: Duration,
    day_start: NaiveDateTime,
    day_end: NaiveDateTime,
) -> Option<(TimeWindow, TimeWindow)> {
    let first_start = first.start.max(day_start);
    let first_end = first_start.checked_add_signed(first_duration)?;
    if first_end > first.end.min(day_end) {
        return None;
    }
    let second_start = second.start.max(first_end).max(day_start);
    let second_end = second_start.checked_add_signed(second_duration)?;
    if second_end > second.end.min(day_end) {
        return None;
    }
    let fitted = |window: &TimeWindow, start, end: NaiveDateTime| TimeWindow {
        start,
        end,
        hours: usize::try_from((end - start).num_hours()).unwrap_or(0),
        has_warn: window.has_warn,
        warn_metrics: window.warn_metrics.clone(),
    };
    Some((
        fitted(first, first_start, first_end),
        fitted(second, second_start, second_end),
    ))
}

fn window_fact(label: &str, window: Option<&TimeWindow>) -> String {
    match window {
        Some(window) => format!(
            "{label}: {} to {} ({} h)",
            window.start, window.end, window.hours
        ),
        None => format!("{label}: NONE"),
    }
}

/// Convenience wrapper using `crate::evaluator::evaluate`.
pub fn solve(
    intent: &ParsedIntent,
    forecast: &ForecastSeries,
    role: Role,
    tasks: &TasksConfig,
    default_planned: PlannedPeriod,
    options: EvalOptions,
) -> Result<WhatIfResult, String> {
    solve_with(
        intent,
        forecast,
        role,
        tasks,
        default_planned,
        options,
        crate::evaluator::evaluate,
    )
}
