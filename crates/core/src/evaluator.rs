use chrono::Duration;

use crate::cache::compute_cache_status;
use crate::model::{
    Action, AssessmentReport, CautionReason, EvalOptions, ForecastSeries, HourEvaluation,
    HourlyWeather, MetricCheck, MetricKind, MetricStatus, PlannedPeriod, RiskLevel, Role, TaskSpec,
    TimeWindow,
};

const METRIC_ORDER: [MetricKind; 9] = [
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

/// Evaluate a single forecast hour against a task's thresholds.
pub fn evaluate_hour(hour: &HourlyWeather, task: &TaskSpec) -> HourEvaluation {
    let thresholds = &task.thresholds;
    let readings = [
        (thresholds.wind_speed_ms, Some(hour.wind_speed_ms)),
        (thresholds.wind_gust_ms, Some(hour.wind_gust_ms)),
        (
            thresholds.lightning_probability_pct,
            Some(hour.lightning_probability_pct),
        ),
        (thresholds.precipitation_mm_h, Some(hour.precipitation_mm_h)),
        (thresholds.temperature_min_c, Some(hour.temperature_2m_c)),
        (thresholds.temperature_max_c, Some(hour.temperature_2m_c)),
        (
            thresholds.relative_humidity_pct,
            Some(hour.relative_humidity_pct),
        ),
        (thresholds.visibility_min_m, hour.visibility_m),
        (thresholds.snowfall_cm_h, hour.snowfall_cm_h),
    ];
    let checks: Vec<_> = METRIC_ORDER
        .into_iter()
        .zip(readings)
        .filter_map(|(metric, (bound, actual))| {
            let bound = bound?;
            let actual = actual?;
            let warn = bound.effective_warn(metric);
            let status = if metric.is_lower_bound() {
                if actual <= bound.limit {
                    MetricStatus::Exceeded
                } else if actual <= warn {
                    MetricStatus::Warn
                } else {
                    MetricStatus::Ok
                }
            } else if actual >= bound.limit {
                MetricStatus::Exceeded
            } else if actual >= warn {
                MetricStatus::Warn
            } else {
                MetricStatus::Ok
            };

            Some(MetricCheck {
                metric,
                actual,
                warn,
                limit: bound.limit,
                status,
                is_estimated: metric == MetricKind::LightningProbabilityPct
                    && hour.lightning_is_estimated,
            })
        })
        .collect();

    HourEvaluation {
        local_time: hour.local_time,
        epoch_ms: hour.epoch_ms,
        suitable: checks
            .iter()
            .all(|check| check.status != MetricStatus::Exceeded),
        has_warn: checks
            .iter()
            .any(|check| check.status == MetricStatus::Warn),
        violated_metrics: checks
            .iter()
            .filter(|check| check.status == MetricStatus::Exceeded)
            .map(|check| check.metric)
            .collect(),
        checks,
    }
}

/// Find all maximal contiguous suitable windows of length >= `min_hours`.
pub fn find_windows(hours: &[HourEvaluation], min_hours: usize) -> Vec<TimeWindow> {
    let mut windows = Vec::new();
    let mut start = 0;

    while start < hours.len() {
        if !hours[start].suitable {
            start += 1;
            continue;
        }

        let mut end = start + 1;
        while end < hours.len()
            && hours[end].suitable
            && hours[end].local_time - hours[end - 1].local_time == Duration::hours(1)
        {
            end += 1;
        }

        let run = &hours[start..end];
        if run.len() >= min_hours.max(1) {
            let mut warn_metrics = Vec::new();
            for hour in run {
                for check in &hour.checks {
                    if check.status == MetricStatus::Warn && !warn_metrics.contains(&check.metric) {
                        warn_metrics.push(check.metric);
                    }
                }
            }

            windows.push(TimeWindow {
                start: run[0].local_time,
                end: run[run.len() - 1].local_time + Duration::hours(1),
                hours: run.len(),
                has_warn: run.iter().any(|hour| hour.has_warn),
                warn_metrics,
            });
        }

        start = end;
    }

    windows
}

/// Full operational safety assessment for a role, task, forecast, and planned period.
pub fn evaluate(
    forecast: &ForecastSeries,
    role: Role,
    task: &TaskSpec,
    planned: PlannedPeriod,
    options: EvalOptions,
) -> AssessmentReport {
    let cache_status =
        compute_cache_status(forecast, options.now_epoch_ms, options.stale_after_hours);
    let horizon_start = forecast
        .hours
        .iter()
        .find(|hour| hour.epoch_ms >= options.now_epoch_ms)
        .map_or(planned.start, |hour| planned.start.min(hour.local_time));
    let horizon_end = horizon_start + Duration::hours(role.planning_horizon_hours() as i64);
    let horizon: Vec<_> = forecast
        .hours
        .iter()
        .filter(|hour| hour.local_time >= horizon_start && hour.local_time < horizon_end)
        .collect();
    let hourly: Vec<_> = horizon
        .iter()
        .map(|hour| evaluate_hour(hour, task))
        .collect();
    let planned_hours: Vec<_> = hourly
        .iter()
        .filter(|hour| hour.local_time >= planned.start && hour.local_time < planned.end)
        .cloned()
        .collect();
    let required_hours = task
        .min_consecutive_hours
        .unwrap_or_else(|| planned.duration_hours().max(1));
    let planned_windows = find_windows(&planned_hours, required_hours);
    let all_windows_in_horizon = find_windows(&hourly, required_hours);

    let (action, recommended_window) = if let Some(window) = planned_windows
        .iter()
        .min_by_key(|window| (window.start, window.has_warn))
    {
        (Action::Go, Some(window.clone()))
    } else if let Some(window) = all_windows_in_horizon
        .iter()
        .filter(|window| window.start >= planned.start)
        .min_by_key(|window| (window.start, window.has_warn))
        .or_else(|| {
            all_windows_in_horizon
                .iter()
                .min_by_key(|window| (window.start, window.has_warn))
        })
    {
        (Action::Delay, Some(window.clone()))
    } else {
        (Action::NoGo, None)
    };

    let mut caution_reasons = Vec::new();
    if let Some(window) = &recommended_window {
        if action == Action::Delay
            || planned_hours.iter().any(|hour| !hour.suitable)
            || window.start > planned.start
            || window.end < planned.end
        {
            caution_reasons.push(CautionReason::DelayedOrSubWindow);
        }
        if window.has_warn {
            caution_reasons.push(CautionReason::WarningMargin {
                metrics: window.warn_metrics.clone(),
            });
        }
        let buffer_end = window.end + Duration::hours(options.post_window_buffer_hours as i64);
        if let Some(hazard) = hourly
            .iter()
            .filter(|hour| {
                !hour.suitable && hour.local_time >= window.end && hour.local_time < buffer_end
            })
            .min_by_key(|hour| hour.local_time)
        {
            caution_reasons.push(CautionReason::PostWindowHazard {
                hazard_at: hazard.local_time,
                metrics: hazard.violated_metrics.clone(),
            });
        }
        if cache_status.is_stale {
            caution_reasons.push(CautionReason::StaleCache {
                age_hours: cache_status.age_hours,
            });
        }
    }

    let risk_level = if action == Action::NoGo {
        RiskLevel::High
    } else if caution_reasons.is_empty() {
        RiskLevel::Low
    } else {
        RiskLevel::Caution
    };
    let mut primary_hazards = ranked_hazards(&planned_hours);
    if primary_hazards.is_empty() {
        primary_hazards = ranked_hazards(&hourly);
    }
    let expected_improvement_at = match action {
        Action::Go => None,
        Action::Delay => recommended_window.as_ref().map(|window| window.start),
        Action::NoGo => hourly
            .iter()
            .filter(|hour| hour.suitable && hour.local_time > planned.start)
            .map(|hour| hour.local_time)
            .min(),
    };

    AssessmentReport {
        role,
        task: task.id,
        site: forecast.site.clone(),
        planned,
        action,
        risk_level,
        caution_reasons,
        recommended_window,
        all_windows_in_horizon,
        hourly,
        primary_hazards,
        expected_improvement_at,
        cache_age_hours: cache_status.age_hours,
        is_stale: cache_status.is_stale,
        uses_estimated_lightning: horizon.iter().any(|hour| hour.lightning_is_estimated),
    }
}

fn ranked_hazards(hours: &[HourEvaluation]) -> Vec<MetricKind> {
    let mut counts: Vec<_> = METRIC_ORDER
        .into_iter()
        .map(|metric| {
            let count = hours
                .iter()
                .filter(|hour| hour.violated_metrics.contains(&metric))
                .count();
            (metric, count)
        })
        .filter(|(_, count)| *count > 0)
        .collect();
    counts.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    counts.into_iter().map(|(metric, _)| metric).collect()
}
