use chrono::NaiveDate;
use serde::Deserialize;
use thiserror::Error;

use crate::config::TasksConfig;
use crate::model::{ParsedIntent, Site, TaskId, WhatIfIntentKind};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum IntentError {
    #[error("invalid intent JSON: {0}")]
    InvalidJson(String),
    #[error("unknown site id: {0}")]
    UnknownSite(String),
    #[error("missing required field: {0}")]
    MissingField(&'static str),
}

/// Parse and strictly validate an LLM JSON intent payload against known sites.
pub fn parse_and_validate_intent(
    raw_json: &str,
    known_sites: &[Site],
) -> Result<ParsedIntent, IntentError> {
    parse_and_validate_intent_inner(raw_json, known_sites, None)
}

/// Parse and strictly validate an LLM JSON intent payload against known sites and
/// the runtime `TasksConfig` (allowing hackathon-day custom task IDs).
pub fn parse_and_validate_intent_with_tasks(
    raw_json: &str,
    known_sites: &[Site],
    known_tasks: &TasksConfig,
) -> Result<ParsedIntent, IntentError> {
    parse_and_validate_intent_inner(raw_json, known_sites, Some(known_tasks))
}

fn parse_and_validate_intent_inner(
    raw_json: &str,
    known_sites: &[Site],
    known_tasks: Option<&TasksConfig>,
) -> Result<ParsedIntent, IntentError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct IntentDto {
        intent: WhatIfIntentKind,
        task: TaskId,
        site: String,
        target_day: Option<String>,
        second_task: Option<TaskId>,
    }

    let trimmed = raw_json.trim();
    let json = trimmed
        .strip_prefix("```")
        .and_then(|body| body.strip_suffix("```"))
        .and_then(|body| {
            let (language, json) = body.split_once('\n')?;
            (language.trim().is_empty() || language.trim().eq_ignore_ascii_case("json"))
                .then_some(json.trim())
        })
        .unwrap_or(trimmed);
    let dto: IntentDto =
        serde_json::from_str(json).map_err(|error| IntentError::InvalidJson(error.to_string()))?;
    let task_allowed = |task: &TaskId| match known_tasks {
        Some(cfg) => cfg.find(task).is_some(),
        None => !task.is_custom(),
    };
    if !task_allowed(&dto.task) {
        return Err(IntentError::InvalidJson(format!(
            "unknown task id: {}",
            dto.task.slug()
        )));
    }
    if let Some(second) = &dto.second_task
        && !task_allowed(second)
    {
        return Err(IntentError::InvalidJson(format!(
            "unknown second_task id: {}",
            second.slug()
        )));
    }
    let target_day = dto
        .target_day
        .map(|value| {
            let day = NaiveDate::parse_from_str(&value, "%Y-%m-%d")
                .map_err(|error| IntentError::InvalidJson(error.to_string()))?;
            if value.len() != 10 || day.to_string() != value {
                return Err(IntentError::InvalidJson(
                    "target_day must use YYYY-MM-DD".into(),
                ));
            }
            Ok(day)
        })
        .transpose()?;
    if !known_sites.iter().any(|site| site.id == dto.site) {
        return Err(IntentError::UnknownSite(dto.site));
    }
    if dto.intent == WhatIfIntentKind::Reschedule && target_day.is_none() {
        return Err(IntentError::MissingField("target_day"));
    }
    if dto.intent == WhatIfIntentKind::ChainTasks && dto.second_task.is_none() {
        return Err(IntentError::MissingField("second_task"));
    }
    Ok(ParsedIntent {
        intent: dto.intent,
        task: dto.task,
        site: dto.site,
        target_day,
        second_task: dto.second_task,
    })
}
