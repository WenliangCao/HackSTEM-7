//! Batch verification of deterministic task assessments against forecast fixtures.

use std::collections::BTreeMap;

use chrono::{Duration, NaiveDate, NaiveTime};
use hackstem_core::config::{AppConfig, SitesConfig, TasksConfig};
use hackstem_core::evaluator::evaluate;
use hackstem_core::model::{
    Action, EvalOptions, ForecastSeries, HourlyWeather, PlannedPeriod, RiskLevel, Role, Site,
    TimeWindow,
};
use serde::{Deserialize, Deserializer, Serialize};

pub const EMBEDDED_DEMO_FORECAST_JSON: &str = include_str!("../../../fixtures/hardegsen_demo.json");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TechnicalCase {
    pub id: String,
    #[serde(default)]
    pub description: Option<String>,
    pub task: String,
    pub site: String,
    pub date: String,
    #[serde(default)]
    pub start_hour: Option<u32>,
    #[serde(default)]
    pub end_hour: Option<u32>,
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default)]
    pub end: Option<String>,
    #[serde(default, deserialize_with = "deserialize_optional_role")]
    pub role: Option<Role>,
    #[serde(deserialize_with = "deserialize_action")]
    pub expected_action: Action,
    #[serde(default, deserialize_with = "deserialize_optional_risk")]
    pub expected_risk: Option<RiskLevel>,
    #[serde(default)]
    pub expected_window_start: Option<String>,
    #[serde(default)]
    pub expected_window_end: Option<String>,
    #[serde(default)]
    pub expected_hazards: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum CaseFile {
    Wrapped { cases: Vec<TechnicalCase> },
    Bare(Vec<TechnicalCase>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaseOutcome {
    pub id: String,
    pub task: String,
    pub site: String,
    pub period_label: String,
    pub expected_action: Action,
    pub actual_action: Action,
    pub expected_risk: Option<RiskLevel>,
    pub actual_risk: RiskLevel,
    pub recommended_window: Option<TimeWindow>,
    pub passed: bool,
    pub mismatch_reasons: Vec<String>,
    pub actual_hazards: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaseRunSummary {
    pub outcomes: Vec<CaseOutcome>,
    pub passed: usize,
    pub failed: usize,
    pub total: usize,
}

#[derive(Debug, Deserialize)]
struct FixtureForecast {
    #[allow(dead_code)]
    site_id: String,
    #[allow(dead_code)]
    timezone: String,
    fetched_at_epoch_ms: i64,
    hours: Vec<HourlyWeather>,
}

fn deserialize_action<'de, D>(deserializer: D) -> Result<Action, D::Error>
where
    D: Deserializer<'de>,
{
    match String::deserialize(deserializer)?
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "go" => Ok(Action::Go),
        "delay" => Ok(Action::Delay),
        "nogo" | "no_go" | "no-go" => Ok(Action::NoGo),
        other => Err(serde::de::Error::custom(format!(
            "expected Go, Delay, or NoGo; got {other:?}"
        ))),
    }
}

fn deserialize_optional_risk<'de, D>(deserializer: D) -> Result<Option<RiskLevel>, D::Error>
where
    D: Deserializer<'de>,
{
    let Some(value) = Option::<String>::deserialize(deserializer)? else {
        return Ok(None);
    };
    match value.trim().to_ascii_lowercase().as_str() {
        "low" => Ok(Some(RiskLevel::Low)),
        "caution" => Ok(Some(RiskLevel::Caution)),
        "high" => Ok(Some(RiskLevel::High)),
        other => Err(serde::de::Error::custom(format!(
            "expected Low, Caution, or High risk; got {other:?}"
        ))),
    }
}

fn deserialize_optional_role<'de, D>(deserializer: D) -> Result<Option<Role>, D::Error>
where
    D: Deserializer<'de>,
{
    let Some(value) = Option::<String>::deserialize(deserializer)? else {
        return Ok(None);
    };
    match value.trim().to_ascii_lowercase().as_str() {
        "site_manager" | "manager" => Ok(Some(Role::SiteManager)),
        "site_technician" | "technician" => Ok(Some(Role::SiteTechnician)),
        other => Err(serde::de::Error::custom(format!(
            "expected site_manager or site_technician role; got {other:?}"
        ))),
    }
}

/// Parse either a wrapped case file or a bare JSON array.
pub fn load_cases_from_str(json: &str) -> Result<Vec<TechnicalCase>, String> {
    let parsed: CaseFile = serde_json::from_str(json).map_err(|error| error.to_string())?;
    Ok(match parsed {
        CaseFile::Wrapped { cases } | CaseFile::Bare(cases) => cases,
    })
}

/// Parse either a full core ForecastSeries or the compact demo fixture format.
pub fn load_forecast_json(json: &str, site: &Site) -> Result<ForecastSeries, String> {
    if let Ok(forecast) = serde_json::from_str::<ForecastSeries>(json) {
        return Ok(forecast);
    }
    let fixture: FixtureForecast = serde_json::from_str(json).map_err(|error| {
        format!("forecast JSON is neither ForecastSeries nor fixture format: {error}")
    })?;
    Ok(ForecastSeries {
        site: site.clone(),
        source: "fixture".to_owned(),
        fetched_at_epoch_ms: fixture.fetched_at_epoch_ms,
        hours: fixture.hours,
    })
}

/// Evaluate every case using the configured deterministic evaluator.
pub fn evaluate_cases(
    cases: &[TechnicalCase],
    sites: &SitesConfig,
    tasks: &TasksConfig,
    app: &AppConfig,
    forecasts: &BTreeMap<String, ForecastSeries>,
) -> CaseRunSummary {
    let outcomes: Vec<_> = cases
        .iter()
        .map(|case| evaluate_case(case, sites, tasks, app, forecasts))
        .collect();
    let passed = outcomes.iter().filter(|outcome| outcome.passed).count();
    let total = outcomes.len();
    CaseRunSummary {
        outcomes,
        passed,
        failed: total - passed,
        total,
    }
}

fn evaluate_case(
    case: &TechnicalCase,
    sites: &SitesConfig,
    tasks: &TasksConfig,
    app: &AppConfig,
    forecasts: &BTreeMap<String, ForecastSeries>,
) -> CaseOutcome {
    let mut reasons = Vec::new();
    let period = match parse_period(case) {
        Ok(period) => period,
        Err(reason) => {
            reasons.push(reason);
            fallback_period(case)
        }
    };
    let period_label = format!(
        "{}–{}",
        period.start.format("%Y-%m-%d %H:%M"),
        period.end.format("%H:%M")
    );
    let mut actual_action = Action::NoGo;
    let mut actual_risk = RiskLevel::High;
    let mut recommended_window = None;
    let mut actual_hazards = Vec::new();

    match (
        sites.find(&case.site),
        tasks.find_by_slug(&case.task),
        forecasts.get(&case.site),
    ) {
        (None, _, _) => reasons.push(format!("unknown site {:?}", case.site)),
        (_, None, _) => reasons.push(format!("unknown task {:?}", case.task)),
        (_, _, None) => reasons.push(format!("no forecast loaded for site {:?}", case.site)),
        (Some(_), Some(_), Some(_)) if !reasons.is_empty() => {}
        (Some(_), Some(task), Some(forecast)) => {
            let role = case.role.unwrap_or(task.role);
            let now_epoch_ms = forecast
                .hours
                .iter()
                .filter(|hour| hour.local_time >= period.start)
                .min_by_key(|hour| hour.local_time)
                .map_or_else(
                    || period.start.and_utc().timestamp_millis(),
                    |hour| hour.epoch_ms,
                );
            let options = EvalOptions {
                now_epoch_ms,
                stale_after_hours: app.stale_after_hours,
                post_window_buffer_hours: app.post_window_buffer_hours,
                default_working_hours: Some(app.working_hours),
            };
            // Cases describe the forecast snapshot at the planned date. Align the
            // cache reference clock with that snapshot instead of making later
            // fixture dates appear stale solely because the fixture is historic.
            let mut case_forecast = forecast.clone();
            case_forecast.fetched_at_epoch_ms = now_epoch_ms;
            let report = evaluate(&case_forecast, role, task, period, options);
            actual_action = report.action;
            actual_risk = report.risk_level;
            recommended_window = report.recommended_window.clone();
            actual_hazards = report
                .primary_hazards
                .iter()
                .map(|hazard| hazard.canonical_field().to_owned())
                .chain(report.extra_hazards.iter().cloned())
                .collect();

            if case.expected_action != actual_action {
                reasons.push(format!(
                    "action mismatch: expected {}, actual {}",
                    action_name(case.expected_action),
                    action_name(actual_action)
                ));
            }
            if let Some(expected) = case.expected_risk
                && expected != actual_risk
            {
                reasons.push(format!(
                    "risk mismatch: expected {}, actual {}",
                    risk_name(expected),
                    risk_name(actual_risk)
                ));
            }
            compare_expected_window(
                case.expected_window_start.as_deref(),
                "start",
                recommended_window.as_ref(),
                &mut reasons,
            );
            compare_expected_window(
                case.expected_window_end.as_deref(),
                "end",
                recommended_window.as_ref(),
                &mut reasons,
            );
            if let Some(expected_hazards) = &case.expected_hazards {
                for expected in expected_hazards {
                    if !actual_hazards
                        .iter()
                        .any(|actual| actual.eq_ignore_ascii_case(expected))
                    {
                        reasons.push(format!(
                            "expected hazard {expected:?} is absent; actual hazards: {}",
                            if actual_hazards.is_empty() {
                                "none".to_owned()
                            } else {
                                actual_hazards.join(", ")
                            }
                        ));
                    }
                }
            }
        }
    }

    CaseOutcome {
        id: case.id.clone(),
        task: case.task.clone(),
        site: case.site.clone(),
        period_label,
        expected_action: case.expected_action,
        actual_action,
        expected_risk: case.expected_risk,
        actual_risk,
        recommended_window,
        passed: reasons.is_empty(),
        mismatch_reasons: reasons,
        actual_hazards,
    }
}

fn parse_period(case: &TechnicalCase) -> Result<PlannedPeriod, String> {
    let date = NaiveDate::parse_from_str(&case.date, "%Y-%m-%d")
        .map_err(|error| format!("invalid date {:?}: {error}", case.date))?;
    let start = parse_case_time(case.start.as_deref(), case.start_hour.unwrap_or(8), "start")?;
    let end_value = case.end.as_deref();
    let end_hour = case.end_hour.unwrap_or(16);
    let start = date.and_time(start);
    let end = if end_value.is_none() && end_hour == 24 {
        date.succ_opt()
            .ok_or_else(|| "end date is out of range".to_owned())?
            .and_time(NaiveTime::MIN)
    } else {
        date.and_time(parse_case_time(end_value, end_hour, "end")?)
    };
    if end <= start {
        return Err(format!(
            "invalid period: end time {} must be after start time {}",
            end.format("%Y-%m-%d %H:%M"),
            start.format("%Y-%m-%d %H:%M")
        ));
    }
    Ok(PlannedPeriod { start, end })
}

fn parse_case_time(value: Option<&str>, hour: u32, label: &str) -> Result<NaiveTime, String> {
    if let Some(value) = value {
        return NaiveTime::parse_from_str(value, "%H:%M")
            .map_err(|error| format!("invalid {label} time {value:?}: {error}"));
    }
    NaiveTime::from_hms_opt(hour, 0, 0)
        .ok_or_else(|| format!("invalid {label}_hour {hour}; expected 0 through 23"))
}

fn fallback_period(case: &TechnicalCase) -> PlannedPeriod {
    let date = NaiveDate::parse_from_str(&case.date, "%Y-%m-%d")
        .unwrap_or(NaiveDate::from_ymd_opt(1970, 1, 1).expect("valid fallback date"));
    let start = case
        .start
        .as_deref()
        .and_then(|time| NaiveTime::parse_from_str(time, "%H:%M").ok())
        .or_else(|| NaiveTime::from_hms_opt(case.start_hour.unwrap_or(8).min(23), 0, 0))
        .unwrap_or(NaiveTime::MIN);
    let end = case
        .end
        .as_deref()
        .and_then(|time| NaiveTime::parse_from_str(time, "%H:%M").ok())
        .or_else(|| NaiveTime::from_hms_opt(case.end_hour.unwrap_or(16).min(23), 0, 0))
        .unwrap_or(NaiveTime::MIN);
    let start = date.and_time(start);
    let end = date.and_time(end);
    PlannedPeriod {
        start,
        end: if end > start {
            end
        } else {
            start + Duration::hours(1)
        },
    }
}

fn compare_expected_window(
    expected: Option<&str>,
    edge: &str,
    actual: Option<&TimeWindow>,
    reasons: &mut Vec<String>,
) {
    let Some(expected) = expected else {
        return;
    };
    let parsed = match NaiveTime::parse_from_str(expected, "%H:%M") {
        Ok(time) => time,
        Err(error) => {
            reasons.push(format!(
                "invalid expected window {edge} {expected:?}: {error}"
            ));
            return;
        }
    };
    let observed = actual.map(|window| {
        if edge == "start" {
            window.start.time()
        } else {
            window.end.time()
        }
    });
    if observed != Some(parsed) {
        let observed = observed.map_or_else(
            || "none".to_owned(),
            |time| time.format("%H:%M").to_string(),
        );
        reasons.push(format!(
            "recommended window {edge} mismatch: expected {expected}, actual {observed}"
        ));
    }
}

fn action_name(action: Action) -> &'static str {
    match action {
        Action::Go => "Go",
        Action::Delay => "Delay",
        Action::NoGo => "NoGo",
    }
}

fn risk_name(risk: RiskLevel) -> &'static str {
    match risk {
        RiskLevel::Low => "Low",
        RiskLevel::Caution => "Caution",
        RiskLevel::High => "High",
    }
}

/// Render an aligned Markdown comparison table followed by detailed failures.
pub fn format_comparison_table(summary: &CaseRunSummary) -> String {
    let mut output = String::from(
        "| ID | Task | Site | Period | Expected | Actual | Window | Result |\n|---|---|---|---|---|---|---|---|\n",
    );
    for outcome in &summary.outcomes {
        let expected = format!(
            "{}{}",
            action_name(outcome.expected_action),
            outcome
                .expected_risk
                .map_or(String::new(), |risk| format!(" / {}", risk_name(risk)))
        );
        let actual = format!(
            "{} / {}",
            action_name(outcome.actual_action),
            risk_name(outcome.actual_risk)
        );
        let window = outcome.recommended_window.as_ref().map_or_else(
            || "—".to_owned(),
            |window| {
                format!(
                    "{}–{}",
                    window.start.format("%H:%M"),
                    window.end.format("%H:%M")
                )
            },
        );
        let result = if outcome.passed { "PASS" } else { "FAIL" };
        output.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} |\n",
            escape_cell(&outcome.id),
            escape_cell(&outcome.task),
            escape_cell(&outcome.site),
            escape_cell(&outcome.period_label),
            expected,
            actual,
            window,
            result
        ));
    }
    let failures: Vec<_> = summary
        .outcomes
        .iter()
        .filter(|outcome| !outcome.passed)
        .collect();
    if !failures.is_empty() {
        output.push_str("\nMismatch details:\n");
        for outcome in failures {
            output.push_str(&format!(
                "- {}: {}\n",
                escape_cell(&outcome.id),
                outcome.mismatch_reasons.join("; ")
            ));
        }
    }
    output.push_str(&format!(
        "\nSummary: {}/{} passed, {} failed\n",
        summary.passed, summary.total, summary.failed
    ));
    output
}

fn escape_cell(value: &str) -> String {
    value.replace('|', "\\|").replace('\n', " ")
}
