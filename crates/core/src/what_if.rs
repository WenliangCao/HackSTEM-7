use crate::config::TasksConfig;
use crate::model::{
    AssessmentReport, EvalOptions, ForecastSeries, ParsedIntent, PlannedPeriod, Role, TaskSpec,
    WhatIfResult,
};

/// Deterministic what-if solver parameterized by an evaluator function so tests can run in isolation.
pub fn solve_with<F>(
    _intent: &ParsedIntent,
    _forecast: &ForecastSeries,
    _role: Role,
    _tasks: &TasksConfig,
    _default_planned: PlannedPeriod,
    _options: EvalOptions,
    _eval_fn: F,
) -> Result<WhatIfResult, String>
where
    F: Fn(&ForecastSeries, Role, &TaskSpec, PlannedPeriod, EvalOptions) -> AssessmentReport,
{
    todo!("implemented by Agent D")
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
