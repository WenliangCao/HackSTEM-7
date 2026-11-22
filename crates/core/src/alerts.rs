use std::collections::{BTreeMap, HashSet};

use chrono::Duration;
use serde::{Deserialize, Serialize};

use crate::model::{
    Action, AlertChannel, AlertSeverity, AssessmentReport, LocaleCode, MetricKind, MetricStatus,
    RiskLevel, Role, ScheduledAlert, TaskId,
};

const HOUR_MS: i64 = 3_600_000;

/// Localized, deterministic copy for one role-aware scheduled alert.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleAlertCopy {
    pub headline: String,
    pub action_line: String,
    pub detail: String,
    pub affected_technicians: usize,
}

/// Format an alert for its recipient without relying on an online language model.
pub fn format_role_alert_copy(
    alert: &ScheduledAlert,
    role: Role,
    locale: LocaleCode,
    affected_technicians: usize,
) -> RoleAlertCopy {
    let affected_technicians = affected_technicians.max(1);
    let task = localized_task_label(&alert.task, locale);
    let hazards = localized_hazards(&alert.hazards, locale);
    let trigger_time = alert.trigger_at.format("%H:%M").to_string();
    let cache_age = format_cache_age(
        alert.based_on_cache_age_hours,
        alert.based_on_stale_cache,
        locale,
    );

    let (headline, action_line) = match (role, alert.severity, locale) {
        (Role::SiteTechnician, AlertSeverity::Critical, LocaleCode::En) => (
            "Descend immediately".to_owned(),
            "Leave the turbine or nacelle immediately and descend to safety.".to_owned(),
        ),
        (Role::SiteTechnician, AlertSeverity::Critical, LocaleCode::De) => (
            "Sofort absteigen".to_owned(),
            "Verlassen Sie sofort die Windkraftanlage oder Gondel und steigen Sie in Sicherheit ab.".to_owned(),
        ),
        (Role::SiteTechnician, AlertSeverity::Critical, LocaleCode::Es) => (
            "Desciende de inmediato".to_owned(),
            "Sal de inmediato de la turbina o góndola y desciende hasta un lugar seguro.".to_owned(),
        ),
        (Role::SiteTechnician, AlertSeverity::Warning, LocaleCode::En) => (
            "Prepare to descend".to_owned(),
            "Prepare to leave the turbine or nacelle and descend if conditions worsen.".to_owned(),
        ),
        (Role::SiteTechnician, AlertSeverity::Warning, LocaleCode::De) => (
            "Abstieg vorbereiten".to_owned(),
            "Bereiten Sie sich darauf vor, die Windkraftanlage oder Gondel zu verlassen und bei einer Verschlechterung abzusteigen.".to_owned(),
        ),
        (Role::SiteTechnician, AlertSeverity::Warning, LocaleCode::Es) => (
            "Prepárate para descender".to_owned(),
            "Prepárate para salir de la turbina o góndola y descender si empeoran las condiciones.".to_owned(),
        ),
        (Role::SiteTechnician, AlertSeverity::Info, LocaleCode::En) => (
            "Monitor site conditions".to_owned(),
            "Continue monitoring site conditions and follow any updated safety instructions.".to_owned(),
        ),
        (Role::SiteTechnician, AlertSeverity::Info, LocaleCode::De) => (
            "Bedingungen beobachten".to_owned(),
            "Beobachten Sie die Bedingungen am Standort weiter und befolgen Sie aktualisierte Sicherheitshinweise.".to_owned(),
        ),
        (Role::SiteTechnician, AlertSeverity::Info, LocaleCode::Es) => (
            "Supervisar condiciones".to_owned(),
            "Sigue supervisando las condiciones del sitio y cualquier instrucción de seguridad actualizada.".to_owned(),
        ),
        (Role::SiteManager, AlertSeverity::Critical, LocaleCode::En) => (
            format!(
                "Reschedule {task}, affecting {}",
                english_technician_count(affected_technicians)
            ),
            "Move affected crews to safety immediately and re-allocate the work window.".to_owned(),
        ),
        (Role::SiteManager, AlertSeverity::Critical, LocaleCode::De) => (
            format!("{task} verschieben — {affected_technicians} Techniker betroffen"),
            "Bringen Sie die betroffenen Teams sofort in Sicherheit und planen Sie das Arbeitszeitfenster neu.".to_owned(),
        ),
        (Role::SiteManager, AlertSeverity::Critical, LocaleCode::Es) => (
            format!(
                "Reprogramar {task}, afecta a {}",
                spanish_technician_count(affected_technicians)
            ),
            "Ponga a los equipos afectados a salvo de inmediato y reasigne la franja de trabajo.".to_owned(),
        ),
        (Role::SiteManager, AlertSeverity::Warning, LocaleCode::En) => (
            format!(
                "Review {task} schedule — {} affected",
                english_technician_count(affected_technicians)
            ),
            "Review the schedule and prepare an alternate crew window if conditions worsen.".to_owned(),
        ),
        (Role::SiteManager, AlertSeverity::Warning, LocaleCode::De) => (
            format!("Zeitplan für {task} prüfen — {affected_technicians} Techniker betroffen"),
            "Prüfen Sie den Zeitplan und bereiten Sie bei einer Verschlechterung ein alternatives Teamzeitfenster vor.".to_owned(),
        ),
        (Role::SiteManager, AlertSeverity::Warning, LocaleCode::Es) => (
            format!(
                "Revisar el horario de {task} — {} afectados",
                spanish_technician_count(affected_technicians)
            ),
            "Revise el horario y prepare una franja alternativa para el equipo si empeoran las condiciones.".to_owned(),
        ),
        (Role::SiteManager, AlertSeverity::Info, LocaleCode::En) => (
            format!(
                "Schedule on track — {} assigned",
                english_technician_count(affected_technicians)
            ),
            "Keep the planned work window and assigned crews.".to_owned(),
        ),
        (Role::SiteManager, AlertSeverity::Info, LocaleCode::De) => (
            format!("Zeitplan im Plan — {affected_technicians} Techniker eingeteilt"),
            "Behalten Sie das geplante Arbeitszeitfenster und die eingeteilten Teams bei.".to_owned(),
        ),
        (Role::SiteManager, AlertSeverity::Info, LocaleCode::Es) => (
            format!(
                "Horario según lo previsto — {} asignados",
                spanish_technician_count(affected_technicians)
            ),
            "Mantenga la franja de trabajo prevista y los equipos asignados.".to_owned(),
        ),
    };

    let detail = match locale {
        LocaleCode::En => format!("At {trigger_time}. Hazards: {hazards}. {cache_age}"),
        LocaleCode::De => format!("Zeitpunkt {trigger_time}. Gefahren: {hazards}. {cache_age}"),
        LocaleCode::Es => format!("A las {trigger_time}. Peligros: {hazards}. {cache_age}"),
    };

    RoleAlertCopy {
        headline,
        action_line,
        detail,
        affected_technicians,
    }
}

/// Generate the existing alert timeline and replace only its localized copy fields.
pub fn generate_role_aware_alert_timeline(
    report: &AssessmentReport,
    locale: LocaleCode,
    affected_technicians: usize,
) -> Vec<ScheduledAlert> {
    generate_alert_timeline(report)
        .into_iter()
        .map(|mut alert| {
            let copy = format_role_alert_copy(&alert, report.role, locale, affected_technicians);
            alert.headline = copy.headline;
            alert.detail = format!("{} {}", copy.action_line, copy.detail);
            alert
        })
        .collect()
}

fn english_technician_count(count: usize) -> String {
    if count == 1 {
        "1 technician".to_owned()
    } else {
        format!("{count} technicians")
    }
}

fn spanish_technician_count(count: usize) -> String {
    if count == 1 {
        "1 técnico".to_owned()
    } else {
        format!("{count} técnicos")
    }
}

fn localized_task_label(task: &TaskId, locale: LocaleCode) -> String {
    let label = match (task, locale) {
        (TaskId::SiteAccess, LocaleCode::En) => "Site Access",
        (TaskId::SiteAccess, LocaleCode::De) => "Standortzugang",
        (TaskId::SiteAccess, LocaleCode::Es) => "Acceso al sitio",
        (TaskId::MajorCorrectiveMaintenance, LocaleCode::En) => "Major Corrective Maintenance",
        (TaskId::MajorCorrectiveMaintenance, LocaleCode::De) => "Größere korrektive Wartung",
        (TaskId::MajorCorrectiveMaintenance, LocaleCode::Es) => "Mantenimiento correctivo mayor",
        (TaskId::CraneOperation, LocaleCode::En) => "Crane Operation",
        (TaskId::CraneOperation, LocaleCode::De) => "Kranbetrieb",
        (TaskId::CraneOperation, LocaleCode::Es) => "Operación de grúa",
        (TaskId::BladeReplacement, LocaleCode::En) => "Blade Replacement",
        (TaskId::BladeReplacement, LocaleCode::De) => "Rotorblattwechsel",
        (TaskId::BladeReplacement, LocaleCode::Es) => "Reemplazo de pala",
        (TaskId::BladeDelaminationRepair, LocaleCode::En) => "Blade Delamination Repair",
        (TaskId::BladeDelaminationRepair, LocaleCode::De) => {
            "Reparatur einer Rotorblatt-Delamination"
        }
        (TaskId::BladeDelaminationRepair, LocaleCode::Es) => "Reparación de delaminación de pala",
        (TaskId::TowerNacelleInspection, LocaleCode::En) => "Tower Nacelle Inspection",
        (TaskId::TowerNacelleInspection, LocaleCode::De) => "Turm- und Gondelinspektion",
        (TaskId::TowerNacelleInspection, LocaleCode::Es) => "Inspección de torre y góndola",
        (TaskId::Custom(slug), _) => return humanize_slug(slug),
    };
    label.to_owned()
}

fn humanize_slug(slug: &str) -> String {
    slug.split(['_', '-'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn localized_hazards(hazards: &[MetricKind], locale: LocaleCode) -> String {
    if hazards.is_empty() {
        return match locale {
            LocaleCode::En => "none specified".to_owned(),
            LocaleCode::De => "keine angegeben".to_owned(),
            LocaleCode::Es => "ninguno especificado".to_owned(),
        };
    }
    hazards
        .iter()
        .map(|hazard| localized_hazard_name(*hazard, locale))
        .collect::<Vec<_>>()
        .join(", ")
}

fn localized_hazard_name(hazard: MetricKind, locale: LocaleCode) -> &'static str {
    match (hazard, locale) {
        (MetricKind::WindSpeedMs, LocaleCode::En) => "wind speed",
        (MetricKind::WindSpeedMs, LocaleCode::De) => "Windgeschwindigkeit",
        (MetricKind::WindSpeedMs, LocaleCode::Es) => "velocidad del viento",
        (MetricKind::WindGustMs, LocaleCode::En) => "wind gusts",
        (MetricKind::WindGustMs, LocaleCode::De) => "Windböen",
        (MetricKind::WindGustMs, LocaleCode::Es) => "rachas de viento",
        (MetricKind::LightningProbabilityPct, LocaleCode::En) => "lightning probability",
        (MetricKind::LightningProbabilityPct, LocaleCode::De) => "Blitzwahrscheinlichkeit",
        (MetricKind::LightningProbabilityPct, LocaleCode::Es) => "probabilidad de rayos",
        (MetricKind::PrecipitationMmH, LocaleCode::En) => "precipitation",
        (MetricKind::PrecipitationMmH, LocaleCode::De) => "Niederschlag",
        (MetricKind::PrecipitationMmH, LocaleCode::Es) => "precipitación",
        (MetricKind::TemperatureMinC, LocaleCode::En) => "minimum temperature",
        (MetricKind::TemperatureMinC, LocaleCode::De) => "Mindesttemperatur",
        (MetricKind::TemperatureMinC, LocaleCode::Es) => "temperatura mínima",
        (MetricKind::TemperatureMaxC, LocaleCode::En) => "maximum temperature",
        (MetricKind::TemperatureMaxC, LocaleCode::De) => "Höchsttemperatur",
        (MetricKind::TemperatureMaxC, LocaleCode::Es) => "temperatura máxima",
        (MetricKind::RelativeHumidityPct, LocaleCode::En) => "relative humidity",
        (MetricKind::RelativeHumidityPct, LocaleCode::De) => "relative Luftfeuchtigkeit",
        (MetricKind::RelativeHumidityPct, LocaleCode::Es) => "humedad relativa",
        (MetricKind::VisibilityMinM, LocaleCode::En) => "visibility",
        (MetricKind::VisibilityMinM, LocaleCode::De) => "Sichtweite",
        (MetricKind::VisibilityMinM, LocaleCode::Es) => "visibilidad",
        (MetricKind::SnowfallCmH, LocaleCode::En) => "snowfall",
        (MetricKind::SnowfallCmH, LocaleCode::De) => "Schneefall",
        (MetricKind::SnowfallCmH, LocaleCode::Es) => "nevadas",
    }
}

fn format_cache_age(age_hours: f64, is_stale: bool, locale: LocaleCode) -> String {
    let age = format!("{age_hours:.1}");
    if is_stale {
        match locale {
            LocaleCode::En => format!("Forecast cache age: {age} h (stale)."),
            LocaleCode::De => format!("Alter des Prognose-Caches: {age} Std. (veraltet)."),
            LocaleCode::Es => format!("Antigüedad de la caché del pronóstico: {age} h (obsoleta)."),
        }
    } else {
        match locale {
            LocaleCode::En => format!("Forecast cache age: {age} h."),
            LocaleCode::De => format!("Alter des Prognose-Caches: {age} Std."),
            LocaleCode::Es => format!("Antigüedad de la caché del pronóstico: {age} h."),
        }
    }
}

/// Derive an ordered timeline of alerts (in-app / pre-armed offline) from an assessment report.
/// An empty hourly series has no epoch anchor and produces no alerts.
pub fn generate_alert_timeline(report: &AssessmentReport) -> Vec<ScheduledAlert> {
    let mut hours: Vec<_> = report.hourly.iter().collect();
    hours.sort_by_key(|hour| hour.epoch_ms);
    let Some(&first) = hours.first() else {
        return Vec::new();
    };
    let mut timeline = Vec::new();
    if report.action != Action::Go || report.risk_level != RiskLevel::Low {
        let immediate = hours
            .iter()
            .find(|hour| {
                hour.local_time >= report.planned.start && hour.local_time < report.planned.end
            })
            .copied()
            .unwrap_or(first);
        let severity = match (report.action, report.risk_level) {
            (Action::NoGo, _) | (_, RiskLevel::High) => AlertSeverity::Critical,
            (_, RiskLevel::Caution) => AlertSeverity::Warning,
            _ => AlertSeverity::Info,
        };
        timeline.push(ScheduledAlert {
            id: alert_id(report, "assessment", immediate.epoch_ms),
            trigger_at: immediate.local_time,
            trigger_epoch_ms: immediate.epoch_ms,
            role: report.role,
            task: report.task.clone(),
            site_id: report.site.id.clone(),
            severity,
            channel: AlertChannel::InApp,
            headline: format!("{}: {:?}", report.task.short_label(), report.action),
            detail: format!(
                "Risk: {:?}. {}",
                report.risk_level,
                crate::sms::format_sms_alert(report)
            ),
            hazards: report.primary_hazards.clone(),
            based_on_cache_age_hours: report.cache_age_hours,
            based_on_stale_cache: report.is_stale,
        });
    }
    let mut was_unsuitable = false;
    let mut previous_lightning = None;
    for hour in hours {
        let lightning = hour
            .checks
            .iter()
            .find(|check| check.metric == MetricKind::LightningProbabilityPct);
        let lightning_spike = lightning.is_some_and(|check| {
            check.actual >= check.limit
                && previous_lightning.is_none_or(|previous| check.actual > previous)
        });
        if (!hour.suitable && !was_unsuitable) || lightning_spike {
            let mut hazards = hour.violated_metrics.clone();
            for check in &hour.checks {
                if (check.status == MetricStatus::Exceeded
                    || (check.metric == MetricKind::LightningProbabilityPct
                        && check.actual >= check.limit))
                    && !hazards.contains(&check.metric)
                {
                    hazards.push(check.metric);
                }
            }
            let trigger_epoch_ms = hour.epoch_ms.saturating_sub(HOUR_MS).max(first.epoch_ms);
            let lead_ms = hour.epoch_ms.saturating_sub(trigger_epoch_ms);
            let trigger_at = hour
                .local_time
                .checked_sub_signed(Duration::milliseconds(lead_ms))
                .unwrap_or(first.local_time);
            timeline.push(ScheduledAlert {
                id: alert_id(report, "hazard", hour.epoch_ms),
                trigger_at,
                trigger_epoch_ms,
                role: report.role,
                task: report.task.clone(),
                site_id: report.site.id.clone(),
                severity: AlertSeverity::Critical,
                channel: AlertChannel::PreArmedOffline,
                headline: format!("{}: hazard approaching", report.task.short_label()),
                detail: format!(
                    "Unsafe conditions at {}. Stop work and reach safety before then. Cached forecast: {:.1} h old.",
                    hour.local_time, report.cache_age_hours
                ),
                hazards,
                based_on_cache_age_hours: report.cache_age_hours,
            based_on_stale_cache: report.is_stale,
            });
        }
        was_unsuitable = !hour.suitable;
        previous_lightning = lightning.map(|check| check.actual);
    }
    let mut seen = HashSet::new();
    timeline.retain(|alert| seen.insert(alert.id.clone()));
    timeline.sort_by(|left, right| {
        (left.trigger_epoch_ms, &left.id).cmp(&(right.trigger_epoch_ms, &right.id))
    });
    merge_alerts_by_timestamp(timeline)
}

/// Merge alerts that share the same trigger timestamp: keep the most severe alert's
/// severity and headline, combine all distinct details, union hazards, and retain
/// `PreArmedOffline` if any merged alert is pre-armed.
pub fn merge_alerts_by_timestamp(alerts: Vec<ScheduledAlert>) -> Vec<ScheduledAlert> {
    let mut grouped: BTreeMap<i64, Vec<ScheduledAlert>> = BTreeMap::new();
    for alert in alerts {
        grouped
            .entry(alert.trigger_epoch_ms)
            .or_default()
            .push(alert);
    }

    let mut merged = Vec::with_capacity(grouped.len());
    for (_, mut bucket) in grouped {
        if bucket.len() == 1 {
            merged.push(bucket.remove(0));
            continue;
        }
        bucket.sort_by(|left, right| {
            alert_priority_key(right)
                .cmp(&alert_priority_key(left))
                .then_with(|| left.id.cmp(&right.id))
        });
        let mut primary = bucket[0].clone();
        let mut details = Vec::new();
        let mut hazards = Vec::new();
        let mut any_pre_armed = false;

        for item in &bucket {
            if item.channel == AlertChannel::PreArmedOffline {
                any_pre_armed = true;
            }
            let detail = item.detail.trim();
            if !detail.is_empty() && !details.iter().any(|existing| existing == detail) {
                details.push(detail.to_owned());
            }
            for hazard in &item.hazards {
                if !hazards.contains(hazard) {
                    hazards.push(*hazard);
                }
            }
        }
        hazards.sort_by_key(|metric| std::cmp::Reverse(hazard_severity_rank(*metric)));
        if any_pre_armed {
            primary.channel = AlertChannel::PreArmedOffline;
        }
        primary.detail = details.join(" ");
        primary.hazards = hazards;
        merged.push(primary);
    }
    merged
}

fn alert_priority_key(alert: &ScheduledAlert) -> (AlertSeverity, u8, u8) {
    let max_hazard = alert
        .hazards
        .iter()
        .map(|metric| hazard_severity_rank(*metric))
        .max()
        .unwrap_or(0);
    let channel_rank = match alert.channel {
        AlertChannel::PreArmedOffline => 2,
        AlertChannel::SiteAlertServiceSms => 1,
        AlertChannel::InApp => 0,
    };
    (alert.severity, max_hazard, channel_rank)
}

pub(crate) const fn hazard_severity_rank(metric: MetricKind) -> u8 {
    match metric {
        MetricKind::LightningProbabilityPct => 9,
        MetricKind::WindGustMs => 8,
        MetricKind::WindSpeedMs => 7,
        MetricKind::SnowfallCmH => 6,
        MetricKind::PrecipitationMmH => 5,
        MetricKind::VisibilityMinM => 4,
        MetricKind::TemperatureMinC => 3,
        MetricKind::TemperatureMaxC => 2,
        MetricKind::RelativeHumidityPct => 1,
    }
}

fn alert_id(report: &AssessmentReport, kind: &str, epoch_ms: i64) -> String {
    format!(
        "{}:{}:{kind}:{epoch_ms}",
        report.site.id,
        report.task.slug()
    )
}

/// Filter pre-armed alerts that should fire at or before `now_epoch_ms` (and after `last_fired_epoch_ms`).
pub fn due_pre_armed_alerts(
    timeline: &[ScheduledAlert],
    last_checked_epoch_ms: i64,
    now_epoch_ms: i64,
) -> Vec<ScheduledAlert> {
    timeline
        .iter()
        .filter(|alert| {
            alert.channel == AlertChannel::PreArmedOffline
                && last_checked_epoch_ms < alert.trigger_epoch_ms
                && alert.trigger_epoch_ms <= now_epoch_ms
        })
        .cloned()
        .collect()
}
