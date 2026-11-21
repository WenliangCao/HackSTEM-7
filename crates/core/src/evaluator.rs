use std::cmp::Ordering;

use chrono::{Duration, NaiveDateTime};

use crate::cache::compute_cache_status;
use crate::model::{
    Action, AssessmentReport, CautionReason, EvalOptions, ExtraMetricCheck, FactorReading,
    ForecastSeries, HourEvaluation, HourlyWeather, MetricCheck, MetricKind, MetricStatus,
    PlannedPeriod, RiskLevel, Role, TaskSpec, ThresholdDirection, TimeWindow, WorkingHours,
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
    let mut missing_data = Vec::new();
    let is_missing_field = |canonical: &str| {
        hour.missing_fields
            .iter()
            .any(|field| field == canonical || field == "all")
    };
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
            let canonical = metric.canonical_field();
            if is_missing_field(canonical) {
                if !missing_data.iter().any(|item| item == canonical) {
                    missing_data.push(canonical.to_owned());
                }
                return None;
            }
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

    let mut extra_checks = Vec::with_capacity(thresholds.extra.len());
    for (var_id, bound) in &thresholds.extra {
        let label = bound.label.clone().unwrap_or_else(|| var_id.clone());
        let unit = bound.unit.clone().unwrap_or_default();
        let warn = bound.effective_warn();
        let actual = if is_missing_field(var_id) {
            None
        } else {
            hour.extra.get(var_id).copied()
        };
        let status = match actual {
            None => {
                if !missing_data.iter().any(|item| item == var_id) {
                    missing_data.push(var_id.clone());
                }
                MetricStatus::Exceeded
            }
            Some(value) => match bound.direction {
                ThresholdDirection::Max => {
                    if value >= bound.limit {
                        MetricStatus::Exceeded
                    } else if value >= warn {
                        MetricStatus::Warn
                    } else {
                        MetricStatus::Ok
                    }
                }
                ThresholdDirection::Min => {
                    if value <= bound.limit {
                        MetricStatus::Exceeded
                    } else if value <= warn {
                        MetricStatus::Warn
                    } else {
                        MetricStatus::Ok
                    }
                }
            },
        };
        extra_checks.push(ExtraMetricCheck {
            id: var_id.clone(),
            label,
            unit,
            direction: bound.direction,
            actual,
            warn,
            limit: bound.limit,
            status,
        });
    }

    HourEvaluation {
        local_time: hour.local_time,
        epoch_ms: hour.epoch_ms,
        suitable: checks
            .iter()
            .all(|check| check.status != MetricStatus::Exceeded)
            && extra_checks
                .iter()
                .all(|check| check.status != MetricStatus::Exceeded)
            && missing_data.is_empty(),
        has_warn: checks
            .iter()
            .any(|check| check.status == MetricStatus::Warn)
            || extra_checks
                .iter()
                .any(|check| check.status == MetricStatus::Warn),
        violated_metrics: checks
            .iter()
            .filter(|check| check.status == MetricStatus::Exceeded)
            .map(|check| check.metric)
            .collect(),
        checks,
        extra_checks,
        missing_data,
    }
}

/// Resolve the operating hours enforced for `task` under `options`.
pub const fn effective_working_hours(
    task: &TaskSpec,
    options: EvalOptions,
) -> Option<WorkingHours> {
    match task.working_hours {
        Some(hours) => Some(hours),
        None => options.default_working_hours,
    }
}

/// Find all maximal contiguous suitable windows of length >= `min_hours`.
pub fn find_windows(hours: &[HourEvaluation], min_hours: usize) -> Vec<TimeWindow> {
    find_windows_within(hours, min_hours, None)
}

/// Find all maximal contiguous suitable windows of length >= `min_hours`,
/// optionally restricted to `working_hours` (never crossing shift boundaries).
pub fn find_windows_within(
    hours: &[HourEvaluation],
    min_hours: usize,
    working_hours: Option<WorkingHours>,
) -> Vec<TimeWindow> {
    let mut windows = Vec::new();
    let mut start = 0;

    while start < hours.len() {
        if !hours[start].suitable
            || working_hours.is_some_and(|wh| !wh.contains_hour(hours[start].local_time))
        {
            start += 1;
            continue;
        }

        let mut end = start + 1;
        while end < hours.len()
            && hours[end].suitable
            && match working_hours {
                Some(wh) => wh.same_shift(hours[end - 1].local_time, hours[end].local_time),
                None => hours[end].local_time - hours[end - 1].local_time == Duration::hours(1),
            }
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
    let working_hours = effective_working_hours(task, options);
    let planned_windows = find_windows_within(&planned_hours, required_hours, working_hours);
    let all_windows_in_horizon = find_windows_within(&hourly, required_hours, working_hours);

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
    let mut extra_hazards = ranked_extra_hazards(&planned_hours);
    if extra_hazards.is_empty() {
        extra_hazards = ranked_extra_hazards(&hourly);
    }
    let has_data_gaps = planned_hours
        .iter()
        .any(|hour| !hour.missing_data.is_empty())
        || hourly.iter().any(|hour| !hour.missing_data.is_empty());
    let expected_improvement_at = match action {
        Action::Go => None,
        Action::Delay => recommended_window.as_ref().map(|window| window.start),
        Action::NoGo => hourly
            .iter()
            .filter(|hour| {
                hour.suitable
                    && hour.local_time > planned.start
                    && working_hours.is_none_or(|wh| wh.contains_hour(hour.local_time))
            })
            .map(|hour| hour.local_time)
            .min(),
    };

    AssessmentReport {
        role,
        task: task.id.clone(),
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
        extra_hazards,
        has_data_gaps,
    }
}

/// Return the worst conditions inside the recommended window, or the blocking
/// factors in the planned period if no window qualifies.
pub fn window_factor_readings(report: &AssessmentReport) -> Vec<FactorReading> {
    let mut readings = if let Some(window) = &report.recommended_window {
        factor_readings(
            hours_between(report, window.start, window.end).filter(|hour| hour.suitable),
            false,
        )
    } else if hours_between(report, report.planned.start, report.planned.end)
        .next()
        .is_some()
    {
        factor_readings(
            hours_between(report, report.planned.start, report.planned.end),
            true,
        )
    } else {
        factor_readings(report.hourly.iter(), true)
    };
    readings.sort_by(|left, right| {
        status_rank(right.status)
            .cmp(&status_rank(left.status))
            .then_with(|| right.ratio_to_limit.total_cmp(&left.ratio_to_limit))
    });
    readings
}

/// Return hazards from the end of the recommended window through the planned
/// end or a four-hour lookahead, whichever is later. With no recommendation,
/// inspect the planned period instead.
pub fn post_window_hazards(report: &AssessmentReport) -> Vec<FactorReading> {
    let (start, end) = report.recommended_window.as_ref().map_or(
        (report.planned.start, report.planned.end),
        |window| {
            let lookahead = window.end.checked_add_signed(Duration::hours(4));
            (
                window.end,
                report
                    .planned
                    .end
                    .max(lookahead.unwrap_or(NaiveDateTime::MAX)),
            )
        },
    );
    let mut readings = factor_readings(hours_between(report, start, end), true);
    readings.sort_by(|left, right| {
        left.span_start
            .cmp(&right.span_start)
            .then_with(|| hazard_ratio(right).total_cmp(&hazard_ratio(left)))
    });
    readings
}

fn hours_between(
    report: &AssessmentReport,
    start: NaiveDateTime,
    end: NaiveDateTime,
) -> impl Iterator<Item = &HourEvaluation> {
    report
        .hourly
        .iter()
        .filter(move |hour| hour.local_time >= start && hour.local_time < end)
}

fn factor_readings<'a>(
    hours: impl Iterator<Item = &'a HourEvaluation>,
    exceeded_only: bool,
) -> Vec<FactorReading> {
    let mut readings: Vec<FactorReading> = Vec::new();
    for hour in hours {
        let time = hour.local_time;
        for check in &hour.checks {
            if exceeded_only && check.status != MetricStatus::Exceeded {
                continue;
            }
            let reading = FactorReading {
                metric: check.metric,
                actual: check.actual,
                warn: check.warn,
                limit: check.limit,
                status: check.status,
                is_estimated: check.is_estimated,
                peak_hour: time,
                span_start: Some(time),
                span_end: (check.status != MetricStatus::Ok)
                    .then(|| time.checked_add_signed(Duration::hours(1)))
                    .flatten(),
                ratio_to_limit: gauge_ratio(check),
            };
            let Some(peak) = readings.iter_mut().find(|peak| peak.metric == check.metric) else {
                readings.push(reading);
                continue;
            };
            match status_rank(reading.status).cmp(&status_rank(peak.status)) {
                Ordering::Greater => *peak = reading,
                Ordering::Less => {}
                Ordering::Equal => {
                    let severity = if check.metric.is_lower_bound() {
                        peak.actual.total_cmp(&reading.actual)
                    } else {
                        reading.actual.total_cmp(&peak.actual)
                    };
                    let span = (
                        peak.span_start.min(reading.span_start),
                        peak.span_end.max(reading.span_end),
                    );
                    if severity.is_gt() || (severity.is_eq() && time < peak.peak_hour) {
                        *peak = reading;
                    }
                    if peak.status != MetricStatus::Ok {
                        (peak.span_start, peak.span_end) = span;
                    }
                }
            }
        }
    }
    readings
}

fn status_rank(status: MetricStatus) -> u8 {
    match status {
        MetricStatus::Ok => 0,
        MetricStatus::Warn => 1,
        MetricStatus::Exceeded => 2,
    }
}

fn gauge_ratio(check: &MetricCheck) -> f64 {
    if !check.metric.is_lower_bound() && check.limit > 0.0 {
        return (check.actual / check.limit).clamp(0.0, 1.0);
    }
    let distance = (check.actual - check.limit).abs();
    let warning_margin = (check.warn - check.limit).abs();
    match check.status {
        MetricStatus::Exceeded => 1.0,
        MetricStatus::Warn => {
            0.95 - 0.2 * (distance / warning_margin.max(f64::EPSILON)).clamp(0.0, 1.0)
        }
        MetricStatus::Ok => 0.7 * warning_margin / distance.max(f64::EPSILON),
    }
}

fn hazard_ratio(reading: &FactorReading) -> f64 {
    let excess = if reading.metric.is_lower_bound() {
        reading.limit - reading.actual
    } else {
        reading.actual - reading.limit
    };
    excess
        / if reading.limit == 0.0 {
            1.0
        } else {
            reading.limit.abs()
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

fn ranked_extra_hazards(hours: &[HourEvaluation]) -> Vec<String> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for hour in hours {
        for check in &hour.extra_checks {
            if check.status == MetricStatus::Exceeded {
                if let Some((_, count)) = counts.iter_mut().find(|(id, _)| id == &check.id) {
                    *count += 1;
                } else {
                    counts.push((check.id.clone(), 1));
                }
            }
        }
    }
    counts.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
    counts.into_iter().map(|(id, _)| id).collect()
}
