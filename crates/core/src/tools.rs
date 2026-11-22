//! Pure, deterministic Safety Copilot tools.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::TasksConfig;
use crate::evaluator::{
    effective_working_hours, evaluate, evaluate_hour, find_windows_within, post_window_hazards,
    window_factor_readings,
};
use crate::model::{
    Action, AssessmentReport, EvalOptions, ExtraThresholdBound, ForecastSeries, HourlyWeather,
    LocaleCode, MetricKind, MetricStatus, PlannedPeriod, RiskLevel, Role, Site, TaskId, TaskSpec,
    TaskThresholds, ThresholdBound, ThresholdDirection, TimeWindow,
};
use crate::planner::{configured_manager_tasks, plan_week};
use crate::tool_types::{ToolExecutionOutput, ToolSpecDescriptor};

pub struct ToolContext<'a> {
    pub sites: &'a [Site],
    pub forecasts: &'a BTreeMap<String, ForecastSeries>,
    pub default_site_id: &'a str,
    pub default_task_id: &'a TaskId,
    pub tasks: &'a TasksConfig,
    pub role: Role,
    pub locale: LocaleCode,
    pub today: NaiveDate,
    pub eval_options: EvalOptions,
}

const TOOL_NAMES: [&str; 7] = [
    "assess_task",
    "find_windows",
    "plan_week",
    "compare_sites",
    "hourly_conditions",
    "task_requirements",
    "safety_guidance",
];

const STANDARD_METRICS: [MetricKind; 9] = [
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

/// Describe all deterministic tools using JSON Schema parameters.
pub fn tool_descriptors(
    tasks: &TasksConfig,
    sites: &[Site],
    extra_metrics: &[String],
) -> Vec<ToolSpecDescriptor> {
    let task_ids: Vec<_> = tasks
        .tasks
        .iter()
        .map(|task| task.id.slug().to_owned())
        .collect();
    let site_ids: Vec<_> = sites.iter().map(|site| site.id.clone()).collect();
    let extras: Vec<_> = extra_metrics
        .iter()
        .cloned()
        .chain(
            tasks
                .tasks
                .iter()
                .flat_map(|task| task.thresholds.extra.keys().cloned()),
        )
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let task_field = || json!({"type":"string", "description":format!("Configured task slug; available: {}", task_ids.join(", ")), "enum":task_ids});
    let site_field = || json!({"type":"string", "description":format!("Site ID; available: {}", site_ids.join(", ")), "enum":site_ids});
    let metrics_field = || {
        let mut names: Vec<String> = STANDARD_METRICS
            .iter()
            .map(|metric| metric.canonical_field().to_owned())
            .collect();
        names.extend(extras.clone());
        names.sort();
        names.dedup();
        json!({"type":"array", "items":{"type":"string", "enum":names}, "description":format!("Metric names, including configured extra variables: {}", extras.join(", "))})
    };
    let object = |properties: Value, required: &[&str]| json!({"type":"object", "properties":properties, "required":required, "additionalProperties":false});
    let task_site = |with_date: bool| {
        let mut fields = serde_json::Map::new();
        fields.insert("task".into(), task_field());
        fields.insert("site".into(), site_field());
        if with_date {
            fields.insert("date".into(), json!({"type":"string", "format":"date"}));
        }
        Value::Object(fields)
    };
    vec![
        ToolSpecDescriptor {
            name: TOOL_NAMES[0].into(),
            description: format!("Verdict (go, delay, no_go), risk level and the recommended window for one task, site, date and hours (default 08-16). planned_period_findings lists each metric that exceeds or nears its limit in the asked hours, with value, limit, margin_to_limit (over_limit_by when exceeded) and hour. Use it for can I, is it safe, can it move, and why not. Not for searching several days for the earliest window (find_windows) or choosing a site (compare_sites). Available tasks: {}. Sites: {}.", task_ids.join(", "), site_ids.join(", ")),
            parameters_schema: object(json!({"task":task_field(), "site":site_field(), "date":{"type":"string","format":"date"}, "start":{"oneOf":[{"type":"integer","minimum":0,"maximum":23},{"type":"string","pattern":"^([01][0-9]|2[0-3]):[0-5][0-9]$"}]}, "end":{"oneOf":[{"type":"integer","minimum":1,"maximum":24},{"type":"string","pattern":"^(?:[01][0-9]|2[0-3]):[0-5][0-9]$|^24:00$"}]} }), &[]),
        },
        ToolSpecDescriptor {
            name: TOOL_NAMES[1].into(),
            description: "Find forecast windows (date, start, end, has_warn, within_planning_horizon) over up to 7 days that meet one task's consecutive-hours and working-hours rules. Use it for the earliest window or which days work. Not for judging one given period (assess_task) or several tasks at once (plan_week).".into(),
            parameters_schema: object(json!({"task":task_field(), "site":site_field(), "from_date":{"type":"string","format":"date"}, "days":{"type":"integer","minimum":1,"maximum":7}}), &[]),
        },
        ToolSpecDescriptor {
            name: TOOL_NAMES[2].into(),
            description: format!("Deterministic weekly crew plan for several tasks and a crew size. Use it when several tasks compete for days or one person or crew must do more than one task. Not for a single task's windows (find_windows). Tasks: {}. Sites: {}.", task_ids.join(", "), site_ids.join(", ")),
            parameters_schema: object(json!({"tasks":{"type":"array","items":task_field()}, "site":site_field(), "crew_size":{"type":"integer","minimum":1}, "from_date":{"type":"string","format":"date"}, "days":{"type":"integer","minimum":1,"maximum":7}}), &[]),
        },
        ToolSpecDescriptor {
            name: TOOL_NAMES[3].into(),
            description: "Compare one task's deterministic assessment across all configured sites. Use it only when the user asks which site or wind farm.".into(),
            parameters_schema: object(task_site(true), &["task"]),
        },
        ToolSpecDescriptor {
            name: TOOL_NAMES[4].into(),
            description: format!("Hour-by-hour values and threshold statuses. Use it only when the user asks for hourly values or planned_period_findings is not enough. Not for verdicts (assess_task). Standard and extra metrics include: {}.", extras.join(", ")),
            parameters_schema: object(json!({"site":site_field(), "date":{"type":"string","format":"date"}, "metrics":metrics_field(), "start_hour":{"type":"integer","minimum":0,"maximum":23}, "end_hour":{"type":"integer","minimum":1,"maximum":24}, "task":task_field()}), &[]),
        },
        ToolSpecDescriptor {
            name: TOOL_NAMES[5].into(),
            description: format!("Configured limits, working hours and hazard rationales for one task. Use it for limits or what a value means. Not for whether a day is suitable (assess_task). Available task slugs: {}.", task_ids.join(", ")),
            parameters_schema: object(json!({"task":task_field()}), &["task"]),
        },
        ToolSpecDescriptor {
            name: TOOL_NAMES[6].into(),
            description: "Curated field safety guidance for a named hazard, for what to do if it occurs. Not for verdicts or forecast values.".into(),
            parameters_schema: object(json!({"hazard":{"type":"string","description":"Hazard topic such as lightning, wind, precipitation, temperature, icing or visibility"}, "locale":{"type":"string","enum":["en","de","es"]}}), &["hazard"]),
        },
    ]
}

/// Execute one deterministic tool. Invalid tool names and input never panic.
pub fn execute_tool(name: &str, args: &Value, ctx: &ToolContext<'_>) -> ToolExecutionOutput {
    let result = match name {
        "assess_task" => assess_task(args, ctx),
        "find_windows" => find_windows_tool(args, ctx),
        "plan_week" => plan_week_tool(args, ctx),
        "compare_sites" => compare_sites(args, ctx),
        "hourly_conditions" => hourly_conditions(args, ctx),
        "task_requirements" => task_requirements(args, ctx),
        "safety_guidance" => safety_guidance(args, ctx),
        _ => Err(format!("unknown tool: {name}")),
    };
    match result {
        Ok(output) => output,
        Err(error) => failure(name, error, ctx.locale),
    }
}

fn assess_task(args: &Value, ctx: &ToolContext<'_>) -> Result<ToolExecutionOutput, String> {
    let task = task_arg(args, ctx, false)?;
    let site_id = string_arg(args, "site")?.unwrap_or(ctx.default_site_id);
    let date = date_arg(args, "date", ctx.today)?;
    let start = args
        .get("start")
        .map(|value| parse_hour(value, "start"))
        .transpose()?
        .unwrap_or(8);
    let end_default = (start + 8).min(24);
    let end = args
        .get("end")
        .map(|value| parse_hour(value, "end"))
        .transpose()?
        .unwrap_or(end_default);
    if end <= start {
        return Err("end must be later than start".into());
    }
    let forecast = forecast_arg(ctx, site_id)?;
    let planned = PlannedPeriod {
        start: date
            .and_hms_opt(start, 0, 0)
            .ok_or("start hour is out of range")?,
        end: if end == 24 {
            date.checked_add_signed(Duration::days(1))
                .and_then(|next| next.and_hms_opt(0, 0, 0))
                .ok_or("end date is out of range")?
        } else {
            date.and_hms_opt(end, 0, 0)
                .ok_or("end hour is out of range")?
        },
    };
    let report = evaluate(forecast, ctx.role, task, planned, ctx.eval_options);
    let factors = window_factor_readings(&report);
    let blocking = post_window_hazards(&report);
    let window = report.recommended_window.as_ref();
    let working_hours = effective_working_hours(task, ctx.eval_options);
    let hours_with_data = forecast
        .hours
        .iter()
        .filter(|hour| hour.local_time >= planned.start && hour.local_time < planned.end)
        .count();
    // The engine only judges hours inside the role's planning horizon (technician 24 h,
    // manager 7 days). When it found no go window and part of the period lies past that
    // horizon, the verdict says nothing about those hours.
    let judged_hours = report
        .hourly
        .iter()
        .filter(|hour| hour.local_time >= planned.start && hour.local_time < planned.end)
        .count();
    let beyond_planning_horizon = report.action != Action::Go && judged_hours < hours_with_data;
    let outside_working_hours = working_hours.is_some_and(|hours| {
        start < u32::from(hours.start_hour) || end > u32::from(hours.end_hour)
    });
    let data = json!({
        "task": task.id.slug(), "task_name": task.name, "site": site_id,
        "date": date, "weekday": date.format("%A").to_string(),
        "planned_start": planned.start, "planned_end": planned.end,
        "action": report.action, "risk_level": report.risk_level,
        "planned_hours": end - start,
        // Zero means the forecast does not reach the asked period: there is nothing to assess.
        "forecast_hours_in_period": hours_with_data,
        "forecast_starts": forecast.hours.first().map(|hour| hour.local_time),
        "forecast_ends": forecast.hours.last().map(|hour| hour.local_time),
        "beyond_planning_horizon": beyond_planning_horizon,
        "planning_horizon_hours": ctx.role.planning_horizon_hours(),
        "required_consecutive_hours": task.min_consecutive_hours,
        "working_hours": working_hours,
        "outside_working_hours": outside_working_hours,
        // Evidence for the asked period: what exceeds or nears a limit, when, and by how much.
        "planned_period_findings": planned_period_findings(forecast, task, planned),
        "recommended_window": window.map(window_json),
        "primary_hazards": report.primary_hazards,
        "extra_hazards": report.extra_hazards,
        "has_data_gaps": report.has_data_gaps,
        "caution_reasons": report.caution_reasons,
        "cache_age_hours": report.cache_age_hours,
        "is_stale": report.is_stale,
        "uses_estimated_lightning": report.uses_estimated_lightning,
        "expected_improvement_at": report.expected_improvement_at,
        "recommended_window_readings": factors,
        "hazards_after_recommended_window": blocking,
    });
    let (title_en, title_de, title_es) = assessment_titles(task, date, start, end);
    let caution = report.action == Action::Go && report.risk_level != RiskLevel::Low;
    let summaries = [LocaleCode::En, LocaleCode::De, LocaleCode::Es].map(|locale| {
        let checked = CheckedPeriod {
            date,
            start,
            end,
            window: window.map(|window| (window.start, window.end)),
            hours_with_data,
            beyond_planning_horizon,
            horizon_hours: ctx.role.planning_horizon_hours(),
            forecast_end: forecast.hours.last().map(|hour| hour.local_time),
        };
        verdict_parts(
            locale,
            report.action,
            caution,
            &task.id,
            &task.name,
            &checked,
        )
        .1
    });
    Ok(success(
        "assess_task",
        LocalizedText {
            titles: [title_en, title_de, title_es],
            summaries,
        },
        Some(report.action),
        data,
    ))
}

fn find_windows_tool(args: &Value, ctx: &ToolContext<'_>) -> Result<ToolExecutionOutput, String> {
    let task = task_arg(args, ctx, true)?;
    let site_id = string_arg(args, "site")?.unwrap_or(ctx.default_site_id);
    let from_date = date_arg(args, "from_date", ctx.today)?;
    let days = usize_arg(args, "days")?.unwrap_or(7).clamp(1, 7);
    let forecast = forecast_arg(ctx, site_id)?;
    let required = task.min_consecutive_hours.unwrap_or(8).max(1);
    let working_hours = effective_working_hours(task, ctx.eval_options);
    let now_hour_epoch_ms =
        ctx.eval_options.now_epoch_ms - ctx.eval_options.now_epoch_ms.rem_euclid(3_600_000);
    let mut windows = Vec::new();
    let mut has_data_gaps = false;
    for offset in 0..days {
        let Some(date) = from_date.checked_add_signed(Duration::days(offset as i64)) else {
            continue;
        };
        let evaluated: Vec<_> = forecast
            .hours
            .iter()
            // Hours already past cannot be worked; a window starts at the current hour at the earliest.
            .filter(|hour| hour.local_time.date() == date && hour.epoch_ms >= now_hour_epoch_ms)
            .map(|hour| evaluate_hour(hour, task))
            .collect();
        has_data_gaps |= evaluated.iter().any(|hour| !hour.missing_data.is_empty());
        windows.extend(find_windows_within(&evaluated, required, working_hours));
    }
    windows.sort_by_key(|window| (window.start, window.has_warn));
    let best = windows.iter().min_by_key(|window| {
        (
            window.has_warn,
            std::cmp::Reverse(window.hours),
            window.start,
        )
    });
    let earliest = windows.iter().min_by_key(|window| window.start);
    let to_date = from_date + Duration::days(days as i64);
    let forecast_hours_in_range = forecast
        .hours
        .iter()
        .filter(|hour| hour.local_time.date() >= from_date && hour.local_time.date() < to_date)
        .count();
    let forecast_ends = forecast.hours.last().map(|hour| hour.local_time);
    // assess_task only judges hours inside the role's planning horizon, so flag each window.
    let horizon_end_epoch_ms =
        now_hour_epoch_ms + ctx.role.planning_horizon_hours() as i64 * 3_600_000;
    let flagged = |window: &TimeWindow| {
        let mut value = window_json(window);
        let end_epoch_ms = forecast
            .hours
            .iter()
            .find(|hour| hour.local_time >= window.end - Duration::hours(1))
            .map_or(i64::MAX, |hour| hour.epoch_ms);
        value["within_planning_horizon"] = json!(end_epoch_ms < horizon_end_epoch_ms);
        value
    };
    let window_title = |locale| {
        let (task_name, _) = task_and_day(&task.id, &task.name, from_date, locale);
        match locale {
            LocaleCode::En => format!("Found {} windows for {task_name}", windows.len()),
            LocaleCode::De => format!("{} Zeitfenster für {task_name} gefunden", windows.len()),
            LocaleCode::Es => format!("Se encontraron {} ventanas para {task_name}", windows.len()),
        }
    };
    let data = json!({
        "task": task.id.slug(), "site": site_id, "from_date": from_date, "days": days,
        "planning_horizon_hours": ctx.role.planning_horizon_hours(),
        // Zero means the forecast does not reach these dates: no window is not the same as unsafe.
        "forecast_hours_in_range": forecast_hours_in_range,
        "forecast_ends": forecast_ends,
        "min_consecutive_hours": required, "window_count": windows.len(),
        "earliest_window": earliest.map(flagged), "best_window": best.map(flagged),
        "windows": windows.iter().map(flagged).collect::<Vec<_>>(),
        "has_data_gaps": has_data_gaps,
    });
    Ok(success(
        "find_windows",
        LocalizedText {
            titles: [
                window_title(LocaleCode::En),
                window_title(LocaleCode::De),
                window_title(LocaleCode::Es),
            ],
            summaries: if forecast_hours_in_range == 0 {
                let ends = forecast_ends
                    .map(|end| end.format("%Y-%m-%d %H:%M").to_string())
                    .unwrap_or_else(|| "-".into());
                [
                    format!("No forecast for these dates (forecast ends {ends})."),
                    format!("Keine Prognose für diese Tage (Prognose endet {ends})."),
                    format!("Sin pronóstico para estas fechas (el pronóstico termina {ends})."),
                ]
            } else {
                [
                    format!("{} qualifying window(s).", windows.len()),
                    format!("{} passende(s) Zeitfenster.", windows.len()),
                    format!("{} ventana(s) válida(s).", windows.len()),
                ]
            },
        },
        if forecast_hours_in_range == 0 {
            None
        } else if windows.is_empty() {
            Some(Action::NoGo)
        } else {
            Some(Action::Go)
        },
        data,
    ))
}

fn plan_week_tool(args: &Value, ctx: &ToolContext<'_>) -> Result<ToolExecutionOutput, String> {
    let site_id = string_arg(args, "site")?.unwrap_or(ctx.default_site_id);
    let forecast = forecast_arg(ctx, site_id)?;
    let tasks = if let Some(raw) = args.get("tasks") {
        let values = raw
            .as_array()
            .ok_or("tasks must be an array of task slugs")?;
        let mut selected = Vec::with_capacity(values.len());
        for value in values {
            let slug = value
                .as_str()
                .ok_or("each tasks[] item must be a task slug")?;
            selected.push(
                ctx.tasks
                    .find_by_slug(slug)
                    .ok_or_else(|| format!("unknown task: {slug}"))?
                    .clone(),
            );
        }
        selected
    } else {
        configured_manager_tasks(ctx.tasks)
    };
    let crew_size = usize_arg(args, "crew_size")?.unwrap_or(1).max(1);
    let start_date = date_arg(args, "from_date", ctx.today)?;
    let days = usize_arg(args, "days")?.unwrap_or(7).clamp(1, 7);
    let plan = plan_week(
        forecast,
        &tasks,
        crew_size,
        start_date,
        days,
        ctx.eval_options,
    );
    let data = json!({
        "site": plan.site_id, "site_name": plan.site_name, "crew_size": plan.crew_size,
        "start_date": plan.start_date, "days": plan.days,
        "scheduled": plan.scheduled, "by_day": plan.by_day,
        "unscheduled": plan.unscheduled,
    });
    let verdict = if plan.scheduled.is_empty() {
        Action::NoGo
    } else if plan.unscheduled.is_empty() {
        Action::Go
    } else {
        Action::Delay
    };
    Ok(success(
        "plan_week",
        LocalizedText {
            titles: [
                "Weekly crew plan".into(),
                "Wöchentlicher Einsatzplan".into(),
                "Plan semanal de equipo".into(),
            ],
            summaries: [
                format!(
                    "Scheduled {} task(s); {} unscheduled.",
                    plan.scheduled.len(),
                    plan.unscheduled.len()
                ),
                format!(
                    "{} Aufgabe(n) eingeplant; {} nicht eingeplant.",
                    plan.scheduled.len(),
                    plan.unscheduled.len()
                ),
                format!(
                    "{} tarea(s) programada(s); {} sin programar.",
                    plan.scheduled.len(),
                    plan.unscheduled.len()
                ),
            ],
        },
        Some(verdict),
        data,
    ))
}

fn compare_sites(args: &Value, ctx: &ToolContext<'_>) -> Result<ToolExecutionOutput, String> {
    let task = task_arg(args, ctx, true)?;
    let date = date_arg(args, "date", ctx.today)?;
    let mut comparisons = Vec::new();
    for site in ctx.sites {
        let Some(forecast) = ctx.forecasts.get(&site.id) else {
            continue;
        };
        let report = evaluate(
            forecast,
            ctx.role,
            task,
            planned_day(date)?,
            ctx.eval_options,
        );
        comparisons.push((site, report));
    }
    comparisons.sort_by(|(left_site, left), (right_site, right)| {
        compare_rank(left)
            .cmp(&compare_rank(right))
            .then_with(|| {
                right
                    .recommended_window
                    .as_ref()
                    .map_or(0, |window| window.hours)
                    .cmp(
                        &left
                            .recommended_window
                            .as_ref()
                            .map_or(0, |window| window.hours),
                    )
            })
            .then_with(|| max_wind(left).total_cmp(&max_wind(right)))
            .then_with(|| left_site.id.cmp(&right_site.id))
    });
    let best_site = comparisons.first().map(|(site, _)| site.id.as_str());
    let best_action = comparisons.first().map(|(_, report)| report.action);
    let sites_json: Vec<_> = comparisons
        .iter()
        .map(|(site, report)| {
            json!({
                "site_id": site.id, "site_name": site.name, "action": report.action,
                "risk_level": report.risk_level,
                "recommended_window": report.recommended_window.as_ref().map(window_json),
                "primary_hazards": report.primary_hazards,
                "has_data_gaps": report.has_data_gaps,
            })
        })
        .collect();
    let data =
        json!({"task":task.id.slug(), "date":date, "best_site":best_site, "sites":sites_json});
    Ok(success(
        "compare_sites",
        LocalizedText {
            titles: [
                "Site comparison".into(),
                "Standortvergleich".into(),
                "Comparación de sitios".into(),
            ],
            summaries: [
                best_site.map_or_else(
                    || "No site forecast available.".into(),
                    |site| format!("Best available site: {site}."),
                ),
                best_site.map_or_else(
                    || "Keine Standortprognose verfügbar.".into(),
                    |site| format!("Bester verfügbarer Standort: {site}."),
                ),
                best_site.map_or_else(
                    || "No hay pronósticos de sitios disponibles.".into(),
                    |site| format!("Mejor sitio disponible: {site}."),
                ),
            ],
        },
        best_action,
        data,
    ))
}

fn hourly_conditions(args: &Value, ctx: &ToolContext<'_>) -> Result<ToolExecutionOutput, String> {
    let site_id = string_arg(args, "site")?.unwrap_or(ctx.default_site_id);
    let date = date_arg(args, "date", ctx.today)?;
    let task = task_arg(args, ctx, false)?;
    let forecast = forecast_arg(ctx, site_id)?;
    let start_hour = usize_arg(args, "start_hour")?.unwrap_or(0).min(23) as u32;
    let end_hour = usize_arg(args, "end_hour")?.unwrap_or(24).min(24) as u32;
    if end_hour <= start_hour {
        return Err("end_hour must be later than start_hour".into());
    }
    let metric_names = requested_metrics(args, forecast, task)?;
    let hours: Vec<_> = forecast
        .hours
        .iter()
        .filter(|hour| {
            hour.local_time.date() == date
                && hour.local_time.hour() >= start_hour
                && hour.local_time.hour() < end_hour
        })
        .map(|hour| hour_json(hour, task, &metric_names))
        .collect();
    let thresholds = metric_names
        .iter()
        .map(|name| (name.clone(), threshold_json(name, &task.thresholds)))
        .collect::<serde_json::Map<_, _>>();
    let data = json!({"site":site_id, "date":date, "task":task.id.slug(), "metrics":metric_names, "hours":hours, "thresholds":thresholds});
    let count = forecast
        .hours
        .iter()
        .filter(|hour| hour.local_time.date() == date)
        .count();
    Ok(success(
        "hourly_conditions",
        LocalizedText {
            titles: [
                format!("Hourly conditions · {}", forecast.site.name),
                format!("Stündliche Bedingungen · {}", forecast.site.name),
                format!("Condiciones por hora · {}", forecast.site.name),
            ],
            summaries: [
                format!("{count} hourly record(s) for {date}."),
                format!("{count} Stundenwerte für {date}."),
                format!("{count} registro(s) horarios para {date}."),
            ],
        },
        None,
        data,
    ))
}

fn task_requirements(args: &Value, ctx: &ToolContext<'_>) -> Result<ToolExecutionOutput, String> {
    let task = task_arg(args, ctx, true)?;
    let working_hours = effective_working_hours(task, ctx.eval_options);
    let mut rationales = default_rationales(task);
    for (key, rationale) in &task.rationales {
        rationales.insert(key.clone(), rationale.clone());
    }
    let data = json!({
        "task": task.id.slug(), "task_name": task.name, "role": task.role,
        "priority": task.priority, "min_consecutive_hours": task.min_consecutive_hours.unwrap_or(8),
        "working_hours": working_hours,
        "working_hours_local": working_hours
            .map(|hours| format!("{:02}:00–{:02}:00", hours.start_hour, hours.end_hour)),
        "thresholds": task.thresholds, "rationales": rationales,
    });
    let count = rationale_count(task);
    Ok(success(
        "task_requirements",
        LocalizedText {
            titles: [
                format!("Requirements · {}", task.name),
                format!("Anforderungen · {}", task.name),
                format!("Requisitos · {}", task.name),
            ],
            summaries: [
                format!("{count} configured hazard threshold(s)."),
                format!("{count} konfigurierte Gefahren-Schwellenwerte."),
                format!("{count} umbral(es) de peligro configurado(s)."),
            ],
        },
        None,
        data,
    ))
}

fn safety_guidance(args: &Value, ctx: &ToolContext<'_>) -> Result<ToolExecutionOutput, String> {
    let hazard = string_arg(args, "hazard")?.ok_or("missing required argument: hazard")?;
    let locale = string_arg(args, "locale")?
        .map(parse_locale)
        .transpose()?
        .unwrap_or(ctx.locale);
    let category = hazard_category(hazard);
    let (rules, disclaimer) = guidance(category, locale);
    Ok(ToolExecutionOutput {
        tool_name: "safety_guidance".into(),
        ok: true,
        title_en: format!("Safety guidance · {hazard}"),
        title_de: format!("Sicherheitshinweise · {hazard}"),
        title_es: format!("Guía de seguridad · {hazard}"),
        summary_en: rules.first().cloned().unwrap_or_default(),
        summary_de: rules.first().cloned().unwrap_or_default(),
        summary_es: rules.first().cloned().unwrap_or_default(),
        verdict: None,
        data: json!({"hazard":hazard, "rules":rules, "disclaimer":disclaimer, "locale":locale}),
    })
}

fn task_arg<'data>(
    args: &Value,
    ctx: &ToolContext<'data>,
    required: bool,
) -> Result<&'data TaskSpec, String> {
    let slug = string_arg(args, "task")?.map(str::to_owned);
    let task_id = match slug {
        Some(slug) => ctx
            .tasks
            .find_by_slug(&slug)
            .ok_or_else(|| format!("unknown task: {slug}"))?,
        None if required => return Err("missing required argument: task".into()),
        None => ctx
            .tasks
            .find(ctx.default_task_id)
            .ok_or_else(|| format!("unknown default task: {}", ctx.default_task_id.slug()))?,
    };
    Ok(task_id)
}

fn forecast_arg<'data>(
    ctx: &ToolContext<'data>,
    site_id: &str,
) -> Result<&'data ForecastSeries, String> {
    ctx.forecasts
        .get(site_id)
        .ok_or_else(|| format!("no forecast available for site {site_id}"))
}

fn string_arg<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) if !value.trim().is_empty() => Ok(Some(value.trim())),
        Some(Value::String(_)) => Err(format!("{key} must not be empty")),
        Some(_) => Err(format!("{key} must be a string")),
    }
}

fn usize_arg(args: &Value, key: &str) -> Result<Option<usize>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .and_then(|number| usize::try_from(number).ok())
            .map(Some)
            .ok_or_else(|| format!("{key} must be a non-negative integer")),
    }
}

fn date_arg(args: &Value, key: &str, default: NaiveDate) -> Result<NaiveDate, String> {
    let Some(value) = string_arg(args, key)? else {
        return Ok(default);
    };
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .map_err(|error| format!("invalid {key} date {value:?}: {error}"))
}

fn parse_hour(value: &Value, key: &str) -> Result<u32, String> {
    let maximum = if key == "end" { 24 } else { 23 };
    if let Some(hour) = value.as_u64() {
        if hour <= maximum {
            return Ok(hour as u32);
        }
        return Err(format!("{key} hour must be from 0 through {maximum}"));
    }
    let Some(text) = value.as_str() else {
        return Err(format!("{key} must be an integer hour or HH:MM string"));
    };
    if key == "end" && text == "24:00" {
        return Ok(24);
    }
    let time = NaiveTime::parse_from_str(text, "%H:%M")
        .map_err(|_| format!("invalid {key} time {text:?}; expected HH:MM"))?;
    if time.minute() != 0 {
        return Err(format!("{key} must be on a whole hour"));
    }
    Ok(time.hour())
}

fn parse_locale(text: &str) -> Result<LocaleCode, String> {
    match text.to_ascii_lowercase().as_str() {
        "en" => Ok(LocaleCode::En),
        "de" => Ok(LocaleCode::De),
        "es" => Ok(LocaleCode::Es),
        _ => Err(format!("unsupported locale: {text}")),
    }
}

fn planned_day(date: NaiveDate) -> Result<PlannedPeriod, String> {
    Ok(PlannedPeriod {
        start: date.and_hms_opt(8, 0, 0).ok_or("date is out of range")?,
        end: date.and_hms_opt(16, 0, 0).ok_or("date is out of range")?,
    })
}

struct LocalizedText {
    titles: [String; 3],
    summaries: [String; 3],
}

fn success(
    name: &str,
    text: LocalizedText,
    verdict: Option<Action>,
    data: Value,
) -> ToolExecutionOutput {
    ToolExecutionOutput {
        tool_name: name.into(),
        ok: true,
        title_en: text.titles[0].clone(),
        title_de: text.titles[1].clone(),
        title_es: text.titles[2].clone(),
        summary_en: text.summaries[0].clone(),
        summary_de: text.summaries[1].clone(),
        summary_es: text.summaries[2].clone(),
        verdict,
        data,
    }
}

fn failure(name: &str, error: String, locale: LocaleCode) -> ToolExecutionOutput {
    let summary = match locale {
        LocaleCode::En => format!("Tool error: {error}"),
        LocaleCode::De => format!("Werkzeugfehler: {error}"),
        LocaleCode::Es => format!("Error de herramienta: {error}"),
    };
    ToolExecutionOutput {
        tool_name: name.to_owned(),
        ok: false,
        title_en: "Tool error".into(),
        title_de: "Werkzeugfehler".into(),
        title_es: "Error de herramienta".into(),
        summary_en: format!("Tool error: {error}"),
        summary_de: if locale == LocaleCode::De {
            summary.clone()
        } else {
            format!("Werkzeugfehler: {error}")
        },
        summary_es: if locale == LocaleCode::Es {
            summary
        } else {
            format!("Error de herramienta: {error}")
        },
        verdict: None,
        data: json!({"error":error}),
    }
}

fn window_json(window: &TimeWindow) -> Value {
    json!({
        "date":window.start.date(), "weekday":window.start.format("%A").to_string(),
        "start":window.start, "end":window.end,
        "hours":window.hours, "has_warn":window.has_warn, "warn_metrics":window.warn_metrics,
    })
}

fn assessment_titles(
    task: &TaskSpec,
    date: NaiveDate,
    start: u32,
    end: u32,
) -> (String, String, String) {
    let [en, de, es] = [LocaleCode::En, LocaleCode::De, LocaleCode::Es]
        .map(|locale| task_and_day(&task.id, &task.name, date, locale));
    (
        format!("Checked {} {start:02}–{end:02} {}", en.1, en.0),
        format!("Geprüft {} {start:02}–{end:02} {}", de.1, de.0),
        format!("Consultado {} {start:02}–{end:02} {}", es.1, es.0),
    )
}

/// What one `assess_task` call checked, for its verdict line.
struct CheckedPeriod {
    date: NaiveDate,
    start: u32,
    end: u32,
    /// The go window the engine found, when there is one.
    window: Option<(NaiveDateTime, NaiveDateTime)>,
    hours_with_data: usize,
    beyond_planning_horizon: bool,
    horizon_hours: usize,
    forecast_end: Option<NaiveDateTime>,
}

/// A verdict line's parts, for the app to lay out: the same deterministic
/// facts as [`verdict_parts`]' line, never the model's words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerdictCard {
    /// `None` when there is no verdict: no forecast for the period, or the
    /// period lies past the role's planning horizon.
    pub action: Option<Action>,
    /// A go with cautions.
    pub caution: bool,
    /// The verdict in words ("Go with caution", "Warten", "Keine Prognose").
    pub status: String,
    /// The task's short name in the locale.
    pub task: String,
    /// The day and date ("Thu 2026-12-03").
    pub day: String,
    /// The hours the verdict holds for ("08:00–14:00").
    pub window: String,
    /// What else the line says: the period checked when the window is
    /// narrower, or where the forecast ends.
    pub note: Option<String>,
    /// A recommendation the Copilot made and the engine verified.
    #[serde(default)]
    pub recommended: bool,
}

/// One deterministic verdict, as a card and as a line, for example
/// "Wait · Blade repair · Thu 2026-12-03 15:00–18:00". The Copilot shows these above the
/// model's text, so the verdict wording never comes from the model. A go that holds only
/// inside a shorter window names that window, and a period the forecast does not reach says
/// so instead of giving a verdict.
fn verdict_parts(
    locale: LocaleCode,
    action: Action,
    caution: bool,
    task_id: &TaskId,
    task_name: &str,
    checked: &CheckedPeriod,
) -> (VerdictCard, String) {
    let (full_task, day_name) = task_and_day(task_id, task_name, checked.date, locale);
    let day = format!("{day_name} {}", checked.date);
    let period = format!("{:02}:00–{:02}:00", checked.start, checked.end);
    let card = |action, status: String, window: String, note: Option<String>| VerdictCard {
        action,
        caution: action == Some(Action::Go) && caution,
        status,
        task: short_task_name(task_id, task_name, locale),
        day: day.clone(),
        window,
        note,
        recommended: false,
    };
    if checked.hours_with_data == 0 {
        let ends = checked
            .forecast_end
            .map(|end| end.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_else(|| "-".into());
        let (label, ends_label) = match locale {
            LocaleCode::En => ("No forecast", "forecast ends"),
            LocaleCode::De => ("Keine Prognose", "Prognose endet"),
            LocaleCode::Es => ("Sin pronóstico", "el pronóstico termina"),
        };
        let note = format!("{ends_label} {ends}");
        let line = format!("{label} · {full_task} · {day} {period} ({note})");
        return (card(None, label.to_owned(), period, Some(note)), line);
    }
    if checked.beyond_planning_horizon {
        let hours = checked.horizon_hours;
        let label = match locale {
            LocaleCode::En => format!("Beyond the {hours} h planning view"),
            LocaleCode::De => format!("Außerhalb der {hours}-h-Planungssicht"),
            LocaleCode::Es => format!("Fuera de la vista de planificación de {hours} h"),
        };
        let line = format!("{label} · {full_task} · {day} {period}");
        return (card(None, label, period, None), line);
    }
    let verdict = match (locale, action, caution) {
        (LocaleCode::En, Action::Go, false) => "Go",
        (LocaleCode::En, Action::Go, true) => "Go with caution",
        (LocaleCode::En, Action::Delay, _) => "Wait",
        (LocaleCode::En, Action::NoGo, _) => "No-go",
        (LocaleCode::De, Action::Go, false) => "Freigabe",
        (LocaleCode::De, Action::Go, true) => "Freigabe mit Vorsicht",
        (LocaleCode::De, Action::Delay, _) => "Warten",
        (LocaleCode::De, Action::NoGo, _) => "Stopp",
        (LocaleCode::Es, Action::Go, false) => "Adelante",
        (LocaleCode::Es, Action::Go, true) => "Adelante con precaución",
        (LocaleCode::Es, Action::Delay, _) => "Esperar",
        (LocaleCode::Es, Action::NoGo, _) => "Detener",
    };
    let hour = |time: NaiveDateTime| {
        if time.date() > checked.date {
            24
        } else {
            time.hour()
        }
    };
    let narrower = checked.window.filter(|(start, end)| {
        action == Action::Go && (hour(*start), hour(*end)) != (checked.start, checked.end)
    });
    match narrower {
        Some((start, end)) => {
            let (only, of) = match locale {
                LocaleCode::En => ("only", "checked"),
                LocaleCode::De => ("nur", "geprüft"),
                LocaleCode::Es => ("solo", "consultado"),
            };
            let window = format!("{:02}:00–{:02}:00", hour(start), hour(end));
            let note = format!("{of} {period}");
            let line = format!("{verdict} · {full_task} · {day} {window} {only} ({note})");
            (
                card(Some(action), verdict.to_owned(), window, Some(note)),
                line,
            )
        }
        None => {
            let line = format!("{verdict} · {full_task} · {day} {period}");
            (card(Some(action), verdict.to_owned(), period, None), line)
        }
    }
}

/// The verdict card of an `assess_task` result, from the data it returned.
pub fn verdict_card_from_assessment(data: &Value, locale: LocaleCode) -> Option<VerdictCard> {
    fn field<T: serde::de::DeserializeOwned>(data: &Value, key: &str) -> Option<T> {
        serde_json::from_value(data.get(key)?.clone()).ok()
    }
    let date: NaiveDate = field(data, "date")?;
    let planned_start: NaiveDateTime = field(data, "planned_start")?;
    let planned_end: NaiveDateTime = field(data, "planned_end")?;
    let action: Action = field(data, "action")?;
    let risk: RiskLevel = field(data, "risk_level")?;
    let task_id = TaskId::from_slug(data.get("task")?.as_str()?)?;
    let task_name = data.get("task_name")?.as_str()?;
    let window = data
        .get("recommended_window")
        .and_then(|window| Some((field(window, "start")?, field(window, "end")?)));
    let end = if planned_end.date() > date {
        24
    } else {
        planned_end.hour()
    };
    let checked = CheckedPeriod {
        date,
        start: planned_start.hour(),
        end,
        window,
        hours_with_data: field(data, "forecast_hours_in_period")?,
        beyond_planning_horizon: field(data, "beyond_planning_horizon").unwrap_or(false),
        horizon_hours: field(data, "planning_horizon_hours").unwrap_or(24),
        forecast_end: field(data, "forecast_ends"),
    };
    let caution = action == Action::Go && risk != RiskLevel::Low;
    Some(verdict_parts(locale, action, caution, &task_id, task_name, &checked).0)
}

/// The task's full name and the weekday, in the locale.
fn task_and_day(
    task_id: &TaskId,
    task_name: &str,
    date: NaiveDate,
    locale: LocaleCode,
) -> (String, String) {
    let index = date.weekday().num_days_from_monday() as usize;
    let localized = |de: &str, es: &str| match locale {
        LocaleCode::En => task_name.to_owned(),
        LocaleCode::De => de.to_owned(),
        LocaleCode::Es => es.to_owned(),
    };
    let name = match task_id {
        TaskId::SiteAccess => localized("Standortzugang", "Acceso al sitio"),
        TaskId::MajorCorrectiveMaintenance => {
            localized("Große Instandsetzung", "Mantenimiento correctivo mayor")
        }
        TaskId::CraneOperation => localized("Kranbetrieb", "Operación de grúa"),
        TaskId::BladeReplacement => localized("Rotorblattaustausch", "Sustitución de pala"),
        TaskId::BladeDelaminationRepair => localized("Rotorblattreparatur", "Reparación de pala"),
        TaskId::TowerNacelleInspection => localized(
            "Turm- und Gondelinspektion",
            "Inspección de torre y góndola",
        ),
        TaskId::Custom(_) => task_name.to_owned(),
    };
    let day = match locale {
        LocaleCode::En => date.format("%a").to_string(),
        LocaleCode::De => ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"][index].to_owned(),
        LocaleCode::Es => ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"][index].to_owned(),
    };
    (name, day)
}

/// A short task name for cards: English uses the short label.
fn short_task_name(task_id: &TaskId, task_name: &str, locale: LocaleCode) -> String {
    match (locale, task_id) {
        (_, TaskId::Custom(_)) => task_name.to_owned(),
        (LocaleCode::En, id) => id.short_label().to_owned(),
        _ => task_and_day(task_id, task_name, NaiveDate::MIN, locale).0,
    }
}

fn compare_rank(report: &AssessmentReport) -> (u8, u8) {
    match report.action {
        Action::Go => (
            0,
            match report.risk_level {
                RiskLevel::Low => 0,
                _ => 1,
            },
        ),
        Action::Delay => (1, 0),
        Action::NoGo => (2, 0),
    }
}

fn max_wind(report: &AssessmentReport) -> f64 {
    report
        .hourly
        .iter()
        .flat_map(|hour| hour.checks.iter())
        .filter(|check| {
            matches!(
                check.metric,
                MetricKind::WindSpeedMs | MetricKind::WindGustMs
            )
        })
        .map(|check| check.actual)
        .fold(0.0_f64, f64::max)
}

fn requested_metrics(
    args: &Value,
    forecast: &ForecastSeries,
    task: &TaskSpec,
) -> Result<Vec<String>, String> {
    if let Some(raw) = args.get("metrics") {
        let values = raw
            .as_array()
            .ok_or("metrics must be an array of metric names")?;
        let mut names = Vec::with_capacity(values.len());
        for value in values {
            let name = value
                .as_str()
                .ok_or("each metrics[] item must be a string")?;
            if !names.iter().any(|existing| existing == name) {
                names.push(name.to_owned());
            }
        }
        return Ok(names);
    }
    let mut names: Vec<_> = STANDARD_METRICS
        .iter()
        .map(|metric| metric.canonical_field().to_owned())
        .collect();
    let extras: BTreeSet<_> = forecast
        .hours
        .iter()
        .flat_map(|hour| hour.extra.keys().cloned())
        .chain(task.thresholds.extra.keys().cloned())
        .collect();
    names.extend(extras);
    Ok(names)
}

fn hour_json(hour: &HourlyWeather, task: &TaskSpec, metrics: &[String]) -> Value {
    let mut values = serde_json::Map::new();
    let mut statuses = serde_json::Map::new();
    let mut exceeded = Vec::new();
    let mut warn = Vec::new();
    let mut missing = Vec::new();
    for name in metrics {
        let actual = metric_value(name, hour);
        let is_missing = hour
            .missing_fields
            .iter()
            .any(|field| field == "all" || field == name);
        if is_missing || actual.is_none() {
            values.insert(name.clone(), Value::Null);
            statuses.insert(name.clone(), json!("missing"));
            if is_missing || threshold_for(name, &task.thresholds).is_some() {
                missing.push(name.clone());
            }
            continue;
        }
        let actual = actual.unwrap_or_default();
        values.insert(name.clone(), json!(actual));
        if let Some(bound) = threshold_for(name, &task.thresholds) {
            let status = threshold_status(actual, bound);
            statuses.insert(name.clone(), json!(status));
            match status {
                MetricStatus::Exceeded => exceeded.push(name.clone()),
                MetricStatus::Warn => warn.push(name.clone()),
                MetricStatus::Ok => {}
            }
        }
    }
    json!({
        "time":hour.local_time, "suitable":evaluate_hour(hour, task).suitable,
        "values":values, "statuses":statuses, "exceeded":exceeded, "warn":warn, "missing":missing,
    })
}

/// Per-metric evidence inside `planned`: every metric that exceeds or nears its limit,
/// with its worst value, the hour it occurs and how many hours exceed the limit.
fn planned_period_findings(
    forecast: &ForecastSeries,
    task: &TaskSpec,
    planned: PlannedPeriod,
) -> Vec<Value> {
    let hours: Vec<&HourlyWeather> = forecast
        .hours
        .iter()
        .filter(|hour| hour.local_time >= planned.start && hour.local_time < planned.end)
        .collect();
    let names = STANDARD_METRICS
        .iter()
        .map(|metric| metric.canonical_field().to_owned())
        .chain(task.thresholds.extra.keys().cloned());
    let mut findings = Vec::new();
    for name in names {
        let Some(bound) = threshold_for(&name, &task.thresholds) else {
            continue;
        };
        let lower_is_worse = match bound {
            BoundRef::Standard(metric, _) => metric.is_lower_bound(),
            BoundRef::Extra(bound) => bound.direction == ThresholdDirection::Min,
        };
        let mut worst: Option<(f64, &HourlyWeather)> = None;
        let mut exceeded_hours = Vec::new();
        for hour in &hours {
            let missing = hour
                .missing_fields
                .iter()
                .any(|field| field == "all" || *field == name);
            let Some(actual) = metric_value(&name, hour).filter(|_| !missing) else {
                continue;
            };
            if threshold_status(actual, bound) == MetricStatus::Exceeded {
                exceeded_hours.push(hour.local_time);
            }
            let is_worse = worst.is_none_or(|(current, _)| {
                if lower_is_worse {
                    actual < current
                } else {
                    actual > current
                }
            });
            if is_worse {
                worst = Some((actual, hour));
            }
        }
        let Some((actual, hour)) = worst else {
            continue;
        };
        let status = threshold_status(actual, bound);
        if status == MetricStatus::Ok {
            continue;
        }
        let limit = match bound {
            BoundRef::Standard(_, bound) => bound.limit,
            BoundRef::Extra(bound) => bound.limit,
        };
        // Positive: room left before the limit; zero or negative: at or past the limit.
        let margin = if lower_is_worse {
            actual - limit
        } else {
            limit - actual
        };
        let mut finding = threshold_json(&name, &task.thresholds);
        if let Value::Object(fields) = &mut finding {
            let margin = (margin * 100.0).round() / 100.0;
            fields.insert("margin_to_limit".into(), json!(margin));
            if margin <= 0.0 {
                fields.insert("over_limit_by".into(), json!(-margin));
            }
            fields.insert("metric".into(), json!(name));
            fields.insert("status".into(), json!(status));
            fields.insert("worst_value".into(), json!(actual));
            fields.insert("worst_hour".into(), json!(hour.local_time));
            fields.insert("first_exceeded_hour".into(), json!(exceeded_hours.first()));
            fields.insert("hours_exceeded".into(), json!(exceeded_hours.len()));
        }
        findings.push((status, finding));
    }
    findings.sort_by_key(|(status, _)| std::cmp::Reverse(*status as u8));
    findings.into_iter().map(|(_, finding)| finding).collect()
}

fn metric_value(name: &str, hour: &HourlyWeather) -> Option<f64> {
    let metric = STANDARD_METRICS
        .iter()
        .find(|metric| name == metric.canonical_field());
    if let Some(metric) = metric {
        return Some(match metric {
            MetricKind::WindSpeedMs => hour.wind_speed_ms,
            MetricKind::WindGustMs => hour.wind_gust_ms,
            MetricKind::LightningProbabilityPct => hour.lightning_probability_pct,
            MetricKind::PrecipitationMmH => hour.precipitation_mm_h,
            MetricKind::TemperatureMinC | MetricKind::TemperatureMaxC => hour.temperature_2m_c,
            MetricKind::RelativeHumidityPct => hour.relative_humidity_pct,
            MetricKind::VisibilityMinM => hour.visibility_m?,
            MetricKind::SnowfallCmH => hour.snowfall_cm_h?,
        });
    }
    hour.extra.get(name).copied()
}

#[derive(Clone, Copy)]
enum BoundRef<'a> {
    Standard(MetricKind, ThresholdBound),
    Extra(&'a ExtraThresholdBound),
}

fn threshold_for<'a>(name: &str, thresholds: &'a TaskThresholds) -> Option<BoundRef<'a>> {
    STANDARD_METRICS
        .iter()
        .find(|metric| name == metric.canonical_field())
        .and_then(|metric| {
            standard_bound(*metric, thresholds).map(|bound| BoundRef::Standard(*metric, bound))
        })
        .or_else(|| thresholds.extra.get(name).map(BoundRef::Extra))
}

fn standard_bound(metric: MetricKind, thresholds: &TaskThresholds) -> Option<ThresholdBound> {
    match metric {
        MetricKind::WindSpeedMs => thresholds.wind_speed_ms,
        MetricKind::WindGustMs => thresholds.wind_gust_ms,
        MetricKind::LightningProbabilityPct => thresholds.lightning_probability_pct,
        MetricKind::PrecipitationMmH => thresholds.precipitation_mm_h,
        MetricKind::TemperatureMinC => thresholds.temperature_min_c,
        MetricKind::TemperatureMaxC => thresholds.temperature_max_c,
        MetricKind::RelativeHumidityPct => thresholds.relative_humidity_pct,
        MetricKind::VisibilityMinM => thresholds.visibility_min_m,
        MetricKind::SnowfallCmH => thresholds.snowfall_cm_h,
    }
}

fn threshold_status(actual: f64, bound: BoundRef<'_>) -> MetricStatus {
    match bound {
        BoundRef::Standard(metric, bound) => {
            let warn = bound.effective_warn(metric);
            let (exceeded, warning) = if metric.is_lower_bound() {
                (actual <= bound.limit, actual <= warn)
            } else {
                (actual >= bound.limit, actual >= warn)
            };
            if exceeded {
                MetricStatus::Exceeded
            } else if warning {
                MetricStatus::Warn
            } else {
                MetricStatus::Ok
            }
        }
        BoundRef::Extra(bound) => {
            let warn = bound.effective_warn();
            let (exceeded, warning) = match bound.direction {
                ThresholdDirection::Max => (actual >= bound.limit, actual >= warn),
                ThresholdDirection::Min => (actual <= bound.limit, actual <= warn),
            };
            if exceeded {
                MetricStatus::Exceeded
            } else if warning {
                MetricStatus::Warn
            } else {
                MetricStatus::Ok
            }
        }
    }
}

fn threshold_json(name: &str, thresholds: &TaskThresholds) -> Value {
    match threshold_for(name, thresholds) {
        Some(BoundRef::Standard(metric, bound)) => {
            json!({"limit":bound.limit, "warn":bound.effective_warn(metric), "unit":metric.unit(), "direction":if metric.is_lower_bound(){"min"}else{"max"}})
        }
        Some(BoundRef::Extra(bound)) => {
            json!({"limit":bound.limit, "warn":bound.effective_warn(), "unit":bound.unit, "direction":bound.direction})
        }
        None => Value::Null,
    }
}

fn default_rationales(task: &TaskSpec) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    for metric in STANDARD_METRICS {
        if standard_bound(metric, &task.thresholds).is_some() {
            result.insert(
                metric.canonical_field().to_owned(),
                rationale(metric).to_owned(),
            );
        }
    }
    for (name, bound) in &task.thresholds.extra {
        result.insert(name.clone(), format!("Keep {name} within the configured {} threshold{} to reduce task-specific exposure.", if bound.direction == ThresholdDirection::Max { "maximum" } else { "minimum" }, bound.unit.as_deref().map_or(String::new(), |unit| format!(" ({unit})"))));
    }
    result
}

fn rationale(metric: MetricKind) -> &'static str {
    match metric {
        MetricKind::WindSpeedMs => {
            "Strong sustained wind increases fall and handling risks during elevated work."
        }
        MetricKind::WindGustMs => {
            "Gusts can destabilize suspended loads, cranes, blades, and workers at height."
        }
        MetricKind::LightningProbabilityPct => {
            "Lightning can cause fatal electrocution on exposed, conductive towers and turbine structures."
        }
        MetricKind::PrecipitationMmH => {
            "Rain wets ladders and blades, increasing slip risk and exposing electrical equipment to moisture."
        }
        MetricKind::TemperatureMinC => {
            "Cold impairs dexterity and may prevent safe handling or resin curing."
        }
        MetricKind::TemperatureMaxC => {
            "High heat increases heat-stress risk and can affect materials and curing conditions."
        }
        MetricKind::RelativeHumidityPct => {
            "High humidity can prevent composite resin from curing to its required specification."
        }
        MetricKind::VisibilityMinM => {
            "Poor visibility makes turbine access, vehicle movement, and crane signaling less reliable."
        }
        MetricKind::SnowfallCmH => {
            "Snow degrades traction on access routes and elevated work surfaces."
        }
    }
}

fn rationale_count(task: &TaskSpec) -> usize {
    default_rationales(task).len()
}

#[derive(Clone, Copy)]
enum HazardCategory {
    Lightning,
    Wind,
    Precipitation,
    Temperature,
    Icing,
    Visibility,
    General,
}

fn hazard_category(hazard: &str) -> HazardCategory {
    let text = hazard.to_lowercase();
    if ["lightning", "thunderstorm", "blitz", "rayos"]
        .iter()
        .any(|term| text.contains(term))
    {
        HazardCategory::Lightning
    } else if ["wind", "gust", "böen", "viento"]
        .iter()
        .any(|term| text.contains(term))
    {
        HazardCategory::Wind
    } else if ["precipitation", "rain", "humidity", "regen", "lluvia"]
        .iter()
        .any(|term| text.contains(term))
    {
        HazardCategory::Precipitation
    } else if [
        "temperature",
        "cold",
        "heat",
        "kälte",
        "hitze",
        "frío",
        "calor",
    ]
    .iter()
    .any(|term| text.contains(term))
    {
        HazardCategory::Temperature
    } else if ["icing", "snow", "eis", "nieve"]
        .iter()
        .any(|term| text.contains(term))
    {
        HazardCategory::Icing
    } else if ["visibility", "fog", "sicht", "niebla"]
        .iter()
        .any(|term| text.contains(term))
    {
        HazardCategory::Visibility
    } else {
        HazardCategory::General
    }
}

fn guidance(category: HazardCategory, locale: LocaleCode) -> (Vec<String>, &'static str) {
    let rules = match (category, locale) {
        (HazardCategory::Lightning, LocaleCode::En) => vec!["Use the 30/30 rule: if flash-to-bang is 30 seconds or less, seek grounded shelter immediately; wait at least 30 minutes after the last thunder before resuming.".into(), "Stay off turbines, towers, and cranes; keep clear of conductive structures and grounded leads.".into()],
        (HazardCategory::Lightning, LocaleCode::De) => vec!["30/30-Regel: Bei höchstens 30 Sekunden zwischen Blitz und Donner sofort geerdeten Schutz aufsuchen; nach dem letzten Donner mindestens 30 Minuten warten.".into(), "Turbinen, Türme und Krane verlassen; Abstand zu leitfähigen Strukturen und geerdeten Leitungen halten.".into()],
        (HazardCategory::Lightning, LocaleCode::Es) => vec!["Regla 30/30: si transcurren 30 segundos o menos entre relámpago y trueno, busque refugio conectado a tierra; espere al menos 30 minutos tras el último trueno.".into(), "Aléjese de turbinas, torres y grúas, así como de estructuras conductoras y cables conectados a tierra.".into()],
        (HazardCategory::Wind, LocaleCode::En) => vec!["Stop rope access and suspended lifts before wind reaches the task limit; secure tools, hatches, and tag lines.".into(), "Avoid blade-pitch maneuvers during gusty conditions.".into()],
        (HazardCategory::Wind, LocaleCode::De) => vec!["Seilzugang und schwebende Lasten vor Erreichen des Grenzwerts stoppen; Werkzeuge, Luken und Leinen sichern.".into(), "Rotorblatt-Verstellmanöver bei böigem Wind vermeiden.".into()],
        (HazardCategory::Wind, LocaleCode::Es) => vec!["Detenga el acceso por cuerda y las cargas suspendidas antes del límite; asegure herramientas, escotillas y cabos guía.".into(), "Evite maniobras de paso de palas con rachas fuertes.".into()],
        (HazardCategory::Precipitation, LocaleCode::En) => vec!["Control slip and fall exposure on ladders and blades; protect electrical cabinets from moisture.".into(), "Stop composite or resin curing when humidity or surface moisture exceeds the material specification.".into()],
        (HazardCategory::Precipitation, LocaleCode::De) => vec!["Rutsch- und Absturzgefahr auf Leitern und Rotorblättern kontrollieren; Schaltschränke vor Feuchtigkeit schützen.".into(), "Verbund- oder Harzaushärtung stoppen, wenn Luftfeuchte oder Nässe die Materialspezifikation überschreitet.".into()],
        (HazardCategory::Precipitation, LocaleCode::Es) => vec!["Controle el riesgo de resbalones y caídas en escaleras y palas; proteja los armarios eléctricos de la humedad.".into(), "Detenga el curado de resina o compuestos si la humedad supera la especificación del material.".into()],
        (HazardCategory::Temperature, LocaleCode::En) => vec!["In cold conditions monitor wind chill and dexterity, and respect the resin's minimum curing temperature.".into(), "In heat, provide hydration and shaded rest intervals and watch for heat-stress symptoms.".into()],
        (HazardCategory::Temperature, LocaleCode::De) => vec!["Bei Kälte Windchill und Fingerfertigkeit beachten und die Mindesttemperatur für Harzaushärtung einhalten.".into(), "Bei Hitze Flüssigkeit, Pausen im Schatten und Anzeichen von Hitzestress überwachen.".into()],
        (HazardCategory::Temperature, LocaleCode::Es) => vec!["Con frío, vigile la sensación térmica y la destreza; respete la temperatura mínima de curado de la resina.".into(), "Con calor, planifique hidratación y descansos a la sombra y vigile el estrés térmico.".into()],
        (HazardCategory::Icing, LocaleCode::En) => vec!["Establish a blade ice-throw exclusion zone and stay clear upwind and downwind of rotating blades.".into(), "Inspect walkways and ladders for ice before climbing.".into()],
        (HazardCategory::Icing, LocaleCode::De) => vec!["Sperrbereich gegen Eiswurf einrichten und sich bei drehenden Rotorblättern aus dem Lee- und Luvbereich fernhalten.".into(), "Laufwege und Leitern vor dem Aufstieg auf Eis prüfen.".into()],
        (HazardCategory::Icing, LocaleCode::Es) => vec!["Establezca una zona de exclusión por proyección de hielo y aléjese a barlovento y sotavento de las palas giratorias.".into(), "Revise pasarelas y escaleras por hielo antes de subir.".into()],
        (HazardCategory::Visibility, LocaleCode::En) => vec!["Halt crane lifts if the operator loses visual contact with the load or signaler.".into(), "Keep vehicle beacons on and maintain radio check-ins.".into()],
        (HazardCategory::Visibility, LocaleCode::De) => vec!["Kranhübe stoppen, wenn die Sichtverbindung zwischen Bediener, Last oder Einweiser abbricht.".into(), "Fahrzeugwarnleuchten einschalten und Funkmeldungen einhalten.".into()],
        (HazardCategory::Visibility, LocaleCode::Es) => vec!["Detenga las maniobras de grúa si el operador pierde el contacto visual con la carga o el señalista.".into(), "Mantenga las balizas de vehículos encendidas y las comunicaciones por radio.".into()],
        (HazardCategory::General, LocaleCode::En) => vec!["Identify the site-specific hazard, pause exposed work when controls are uncertain, and escalate to the supervisor.".into()],
        (HazardCategory::General, LocaleCode::De) => vec!["Gefahr vor Ort feststellen, exponierte Arbeiten bei unklaren Schutzmaßnahmen pausieren und die Standortleitung informieren.".into()],
        (HazardCategory::General, LocaleCode::Es) => vec!["Identifique el peligro del emplazamiento, pause el trabajo expuesto si los controles no están claros e informe al responsable.".into()],
    };
    let disclaimer = match locale {
        LocaleCode::En => {
            "Always follow on-site procedures, permit-to-work rules, and supervisor instructions."
        }
        LocaleCode::De => {
            "Es gelten stets die örtlichen Arbeits- und Sicherheitsvorschriften sowie Weisungen der Standortleitung."
        }
        LocaleCode::Es => {
            "Siga siempre los procedimientos del emplazamiento, los permisos de trabajo y las instrucciones del responsable."
        }
    };
    (rules, disclaimer)
}
