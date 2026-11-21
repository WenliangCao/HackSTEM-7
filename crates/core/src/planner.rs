//! Deterministic weekly multi-task crew scheduler.

use std::cmp::Ordering;

use chrono::{Duration, NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};

use crate::config::TasksConfig;
use crate::evaluator::{effective_working_hours, evaluate_hour};
use crate::model::{
    EvalOptions, ForecastSeries, MetricKind, Priority, TaskId, TaskSpec, TimeWindow,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledTaskSlot {
    pub task_id: TaskId,
    pub task_name: String,
    pub priority: Priority,
    pub date: NaiveDate,
    pub window: TimeWindow,
    /// Crew members are numbered from one.
    pub crew_index: usize,
    pub has_warn: bool,
    pub warn_metrics: Vec<MetricKind>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnscheduledTask {
    pub task_id: TaskId,
    pub task_name: String,
    pub priority: Priority,
    pub reason: String,
    pub blocking_hazards: Vec<MetricKind>,
    pub extra_hazards: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayPlanSummary {
    pub date: NaiveDate,
    pub slots: Vec<ScheduledTaskSlot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeeklyPlan {
    pub site_id: String,
    pub site_name: String,
    pub start_date: NaiveDate,
    pub days: usize,
    pub crew_size: usize,
    pub scheduled: Vec<ScheduledTaskSlot>,
    pub by_day: Vec<DayPlanSummary>,
    pub unscheduled: Vec<UnscheduledTask>,
}

/// Greedily allocates highest-priority, longest tasks to the earliest safe
/// non-overlapping intervals in the requested forecast horizon.
pub fn plan_week(
    forecast: &ForecastSeries,
    tasks: &[TaskSpec],
    crew_size: usize,
    start_date: NaiveDate,
    days: usize,
    options: EvalOptions,
) -> WeeklyPlan {
    let crew_size = crew_size.max(1);
    let days = days.clamp(1, 7);
    let mut ordered_tasks: Vec<_> = tasks.iter().collect();
    ordered_tasks.sort_by(|left, right| {
        priority_rank(left.priority)
            .cmp(&priority_rank(right.priority))
            .then_with(|| required_hours(right).cmp(&required_hours(left)))
            .then_with(|| left.id.slug().cmp(right.id.slug()))
    });

    let dates: Vec<_> = (0..days)
        .filter_map(|offset| start_date.checked_add_signed(Duration::days(offset as i64)))
        .collect();
    let mut by_day: Vec<_> = dates
        .iter()
        .map(|date| DayPlanSummary {
            date: *date,
            slots: Vec::new(),
        })
        .collect();
    let mut scheduled = Vec::new();
    let mut unscheduled = Vec::new();

    for task in ordered_tasks {
        let required = required_hours(task);
        let windows = qualifying_windows(forecast, task, &dates, required, options);
        let mut candidate: Option<(NaiveDateTime, bool, usize, TimeWindow)> = None;
        for (date, window) in &windows {
            let Some(duration) = i64::try_from(required).ok().and_then(Duration::try_hours) else {
                continue;
            };
            let Some(last_start) = window.end.checked_sub_signed(duration) else {
                continue;
            };
            let mut start = window.start;
            while start <= last_start {
                let end = match start.checked_add_signed(duration) {
                    Some(end) => end,
                    None => break,
                };
                for crew_index in 1..=crew_size {
                    let overlaps = by_day
                        .iter()
                        .find(|day| day.date == *date)
                        .into_iter()
                        .flat_map(|day| &day.slots)
                        .filter(|slot| slot.crew_index == crew_index)
                        .any(|slot| start < slot.window.end && slot.window.start < end);
                    if overlaps {
                        continue;
                    }
                    let fitted = TimeWindow {
                        start,
                        end,
                        hours: required,
                        has_warn: window.has_warn,
                        warn_metrics: window.warn_metrics.clone(),
                    };
                    let proposed = (start, window.has_warn, crew_index, fitted);
                    if candidate.as_ref().is_none_or(|current| {
                        (proposed.0, proposed.1, proposed.2) < (current.0, current.1, current.2)
                    }) {
                        candidate = Some(proposed);
                    }
                }
                start = match start.checked_add_signed(Duration::hours(1)) {
                    Some(next) => next,
                    None => break,
                };
            }
        }

        if let Some((_, _, crew_index, window)) = candidate {
            let slot = ScheduledTaskSlot {
                task_id: task.id.clone(),
                task_name: task.name.clone(),
                priority: task.priority,
                date: window.start.date(),
                has_warn: window.has_warn,
                warn_metrics: window.warn_metrics.clone(),
                window,
                crew_index,
            };
            if let Some(day) = by_day.iter_mut().find(|day| day.date == slot.date) {
                day.slots.push(slot.clone());
            }
            scheduled.push(slot);
        } else {
            let (blocking_hazards, extra_hazards, has_data_gaps) =
                blocking_conditions(forecast, task, &dates, options);
            let reason = if windows.is_empty() {
                let mut reason = if blocking_hazards.is_empty() && extra_hazards.is_empty() {
                    format!(
                        "No qualifying weather window in the {}-day forecast horizon.",
                        days
                    )
                } else {
                    let mut hazards: Vec<_> = blocking_hazards
                        .iter()
                        .map(|metric| format!("{metric:?}"))
                        .collect();
                    hazards.extend(extra_hazards.iter().cloned());
                    format!(
                        "No qualifying weather window in the {}-day forecast horizon; blocking hazards: {}.",
                        days,
                        hazards.join(", ")
                    )
                };
                if has_data_gaps {
                    reason.push_str(" Forecast data gaps also block scheduling.");
                }
                reason
            } else {
                format!(
                    "All suitable weather windows conflict with higher-priority tasks given {crew_size} crew(s)."
                )
            };
            unscheduled.push(UnscheduledTask {
                task_id: task.id.clone(),
                task_name: task.name.clone(),
                priority: task.priority,
                reason,
                blocking_hazards,
                extra_hazards,
            });
        }
    }

    scheduled.sort_by(slot_order);
    for day in &mut by_day {
        day.slots.sort_by(slot_order);
    }
    WeeklyPlan {
        site_id: forecast.site.id.clone(),
        site_name: forecast.site.name.clone(),
        start_date,
        days,
        crew_size,
        scheduled,
        by_day,
        unscheduled,
    }
}

fn required_hours(task: &TaskSpec) -> usize {
    task.min_consecutive_hours.unwrap_or(8).max(1)
}

fn priority_rank(priority: Priority) -> u8 {
    match priority {
        Priority::Critical => 0,
        Priority::High => 1,
        Priority::Medium => 2,
    }
}

fn slot_order(left: &ScheduledTaskSlot, right: &ScheduledTaskSlot) -> Ordering {
    (left.window.start, left.crew_index, left.task_id.slug()).cmp(&(
        right.window.start,
        right.crew_index,
        right.task_id.slug(),
    ))
}

fn qualifying_windows(
    forecast: &ForecastSeries,
    task: &TaskSpec,
    dates: &[NaiveDate],
    required_hours: usize,
    options: EvalOptions,
) -> Vec<(NaiveDate, TimeWindow)> {
    let working_hours = effective_working_hours(task, options);
    let mut windows = Vec::new();
    for date in dates {
        let evaluated: Vec<_> = forecast
            .hours
            .iter()
            .filter(|hour| hour.local_time.date() == *date)
            .map(|hour| evaluate_hour(hour, task))
            .collect();
        for window in crate::evaluator::find_windows_within(
            &evaluated,
            required_hours,
            working_hours,
        ) {
            windows.push((*date, window));
        }
    }
    windows.sort_by_key(|(_, window)| (window.start, window.has_warn));
    windows
}

fn blocking_conditions(
    forecast: &ForecastSeries,
    task: &TaskSpec,
    dates: &[NaiveDate],
    _options: EvalOptions,
) -> (Vec<MetricKind>, Vec<String>, bool) {
    let mut blocking_hazards = Vec::new();
    let mut extra_hazards = Vec::new();
    let mut has_data_gaps = false;
    for hour in forecast
        .hours
        .iter()
        .filter(|hour| dates.contains(&hour.local_time.date()))
    {
        let evaluation = evaluate_hour(hour, task);
        has_data_gaps |= !evaluation.missing_data.is_empty();
        for metric in evaluation.violated_metrics {
            if !blocking_hazards.contains(&metric) {
                blocking_hazards.push(metric);
            }
        }
        for check in evaluation.extra_checks {
            if check.status == crate::model::MetricStatus::Exceeded
                && !extra_hazards.contains(&check.id)
            {
                extra_hazards.push(check.id);
            }
        }
    }
    blocking_hazards.sort_by_key(|metric| format!("{metric:?}"));
    extra_hazards.sort();
    (blocking_hazards, extra_hazards, has_data_gaps)
}

/// Select tasks from the configured manager role; useful to callers that use
/// the same role-filtering behavior as the weekly-plan tool.
pub fn configured_manager_tasks(tasks: &TasksConfig) -> Vec<TaskSpec> {
    let mut selected: Vec<_> = tasks
        .tasks
        .iter()
        .filter(|task| task.role == crate::model::Role::SiteManager)
        .cloned()
        .collect();
    if selected.is_empty() {
        selected.clone_from(&tasks.tasks);
    }
    selected
}
