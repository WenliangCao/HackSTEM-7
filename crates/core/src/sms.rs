use crate::alerts::{hazard_severity_rank, merge_alerts_by_timestamp};
use crate::model::{
    Action, AlertSeverity, AssessmentReport, MetricKind, RiskLevel, ScheduledAlert,
};

pub const SMS_MAX_CHARS: usize = 160;

/// Format a compact field-safety SMS alert guaranteed to fit within 160 ASCII/UTF-8 characters.
pub fn format_sms_alert(report: &AssessmentReport) -> String {
    format_sms_with_hazards(report, &report.primary_hazards)
}

/// Format a fallback SMS from alerts (merging same-timestamp alerts first) so all
/// concurrent hazards at the most urgent trigger time are listed within 160 chars.
pub fn format_merged_alerts_sms(report: &AssessmentReport, alerts: &[ScheduledAlert]) -> String {
    let merged = merge_alerts_by_timestamp(alerts.to_vec());
    let chosen = merged
        .iter()
        .filter(|alert| alert.severity == AlertSeverity::Critical)
        .min_by_key(|alert| alert.trigger_epoch_ms)
        .or_else(|| {
            merged
                .iter()
                .max_by_key(|alert| (alert.severity, std::cmp::Reverse(alert.trigger_epoch_ms)))
        });
    let mut hazards = chosen
        .map(|alert| alert.hazards.clone())
        .unwrap_or_else(|| report.primary_hazards.clone());
    if hazards.is_empty() {
        hazards = report.primary_hazards.clone();
    }
    hazards.sort_by_key(|metric| std::cmp::Reverse(hazard_severity_rank(*metric)));
    hazards.dedup();
    format_sms_with_hazards(report, &hazards)
}

fn format_sms_with_hazards(report: &AssessmentReport, hazard_list: &[MetricKind]) -> String {
    let action = match report.action {
        Action::Go => "GO",
        Action::Delay => "DELAY",
        Action::NoGo => "NO-GO",
    };
    let risk = match report.risk_level {
        RiskLevel::Low => "LOW",
        RiskLevel::Caution => "CAUTION",
        RiskLevel::High => "HIGH",
    };
    let window = match &report.recommended_window {
        Some(window) if window.start.date() == window.end.date() => format!(
            "{}-{}",
            window.start.format("%m-%d %H:%M"),
            window.end.format("%H:%M")
        ),
        Some(window) => format!(
            "{}-{}",
            window.start.format("%m-%d %H:%M"),
            window.end.format("%m-%d %H:%M")
        ),
        None => "NONE".into(),
    };
    let mut hazards = hazard_list
        .iter()
        .take(2)
        .map(|metric| hazard_label(*metric))
        .collect::<Vec<_>>()
        .join(",");
    if hazard_list.len() > 2 {
        hazards.push_str(&format!("+{}", hazard_list.len() - 2));
    }
    if hazards.is_empty() {
        hazards.push_str("NONE");
    }
    let stale = if report.is_stale {
        format!(
            " | Stale {:.0}h",
            report.cache_age_hours.clamp(0.0, 9999.0).ceil()
        )
    } else {
        String::new()
    };
    let suffix = format!(
        " | {}: {action} ({risk}) | Safe {window} | Risk: {hazards}{stale}",
        report.task.short_label()
    );
    let prefix = "[SAFE-ALERT] ";
    let site_budget = SMS_MAX_CHARS.saturating_sub(prefix.len() + suffix.len());
    let name = ascii_site_name(&report.site.name);
    let name = if name.is_empty() {
        ascii_site_name(&report.site.id)
    } else {
        name
    };
    let name = if name.is_empty() { "Site".into() } else { name };
    let short_name = if name.len() > site_budget && site_budget > 3 {
        format!("{}...", &name[..site_budget - 3])
    } else {
        name.chars().take(site_budget).collect()
    };
    format!("{prefix}{short_name}{suffix}")
}

fn hazard_label(metric: MetricKind) -> &'static str {
    match metric {
        MetricKind::WindSpeedMs => "Wind",
        MetricKind::WindGustMs => "Gusts",
        MetricKind::LightningProbabilityPct => "Lightning",
        MetricKind::PrecipitationMmH => "Rain",
        MetricKind::TemperatureMinC => "Cold",
        MetricKind::TemperatureMaxC => "Heat",
        MetricKind::RelativeHumidityPct => "Humidity",
        MetricKind::VisibilityMinM => "Visibility",
        MetricKind::SnowfallCmH => "Snow",
    }
}

fn ascii_site_name(name: &str) -> String {
    name.chars()
        .map(|character| match character {
            'ä' | 'á' | 'à' | 'â' | 'Ä' | 'Á' | 'À' | 'Â' => 'a',
            'ö' | 'ó' | 'ò' | 'ô' | 'Ö' | 'Ó' | 'Ò' | 'Ô' => 'o',
            'ü' | 'ú' | 'ù' | 'û' | 'Ü' | 'Ú' | 'Ù' | 'Û' => 'u',
            'é' | 'è' | 'ê' | 'É' | 'È' | 'Ê' => 'e',
            'í' | 'ì' | 'î' | 'Í' | 'Ì' | 'Î' => 'i',
            'ñ' | 'Ñ' => 'n',
            character if character.is_ascii_alphanumeric() || "-_.".contains(character) => {
                character
            }
            character if character.is_whitespace() => ' ',
            _ => '?',
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
