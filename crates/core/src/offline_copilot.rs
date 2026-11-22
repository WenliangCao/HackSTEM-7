use chrono::{Duration, NaiveDate, NaiveDateTime, NaiveTime};
use serde_json::{Value, json};

use crate::agent::{AgentConversation, CopilotReply, CopilotToolRecord};
use crate::model::{Action, LocaleCode, PlannedPeriod, TaskId, WhatIfIntentKind};
use crate::offline_advisor;
use crate::offline_intent;
use crate::tool_types::ToolExecutionOutput;
use crate::tools::{ToolContext, VerdictCard, execute_tool, verdict_card_from_assessment};
use crate::what_if;

fn verdict_lines_from_records(records: &[CopilotToolRecord]) -> Vec<String> {
    let mut lines = Vec::new();
    for record in records
        .iter()
        .filter(|record| record.ok && record.tool_name == "assess_task")
    {
        if !lines.contains(&record.summary) {
            lines.push(record.summary.clone());
        }
    }
    lines
}

fn verdict_cards_from_records(
    records: &[CopilotToolRecord],
    locale: LocaleCode,
) -> Vec<VerdictCard> {
    let mut seen = Vec::new();
    let mut cards = Vec::new();
    for record in records
        .iter()
        .filter(|record| record.ok && record.tool_name == "assess_task")
    {
        if !seen.contains(&&record.summary) {
            seen.push(&record.summary);
            cards.extend(verdict_card_from_assessment(&record.data, locale));
        }
    }
    cards
}

pub fn format_offline_reply_from_tools(
    locale: LocaleCode,
    records: &[CopilotToolRecord],
    fallback_reason: Option<String>,
) -> CopilotReply {
    let verdict = records.iter().rev().find_map(|record| record.verdict);
    let text = if records.is_empty() {
        match locale { LocaleCode::En => "I couldn't verify this request from deterministic tool results.", LocaleCode::De => "Ich konnte die Anfrage nicht anhand deterministischer Werkzeugergebnisse verifizieren.", LocaleCode::Es => "No pude verificar esta solicitud con resultados deterministas de herramientas." }.to_owned()
    } else {
        records
            .iter()
            .map(|record| record.summary.clone())
            .collect::<Vec<_>>()
            .join("\n")
    };
    build_offline_reply(locale, text, verdict, records.to_vec(), fallback_reason)
}

fn build_offline_reply(
    locale: LocaleCode,
    text: String,
    verdict: Option<Action>,
    tool_calls: Vec<CopilotToolRecord>,
    fallback_reason: Option<String>,
) -> CopilotReply {
    let verdict_lines = verdict_lines_from_records(&tool_calls);
    let verdict_cards = verdict_cards_from_records(&tool_calls, locale);
    let text = with_verdict_lines(text, &verdict_lines);
    let source_label = match locale {
        LocaleCode::En => "Offline advisor",
        LocaleCode::De => "Offline-Berater",
        LocaleCode::Es => "Asesor sin conexión",
    }
    .to_owned();
    CopilotReply {
        text,
        source_label,
        verdict,
        verdict_lines,
        verdict_cards,
        tool_calls,
        fell_back_offline: true,
        fallback_reason,
    }
}

fn with_verdict_lines(text: String, verdict_lines: &[String]) -> String {
    if verdict_lines.is_empty() {
        return text;
    }
    let body = text
        .lines()
        .filter(|line| !verdict_lines.iter().any(|verdict| verdict == line))
        .collect::<Vec<_>>()
        .join("\n");
    let verdict_text = verdict_lines.join("\n");
    if body.is_empty() {
        verdict_text
    } else {
        format!("{verdict_text}\n\n{body}")
    }
}

/// Converts a tool output into the UI-facing record shape.
pub fn record_tool_output(
    id: String,
    arguments: Value,
    output: ToolExecutionOutput,
    locale: LocaleCode,
) -> CopilotToolRecord {
    let title = output.title(locale).to_owned();
    let summary = output.summary(locale).to_owned();
    CopilotToolRecord {
        id,
        tool_name: output.tool_name,
        arguments,
        title,
        summary,
        verdict: output.verdict,
        ok: output.ok,
        data: output.data,
    }
}

/// Deterministic offline Safety Copilot handler that executes core tools directly and produces
/// a grounded, localized reply with verifiable tool cards. Used when offline, on timeout/error,
/// or whenever an LLM answer fails deterministic grounding validation.
pub fn offline_copilot_answer(
    question: &str,
    ctx: &ToolContext<'_>,
    history: &AgentConversation,
    existing_records: &[CopilotToolRecord],
    fallback_reason: Option<String>,
) -> CopilotReply {
    if !existing_records.is_empty() {
        return format_offline_reply_from_tools(ctx.locale, existing_records, fallback_reason);
    }

    let lower = question.to_ascii_lowercase();
    let inherited_task = history
        .last_task
        .as_deref()
        .and_then(|slug| ctx.tasks.find_by_slug(slug))
        .map(|spec| spec.id.clone());
    let inherited_site = history
        .last_site
        .as_deref()
        .filter(|id| ctx.sites.iter().any(|site| site.id == *id));
    let base_task = inherited_task.as_ref().unwrap_or(ctx.default_task_id);
    let base_site = inherited_site.unwrap_or(ctx.default_site_id);

    let mut intent = offline_intent::parse_offline_intent(
        question, ctx.today, ctx.role, base_task, base_site, ctx.sites, ctx.tasks,
    );
    let prior_weekday_date = history
        .last_date
        .as_deref()
        .and_then(|date| NaiveDate::parse_from_str(date, "%Y-%m-%d").ok())
        .filter(|_| offline_intent::is_weekday_follow_up(question));
    if let Some(reference_date) = prior_weekday_date
        && let Some(target_day) = offline_intent::resolve_target_date_from(question, reference_date)
    {
        intent.target_day = Some(target_day);
    }
    let (start_hour, end_hour) = offline_intent::resolve_time_period(question).unwrap_or((8, 16));

    let mut records = Vec::new();
    let mut run_tool = |id_suffix: &str, name: &str, args: Value| -> CopilotToolRecord {
        let output = execute_tool(name, &args, ctx);
        let rec = record_tool_output(
            format!("offline_{name}_{id_suffix}"),
            args,
            output,
            ctx.locale,
        );
        records.push(rec.clone());
        rec
    };

    if is_safety_guidance_query(&lower) {
        let hazard = detect_hazard_topic(&lower);
        let rec = run_tool(
            "1",
            "safety_guidance",
            json!({"hazard": hazard, "locale": ctx.locale.as_str()}),
        );
        let rules = rec
            .data
            .get("rules")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_else(|| rec.summary.clone());
        let disclaimer = rec
            .data
            .get("disclaimer")
            .and_then(Value::as_str)
            .unwrap_or("");
        let text = if disclaimer.is_empty() {
            rules
        } else {
            format!("{rules} {disclaimer}")
        };
        return build_offline_reply(ctx.locale, text, None, records, fallback_reason);
    }

    if is_meaning_or_requirements_query(&lower) {
        let req_rec = run_tool(
            "1",
            "task_requirements",
            json!({"task": intent.task.slug()}),
        );
        let mut parts = vec![req_rec.summary];
        if lower.contains("lightning")
            || lower.contains("blitz")
            || lower.contains("rayo")
            || lower.contains("雷")
            || lower.contains('%')
        {
            let cond_rec = run_tool(
                "2",
                "hourly_conditions",
                json!({
                    "site": intent.site,
                    "date": intent.target_day.unwrap_or(ctx.today).to_string(),
                    "task": intent.task.slug(),
                    "metrics": ["lightning_probability_pct", "wind_speed_ms", "wind_gust_ms"],
                }),
            );
            parts.push(cond_rec.summary);
        }
        let verdict = records.iter().rev().find_map(|record| record.verdict);
        return build_offline_reply(
            ctx.locale,
            parts.join("\n"),
            verdict,
            records,
            fallback_reason,
        );
    }

    if is_compare_sites_query(&lower) {
        let date = intent.target_day.unwrap_or(ctx.today);
        let rec = run_tool(
            "1",
            "compare_sites",
            json!({"task": intent.task.slug(), "date": date.to_string()}),
        );
        return build_offline_reply(
            ctx.locale,
            rec.summary,
            rec.verdict,
            records,
            fallback_reason,
        );
    }

    if is_hourly_why_query(&lower) {
        let date = intent.target_day.unwrap_or(ctx.today);
        let start_hour = extract_queried_hour(&lower).unwrap_or(6);
        let rec = run_tool(
            "1",
            "hourly_conditions",
            json!({
                "site": intent.site,
                "date": date.to_string(),
                "task": intent.task.slug(),
                "start_hour": start_hour,
                "end_hour": 22,
            }),
        );
        return build_offline_reply(
            ctx.locale,
            rec.summary,
            rec.verdict,
            records,
            fallback_reason,
        );
    }

    if is_weekly_plan_query(&lower) {
        let from_date = intent.target_day.unwrap_or(ctx.today);
        let has_explicit_task = question_mentions_specific_task(&lower, ctx.tasks);
        if has_explicit_task {
            let win_rec = run_tool(
                "1",
                "find_windows",
                json!({
                    "task": intent.task.slug(),
                    "site": intent.site,
                    "from_date": from_date.to_string(),
                    "days": 7,
                }),
            );
            return build_offline_reply(
                ctx.locale,
                win_rec.summary,
                win_rec.verdict,
                records,
                fallback_reason,
            );
        }
        let plan_rec = run_tool(
            "1",
            "plan_week",
            json!({
                "site": intent.site,
                "crew_size": extract_crew_size(&lower).unwrap_or(1),
                "from_date": from_date.to_string(),
                "days": 7,
            }),
        );
        return build_offline_reply(
            ctx.locale,
            plan_rec.summary,
            plan_rec.verdict,
            records,
            fallback_reason,
        );
    }

    let site_forecast = ctx
        .forecasts
        .get(&intent.site)
        .or_else(|| ctx.forecasts.get(ctx.default_site_id));
    if let Some(forecast) = site_forecast {
        let planned_day = ctx.today;
        let default_planned = PlannedPeriod {
            start: NaiveDateTime::new(
                planned_day,
                NaiveTime::from_hms_opt(start_hour, 0, 0).expect("valid start hour"),
            ),
            end: NaiveDateTime::new(
                planned_day,
                NaiveTime::from_hms_opt(start_hour, 0, 0).expect("valid start hour"),
            )
            .checked_add_signed(Duration::hours(i64::from(end_hour - start_hour)))
            .expect("valid planned period"),
        };
        match intent.intent {
            WhatIfIntentKind::EarliestWindow => {
                let _ = run_tool(
                    "1",
                    "find_windows",
                    json!({
                        "task": intent.task.slug(),
                        "site": intent.site,
                        "from_date": ctx.today.to_string(),
                        "days": 7,
                    }),
                );
                let _ = run_tool(
                    "2",
                    "assess_task",
                    json!({
                        "task": intent.task.slug(),
                        "site": intent.site,
                        "date": planned_day.to_string(),
                        "start": start_hour,
                        "end": end_hour,
                    }),
                );
            }
            WhatIfIntentKind::ChainTasks => {
                let day = intent
                    .target_day
                    .unwrap_or_else(|| ctx.today + Duration::days(1));
                let mut task_slugs = vec![intent.task.slug().to_owned()];
                if let Some(second) = &intent.second_task {
                    task_slugs.push(second.slug().to_owned());
                }
                let _ = run_tool(
                    "1",
                    "plan_week",
                    json!({
                        "tasks": task_slugs,
                        "site": intent.site,
                        "crew_size": 1,
                        "from_date": day.to_string(),
                        "days": 1,
                    }),
                );
                let _ = run_tool(
                    "2",
                    "assess_task",
                    json!({
                        "task": intent.task.slug(),
                        "site": intent.site,
                        "date": day.to_string(),
                        "start": start_hour,
                        "end": end_hour,
                    }),
                );
            }
            WhatIfIntentKind::Reschedule | WhatIfIntentKind::Explain => {
                let day = intent.target_day.unwrap_or(ctx.today);
                let _ = run_tool(
                    "1",
                    "assess_task",
                    json!({
                        "task": intent.task.slug(),
                        "site": intent.site,
                        "date": day.to_string(),
                        "start": start_hour,
                        "end": end_hour,
                    }),
                );
            }
        }
        if let Ok(result) = what_if::solve(
            &intent,
            forecast,
            ctx.role,
            ctx.tasks,
            default_planned,
            ctx.eval_options,
        ) {
            let advice = offline_advisor::explain_what_if(&result, ctx.locale);
            let concise_reason = advice
                .why
                .split_once(". ")
                .map_or(advice.why.as_str(), |(first, _)| first);
            let mut text = format!(
                "{} — {} {}",
                advice.headline, advice.action_text, concise_reason
            );
            if let Some(previous_date) = prior_weekday_date
                && intent.target_day.is_some_and(|day| day != previous_date)
            {
                let previous_date_copy = match ctx.locale {
                    LocaleCode::En => format!("Previous requested date: {previous_date}."),
                    LocaleCode::De => format!("Zuvor angefragtes Datum: {previous_date}."),
                    LocaleCode::Es => format!("Fecha solicitada anteriormente: {previous_date}."),
                };
                text = format!("{previous_date_copy} {text}");
            }
            return build_offline_reply(
                ctx.locale,
                text,
                Some(result.primary_report.action),
                records,
                fallback_reason,
            );
        }
    }

    let fallback_rec = run_tool(
        "1",
        "assess_task",
        json!({
            "task": intent.task.slug(),
            "site": intent.site,
            "date": intent.target_day.unwrap_or(ctx.today).to_string(),
            "start": start_hour,
            "end": end_hour,
        }),
    );
    build_offline_reply(
        ctx.locale,
        fallback_rec.summary,
        fallback_rec.verdict,
        records,
        fallback_reason,
    )
}

fn is_safety_guidance_query(lower: &str) -> bool {
    [
        "what should i do",
        "what to do",
        "while working",
        "thunder",
        "30/30",
        "rope access",
        "was tun",
        "was soll ich tun",
        "gewitter während",
        "gewitter waehrend",
        "qué hago",
        "que hago",
        "qué debo hacer",
        "que debo hacer",
        "tormenta mientras",
        "打雷",
        "怎么办",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn detect_hazard_topic(lower: &str) -> &'static str {
    if lower.contains("lightning")
        || lower.contains("thunder")
        || lower.contains("blitz")
        || lower.contains("gewitter")
        || lower.contains("rayo")
        || lower.contains("tormenta")
        || lower.contains("雷")
    {
        "lightning"
    } else if lower.contains("ice")
        || lower.contains("icing")
        || lower.contains("snow")
        || lower.contains("eis")
        || lower.contains("schnee")
        || lower.contains("hielo")
        || lower.contains("nieve")
    {
        "icing"
    } else if lower.contains("visib") || lower.contains("fog") || lower.contains("sicht") {
        "visibility"
    } else if lower.contains("rain")
        || lower.contains("humid")
        || lower.contains("regen")
        || lower.contains("lluvia")
    {
        "precipitation"
    } else if lower.contains("cold")
        || lower.contains("heat")
        || lower.contains("temp")
        || lower.contains("kälte")
        || lower.contains("hitze")
        || lower.contains("frío")
        || lower.contains("calor")
    {
        "temperature"
    } else {
        "wind"
    }
}

fn is_meaning_or_requirements_query(lower: &str) -> bool {
    [
        "what does",
        "mean",
        "threshold",
        "limit",
        "requirement",
        "was bedeutet",
        "grenzwert",
        "qué significa",
        "que significa",
        "umbral",
        "límite",
        "limite",
        "什么意思",
        "阈值",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn is_compare_sites_query(lower: &str) -> bool {
    [
        "which site",
        "which wind farm",
        "best site",
        "compare site",
        "compare wind",
        "welcher standort",
        "welcher windpark",
        "standorte vergleichen",
        "qué parque",
        "que parque",
        "qué emplazamiento",
        "que emplazamiento",
        "comparar",
        "哪个风场",
        "哪个站点",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn is_hourly_why_query(lower: &str) -> bool {
    [
        "why not",
        "why can't",
        "why cannot",
        "why after",
        "why is",
        "warum",
        "por qué",
        "por que",
        "为什么",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn is_weekly_plan_query(lower: &str) -> bool {
    [
        "which days",
        "what days",
        "plan the week",
        "weekly plan",
        "this week",
        "next week",
        "welche tage",
        "wochenplan",
        "nächste woche",
        "naechste woche",
        "qué días",
        "que dias",
        "plan semanal",
        "próxima semana",
        "proxima semana",
        "下周哪几天",
        "周计划",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn extract_crew_size(lower: &str) -> Option<usize> {
    let tokens: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    for pair in tokens.windows(2) {
        if let Ok(count) = pair[0].parse::<usize>()
            && (1..=12).contains(&count)
            && matches!(
                pair[1],
                "crew"
                    | "crews"
                    | "team"
                    | "teams"
                    | "equipo"
                    | "equipos"
                    | "technician"
                    | "technicians"
                    | "person"
                    | "people"
            )
        {
            return Some(count);
        }
    }
    None
}

fn extract_queried_hour(lower: &str) -> Option<u32> {
    for token in lower.split(|c: char| !c.is_ascii_digit() && c != ':') {
        if let Some((hour_part, _)) = token.split_once(':')
            && let Ok(hour) = hour_part.parse::<u32>()
            && hour <= 23
        {
            return Some(hour);
        }
        if token.len() == 2
            && let Ok(hour) = token.parse::<u32>()
            && (6..=22).contains(&hour)
        {
            return Some(hour);
        }
    }
    None
}

fn question_mentions_specific_task(lower: &str, tasks: &crate::config::TasksConfig) -> bool {
    for spec in &tasks.tasks {
        let slug = spec.id.slug().to_ascii_lowercase();
        if lower.contains(&slug) || lower.contains(&slug.replace('_', " ")) {
            return true;
        }
        let short = spec.id.short_label().to_ascii_lowercase();
        if lower.contains(&short) {
            return true;
        }
        match spec.id {
            TaskId::CraneOperation
                if lower.contains("crane")
                    || lower.contains("kran")
                    || lower.contains("grúa")
                    || lower.contains("grua")
                    || lower.contains("吊装") =>
            {
                return true;
            }
            TaskId::BladeDelaminationRepair
                if lower.contains("repair")
                    || lower.contains("reparatur")
                    || lower.contains("reparación")
                    || lower.contains("叶片修复") =>
            {
                return true;
            }
            TaskId::BladeReplacement
                if lower.contains("replacement")
                    || lower.contains("austausch")
                    || lower.contains("sustitución") =>
            {
                return true;
            }
            TaskId::TowerNacelleInspection
                if lower.contains("inspect")
                    || lower.contains("inspektion")
                    || lower.contains("inspección")
                    || lower.contains("巡检") =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}
