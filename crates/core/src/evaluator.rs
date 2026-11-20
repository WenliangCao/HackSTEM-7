use crate::model::{
    AssessmentReport, EvalOptions, ForecastSeries, HourEvaluation, HourlyWeather, PlannedPeriod,
    Role, TaskSpec, TimeWindow,
};

/// Evaluate a single forecast hour against a task's thresholds.
pub fn evaluate_hour(_hour: &HourlyWeather, _task: &TaskSpec) -> HourEvaluation {
    todo!("implemented by Agent C")
}

/// Find all maximal contiguous suitable windows of length >= `min_hours`.
pub fn find_windows(_hours: &[HourEvaluation], _min_hours: usize) -> Vec<TimeWindow> {
    todo!("implemented by Agent C")
}

/// Full operational safety assessment for a role, task, forecast, and planned period.
pub fn evaluate(
    _forecast: &ForecastSeries,
    _role: Role,
    _task: &TaskSpec,
    _planned: PlannedPeriod,
    _options: EvalOptions,
) -> AssessmentReport {
    todo!("implemented by Agent C")
}
