//! Local, deterministic morning briefings built only from the cached forecast.

use std::collections::BTreeSet;

use chrono::{NaiveDate, NaiveDateTime, Timelike};
use serde::{Deserialize, Serialize};

use crate::cache::compute_cache_status;
use crate::config::TasksConfig;
use crate::evaluator::evaluate;
use crate::model::{
    Action, AlertChannel, AlertSeverity, CautionReason, EvalOptions, ForecastSeries, LocaleCode,
    MetricKind, PlannedPeriod, RiskLevel, Role, ScheduledAlert, TaskId,
};
use crate::planner::{configured_manager_tasks, plan_week};

pub const DAILY_BRIEFING_HOUR: u32 = 6;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DailyBriefing {
    pub id: String,
    pub date: NaiveDate,
    pub trigger_at: NaiveDateTime,
    pub trigger_epoch_ms: i64,
    pub role: Role,
    pub site_id: String,
    pub site_name: String,
    pub headline: String,
    pub summary: String,
    pub action_hint: String,
    pub verdict: Action,
    pub has_plan_changes: bool,
    pub scheduled_count: usize,
    pub unscheduled_count: usize,
    pub cache_age_hours: f64,
    #[serde(default)]
    pub cache_is_stale: bool,
    pub offline_ready: bool,
}

/// Build one 06:00 briefing for a local calendar date from cached data.
#[allow(clippy::too_many_arguments)]
pub fn build_daily_briefing(
    forecast: &ForecastSeries,
    tasks: &TasksConfig,
    active_task: &TaskId,
    role: Role,
    locale: LocaleCode,
    crew_size: usize,
    date: NaiveDate,
    eval_options: EvalOptions,
) -> Option<DailyBriefing> {
    if forecast.hours.is_empty() {
        return None;
    }
    let trigger_at = date.and_hms_opt(DAILY_BRIEFING_HOUR, 0, 0)?;
    let trigger_epoch_ms = epoch_at_local_time(forecast, date, trigger_at)?;
    let cache = compute_cache_status(
        forecast,
        eval_options.now_epoch_ms,
        eval_options.stale_after_hours,
    );
    let cache_age_hours = cache.age_hours;

    let (
        headline,
        summary,
        action_hint,
        verdict,
        has_plan_changes,
        scheduled_count,
        unscheduled_count,
    ) = match role {
        Role::SiteTechnician => {
            let task = tasks.find(active_task).or_else(|| tasks.tasks.first())?;
            let day_start = date.and_hms_opt(0, 0, 0)?;
            let day_forecast = ForecastSeries {
                hours: forecast
                    .hours
                    .iter()
                    .filter(|hour| hour.local_time >= day_start)
                    .cloned()
                    .collect(),
                ..forecast.clone()
            };
            let planned = PlannedPeriod {
                start: date.and_hms_opt(8, 0, 0)?,
                end: date.and_hms_opt(16, 0, 0)?,
            };
            let report = evaluate(&day_forecast, role, task, planned, eval_options);
            let (headline, summary, action_hint) = technician_copy(&report, locale);
            (
                headline,
                summary,
                action_hint,
                report.action,
                report.action != Action::Go || report.risk_level != RiskLevel::Low,
                0,
                0,
            )
        }
        Role::SiteManager => {
            let manager_tasks = configured_manager_tasks(tasks);
            let plan = plan_week(
                forecast,
                &manager_tasks,
                crew_size.max(1),
                date,
                7,
                eval_options,
            );
            let has_plan_changes =
                !plan.unscheduled.is_empty() || plan.scheduled.iter().any(|slot| slot.has_warn);
            let verdict = if plan.scheduled.is_empty() {
                Action::NoGo
            } else if has_plan_changes {
                Action::Delay
            } else {
                Action::Go
            };
            let (headline, summary, action_hint) = manager_copy(&plan, has_plan_changes, locale);
            (
                headline,
                summary,
                action_hint,
                verdict,
                has_plan_changes,
                plan.scheduled.len(),
                plan.unscheduled.len(),
            )
        }
    };

    Some(DailyBriefing {
        id: format!(
            "{}:briefing:{}:{}:{date}",
            forecast.site.id,
            role_slug(role),
            locale.as_str()
        ),
        date,
        trigger_at,
        trigger_epoch_ms,
        role,
        site_id: forecast.site.id.clone(),
        site_name: forecast.site.name.clone(),
        headline,
        summary,
        action_hint,
        verdict,
        has_plan_changes,
        scheduled_count,
        unscheduled_count,
        cache_age_hours,
        cache_is_stale: cache.is_stale,
        offline_ready: true,
    })
}

/// Build one briefing for each distinct cached forecast day, up to seven days.
pub fn build_daily_briefing_schedule(
    forecast: &ForecastSeries,
    tasks: &TasksConfig,
    active_task: &TaskId,
    role: Role,
    locale: LocaleCode,
    crew_size: usize,
    eval_options: EvalOptions,
) -> Vec<DailyBriefing> {
    let dates: BTreeSet<_> = forecast
        .hours
        .iter()
        .map(|hour| hour.local_time.date())
        .collect();
    dates
        .into_iter()
        .take(7)
        .filter_map(|date| {
            build_daily_briefing(
                forecast,
                tasks,
                active_task,
                role,
                locale,
                crew_size,
                date,
                eval_options,
            )
        })
        .collect()
}

/// Convert a briefing to its pre-armed local notification form.
pub fn to_scheduled_alert(briefing: &DailyBriefing, task: TaskId) -> ScheduledAlert {
    ScheduledAlert {
        id: briefing.id.clone(),
        trigger_at: briefing.trigger_at,
        trigger_epoch_ms: briefing.trigger_epoch_ms,
        role: briefing.role,
        task,
        site_id: briefing.site_id.clone(),
        severity: if briefing.has_plan_changes {
            AlertSeverity::Warning
        } else {
            AlertSeverity::Info
        },
        channel: AlertChannel::PreArmedOffline,
        headline: briefing.headline.clone(),
        detail: format!("{} {}", briefing.summary, briefing.action_hint),
        hazards: Vec::new(),
        based_on_cache_age_hours: briefing.cache_age_hours,
        based_on_stale_cache: briefing.cache_is_stale,
    }
}

fn epoch_at_local_time(
    forecast: &ForecastSeries,
    date: NaiveDate,
    target: NaiveDateTime,
) -> Option<i64> {
    let nearest = forecast
        .hours
        .iter()
        .filter(|hour| hour.local_time.date() == date)
        .min_by_key(|hour| {
            hour.local_time
                .signed_duration_since(target)
                .num_milliseconds()
                .unsigned_abs()
        })?;
    let offset_ms = target
        .signed_duration_since(nearest.local_time)
        .num_milliseconds();
    nearest.epoch_ms.checked_add(offset_ms)
}

fn technician_copy(
    report: &crate::model::AssessmentReport,
    locale: LocaleCode,
) -> (String, String, String) {
    let headline = match (locale, report.action) {
        (LocaleCode::En, Action::Go) => "06:00 Briefing · Good to work today",
        (LocaleCode::En, Action::Delay) => "06:00 Briefing · Delay start today",
        (LocaleCode::En, Action::NoGo) => "06:00 Briefing · No safe window today",
        (LocaleCode::De, Action::Go) => "06:00 Briefing · Heute gute Arbeitsbedingungen",
        (LocaleCode::De, Action::Delay) => "06:00 Briefing · Arbeitsbeginn verschieben",
        (LocaleCode::De, Action::NoGo) => "06:00 Briefing · Heute kein sicheres Zeitfenster",
        (LocaleCode::Es, Action::Go) => "Informe 06:00 · Buenas condiciones para trabajar",
        (LocaleCode::Es, Action::Delay) => "Informe 06:00 · Retrasar el inicio hoy",
        (LocaleCode::Es, Action::NoGo) => "Informe 06:00 · Hoy no hay un intervalo seguro",
    }
    .to_owned();
    let hazards = format_hazards(locale, &report.primary_hazards, &report.extra_hazards);
    let summary = match report.action {
        Action::Go => {
            let mut summary = match (locale, report.recommended_window.as_ref()) {
                (LocaleCode::En, Some(window)) => format!(
                    "Safe window: {}–{}.",
                    time_text(window.start),
                    time_text(window.end)
                ),
                (LocaleCode::De, Some(window)) => format!(
                    "Sicheres Zeitfenster: {}–{}.",
                    time_text(window.start),
                    time_text(window.end)
                ),
                (LocaleCode::Es, Some(window)) => format!(
                    "Intervalo seguro: {}–{}.",
                    time_text(window.start),
                    time_text(window.end)
                ),
                (LocaleCode::En, None) => "No safe window was identified.".to_owned(),
                (LocaleCode::De, None) => "Es wurde kein sicheres Zeitfenster erkannt.".to_owned(),
                (LocaleCode::Es, None) => "No se encontró un intervalo seguro.".to_owned(),
            };
            if let Some((at, metrics)) = post_window_hazard(report) {
                let hazard_text = format_metrics(locale, metrics);
                summary.push_str(&match locale {
                    LocaleCode::En => format!(
                        " Hazard expected after the window at {}: {}.",
                        time_text(at),
                        hazard_text
                    ),
                    LocaleCode::De => format!(
                        " Danach wird um {} eine Gefahr erwartet: {}.",
                        time_text(at),
                        hazard_text
                    ),
                    LocaleCode::Es => format!(
                        " Se espera un peligro después del intervalo a las {}: {}.",
                        time_text(at),
                        hazard_text
                    ),
                });
            } else if report.risk_level != RiskLevel::Low {
                summary.push_str(match locale {
                    LocaleCode::En => " Caution applies to the shift.",
                    LocaleCode::De => " Für die Schicht gilt Vorsicht.",
                    LocaleCode::Es => " Se recomienda precaución durante el turno.",
                });
            } else {
                summary.push_str(match locale {
                    LocaleCode::En => " No follow-on hazard is flagged.",
                    LocaleCode::De => " Es ist keine nachfolgende Gefahr markiert.",
                    LocaleCode::Es => " No se señala ningún peligro posterior.",
                });
            }
            summary
        }
        Action::Delay => match (locale, report.recommended_window.as_ref()) {
            (LocaleCode::En, Some(window)) => format!(
                "Earliest qualifying window: {}–{}. Blocking hazards: {}.",
                time_text(window.start),
                time_text(window.end),
                hazards
            ),
            (LocaleCode::De, Some(window)) => format!(
                "Frühestes geeignetes Zeitfenster: {}–{}. Blockierende Gefahren: {}.",
                time_text(window.start),
                time_text(window.end),
                hazards
            ),
            (LocaleCode::Es, Some(window)) => format!(
                "Primer intervalo adecuado: {}–{}. Peligros que bloquean el trabajo: {}.",
                time_text(window.start),
                time_text(window.end),
                hazards
            ),
            (LocaleCode::En, None) => {
                format!("Wait for a safe window. Blocking hazards: {hazards}.")
            }
            (LocaleCode::De, None) => {
                format!("Auf ein sicheres Zeitfenster warten. Blockierende Gefahren: {hazards}.")
            }
            (LocaleCode::Es, None) => format!(
                "Espera a un intervalo seguro. Peligros que bloquean el trabajo: {hazards}."
            ),
        },
        Action::NoGo => match locale {
            LocaleCode::En => format!("No safe window today. Main blocking hazards: {hazards}."),
            LocaleCode::De => format!("Heute kein sicheres Zeitfenster. Hauptgefahren: {hazards}."),
            LocaleCode::Es => {
                format!("Hoy no hay un intervalo seguro. Peligros principales: {hazards}.")
            }
        },
    };
    let action_hint = match (locale, report.action) {
        (LocaleCode::En, Action::Go) => "Use the safe window and stop if conditions change.",
        (LocaleCode::En, Action::Delay) => {
            "Wait for the recommended window and reassess before starting."
        }
        (LocaleCode::En, Action::NoGo) => {
            "Do not start today; follow site safety procedures and reassess tomorrow."
        }
        (LocaleCode::De, Action::Go) => {
            "Nutze das sichere Zeitfenster und stoppe bei veränderten Bedingungen."
        }
        (LocaleCode::De, Action::Delay) => {
            "Warte das empfohlene Zeitfenster ab und prüfe die Lage vor Arbeitsbeginn erneut."
        }
        (LocaleCode::De, Action::NoGo) => {
            "Heute nicht beginnen; Sicherheitsverfahren befolgen und morgen neu bewerten."
        }
        (LocaleCode::Es, Action::Go) => {
            "Usa el intervalo seguro y detente si cambian las condiciones."
        }
        (LocaleCode::Es, Action::Delay) => {
            "Espera al intervalo recomendado y vuelve a evaluar antes de empezar."
        }
        (LocaleCode::Es, Action::NoGo) => {
            "No empieces hoy; sigue los procedimientos de seguridad y vuelve a evaluar mañana."
        }
    }
    .to_owned();
    (headline, summary, action_hint)
}

fn manager_copy(
    plan: &crate::planner::WeeklyPlan,
    has_plan_changes: bool,
    locale: LocaleCode,
) -> (String, String, String) {
    let headline = match (locale, has_plan_changes) {
        (LocaleCode::En, true) => "06:00 Briefing · Weekly plan updated",
        (LocaleCode::En, false) => "06:00 Briefing · Weekly plan on track",
        (LocaleCode::De, true) => "06:00 Briefing · Wochenplan geändert",
        (LocaleCode::De, false) => "06:00 Briefing · Wochenplan im Plan",
        (LocaleCode::Es, true) => "Informe 06:00 · Plan semanal actualizado",
        (LocaleCode::Es, false) => "Informe 06:00 · Plan semanal al día",
    }
    .to_owned();
    let caution_count = plan.scheduled.iter().filter(|slot| slot.has_warn).count();
    let first_today = plan
        .scheduled
        .iter()
        .find(|slot| slot.date == plan.start_date);
    let first_text = first_today.map_or_else(
        || match locale {
            LocaleCode::En => "No crew assignment is available today.".to_owned(),
            LocaleCode::De => "Heute ist keine Crew-Zuweisung verfügbar.".to_owned(),
            LocaleCode::Es => "Hoy no hay una asignación de equipo disponible.".to_owned(),
        },
        |slot| match locale {
            LocaleCode::En => format!(
                "Today's first crew assignment: {} at {} (crew {}).",
                slot.task_name,
                time_text(slot.window.start),
                slot.crew_index
            ),
            LocaleCode::De => format!(
                "Erster Crew-Einsatz heute: {} um {} Uhr (Crew {}).",
                slot.task_name,
                time_text(slot.window.start),
                slot.crew_index
            ),
            LocaleCode::Es => format!(
                "Primera asignación del equipo hoy: {} a las {} (equipo {}).",
                slot.task_name,
                time_text(slot.window.start),
                slot.crew_index
            ),
        },
    );
    let summary = match locale {
        LocaleCode::En => format!(
            "{} tasks scheduled, {} unscheduled, and {} scheduled with caution flags. {}",
            plan.scheduled.len(),
            plan.unscheduled.len(),
            caution_count,
            first_text
        ),
        LocaleCode::De => format!(
            "{} Aufgaben eingeplant, {} nicht eingeplant und {} mit Vorsichtshinweis eingeplant. {}",
            plan.scheduled.len(),
            plan.unscheduled.len(),
            caution_count,
            first_text
        ),
        LocaleCode::Es => format!(
            "{} tareas programadas, {} sin programar y {} programadas con aviso de precaución. {}",
            plan.scheduled.len(),
            plan.unscheduled.len(),
            caution_count,
            first_text
        ),
    };
    let action_hint = match (locale, has_plan_changes) {
        (LocaleCode::En, true) => {
            "Review blocked and caution-flagged tasks before assigning crews."
        }
        (LocaleCode::En, false) => {
            "Proceed with today's first crew assignment and recheck conditions at start time."
        }
        (LocaleCode::De, true) => {
            "Blockierte Aufgaben und Vorsichtshinweise vor der Crew-Zuweisung prüfen."
        }
        (LocaleCode::De, false) => {
            "Ersten Crew-Einsatz planen und Bedingungen zum Arbeitsbeginn erneut prüfen."
        }
        (LocaleCode::Es, true) => {
            "Revisa las tareas bloqueadas y con avisos antes de asignar los equipos."
        }
        (LocaleCode::Es, false) => {
            "Confirma la primera asignación y revisa las condiciones al comenzar."
        }
    }
    .to_owned();
    (headline, summary, action_hint)
}

fn post_window_hazard(
    report: &crate::model::AssessmentReport,
) -> Option<(NaiveDateTime, &[MetricKind])> {
    report
        .caution_reasons
        .iter()
        .find_map(|reason| match reason {
            CautionReason::PostWindowHazard { hazard_at, metrics } => {
                Some((*hazard_at, metrics.as_slice()))
            }
            _ => None,
        })
}

fn format_hazards(locale: LocaleCode, metrics: &[MetricKind], extra: &[String]) -> String {
    let mut labels: Vec<_> = metrics
        .iter()
        .map(|metric| metric_label(locale, *metric))
        .collect();
    labels.extend(extra.iter().cloned());
    if labels.is_empty() {
        return match locale {
            LocaleCode::En => "no specific hazard identified".to_owned(),
            LocaleCode::De => "keine konkrete Gefahr erkannt".to_owned(),
            LocaleCode::Es => "no se identificó un peligro concreto".to_owned(),
        };
    }
    labels.join(", ")
}

fn format_metrics(locale: LocaleCode, metrics: &[MetricKind]) -> String {
    format_hazards(locale, metrics, &[])
}

fn metric_label(locale: LocaleCode, metric: MetricKind) -> String {
    let label = match (locale, metric) {
        (LocaleCode::En, MetricKind::WindSpeedMs) => "wind speed",
        (LocaleCode::En, MetricKind::WindGustMs) => "wind gusts",
        (LocaleCode::En, MetricKind::LightningProbabilityPct) => "lightning risk",
        (LocaleCode::En, MetricKind::PrecipitationMmH) => "precipitation",
        (LocaleCode::En, MetricKind::TemperatureMinC) => "low temperature",
        (LocaleCode::En, MetricKind::TemperatureMaxC) => "high temperature",
        (LocaleCode::En, MetricKind::RelativeHumidityPct) => "humidity",
        (LocaleCode::En, MetricKind::VisibilityMinM) => "low visibility",
        (LocaleCode::En, MetricKind::SnowfallCmH) => "snowfall",
        (LocaleCode::De, MetricKind::WindSpeedMs) => "Windgeschwindigkeit",
        (LocaleCode::De, MetricKind::WindGustMs) => "Windböen",
        (LocaleCode::De, MetricKind::LightningProbabilityPct) => "Blitzrisiko",
        (LocaleCode::De, MetricKind::PrecipitationMmH) => "Niederschlag",
        (LocaleCode::De, MetricKind::TemperatureMinC) => "niedrige Temperatur",
        (LocaleCode::De, MetricKind::TemperatureMaxC) => "hohe Temperatur",
        (LocaleCode::De, MetricKind::RelativeHumidityPct) => "Luftfeuchtigkeit",
        (LocaleCode::De, MetricKind::VisibilityMinM) => "schlechte Sicht",
        (LocaleCode::De, MetricKind::SnowfallCmH) => "Schneefall",
        (LocaleCode::Es, MetricKind::WindSpeedMs) => "velocidad del viento",
        (LocaleCode::Es, MetricKind::WindGustMs) => "rachas de viento",
        (LocaleCode::Es, MetricKind::LightningProbabilityPct) => "riesgo de rayos",
        (LocaleCode::Es, MetricKind::PrecipitationMmH) => "precipitación",
        (LocaleCode::Es, MetricKind::TemperatureMinC) => "temperatura baja",
        (LocaleCode::Es, MetricKind::TemperatureMaxC) => "temperatura alta",
        (LocaleCode::Es, MetricKind::RelativeHumidityPct) => "humedad",
        (LocaleCode::Es, MetricKind::VisibilityMinM) => "poca visibilidad",
        (LocaleCode::Es, MetricKind::SnowfallCmH) => "nieve",
    };
    label.to_owned()
}

fn time_text(time: NaiveDateTime) -> String {
    format!("{:02}:{:02}", time.hour(), time.minute())
}

const fn role_slug(role: Role) -> &'static str {
    match role {
        Role::SiteTechnician => "site_technician",
        Role::SiteManager => "site_manager",
    }
}
