use std::collections::{BTreeMap, HashSet};

use chrono::Duration;

use crate::model::{
    Action, AlertChannel, AlertSeverity, AssessmentReport, MetricKind, MetricStatus, RiskLevel,
    ScheduledAlert,
};

const HOUR_MS: i64 = 3_600_000;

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
